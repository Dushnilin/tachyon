//! WARP Auto: automatic discovery, verification, geo/app filtering, generation,
//! and conservative pool maintenance for Cloudflare WARP (AWG 3.1 / MASQUE / WG).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::core_mgr::CoreManager;
use crate::snapshots::data_dir_for_state;
use crate::store::{AppState, unix_now_secs};
use crate::transaction;

mod native_scanner;
mod policy;
mod probe;
mod service_discovery;
mod types;
pub(crate) mod wg_noise;

pub use native_scanner::{
    NativeScanOptions, format_native_scan_report_json, run_native_warp_scan,
    run_native_warp_scan_report_with_bundle,
};

pub use policy::{
    collect_all_public_statuses, hydrate_source_cached_nodes, validate_custom_probe_url,
    validate_warp_auto_overrides,
};
pub use probe::cleanup_stale_warp_probe_artifacts;
pub use service_discovery::{
    deploy_warp_auto_slots, export_warp_auto_source, get_services_catalog_json,
};
pub use types::{
    apply_runtime_transport_overrides, cancel_all_active_scans, cancel_warp_auto_scan,
    prune_orphan_state_files, reconcile_pending_state_files,
};

pub fn delete_warp_auto_state(state: &AppState, source_id: &str) {
    reset_runtime_dial_counters_for_source(source_id);
    types::delete_warp_auto_state(state, source_id);
}

use native_scanner::{
    discover_working_masque_sni, run_native_warp_accelerator, run_native_warp_accelerator_wave,
};
use policy::{
    fetch_protected_tags, has_geo_filters, materialize_cached_nodes_for_source,
    plan_pool_reconciliation_with_protection, rank_verified_candidates, snapshot_protection_parts,
    source_config_hash, to_public_status_with_protection,
};
use probe::*;
use types::*;

fn extend_unique_geo_samples(dst: &mut Vec<String>, src: Vec<String>) {
    for sample in src {
        if dst.len() >= 4 {
            break;
        }
        if !sample.is_empty() && !dst.contains(&sample) {
            dst.push(sample);
        }
    }
}

fn merge_app_reject_reasons(dst: &mut HashMap<String, usize>, src: HashMap<String, usize>) {
    for (reason, count) in src {
        *dst.entry(reason).or_insert(0) += count;
    }
}

pub(super) fn format_top_app_reject_summary(counts: &HashMap<String, usize>) -> String {
    let mut pairs: Vec<(&str, usize)> = counts
        .iter()
        .filter(|(k, v)| !k.trim().is_empty() && **v > 0)
        .map(|(k, v)| (k.as_str(), *v))
        .collect();
    pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
    pairs.truncate(3);
    pairs
        .into_iter()
        .map(|(reason, count)| {
            if count > 1 {
                format!("{reason} x{count}")
            } else {
                reason.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ScanAbortDecision {
    Continue { non_fatal_note: Option<String> },
    Abort { error_message: String },
}

pub(super) fn resolve_scan_abort_decision(
    aborted_reason: Option<&str>,
    verified_count: usize,
    target_count: usize,
    filtered_apps: usize,
    app_reject_reasons: &HashMap<String, usize>,
    deadline_secs: u64,
) -> ScanAbortDecision {
    let Some(reason) = aborted_reason else {
        return ScanAbortDecision::Continue {
            non_fatal_note: None,
        };
    };
    if reason == "cancelled_by_user" {
        return ScanAbortDecision::Abort {
            error_message: "Сканирование WARP Auto отменено пользователем".to_string(),
        };
    }
    if reason == "scan_timeout" && verified_count > 0 {
        return ScanAbortDecision::Continue {
            non_fatal_note: Some(format!(
                "Достигнут лимит времени сканирования ({deadline_secs}s): применены найденные рабочие слоты ({verified_count}/{target_count})"
            )),
        };
    }
    let base = format!("Сканирование WARP Auto прервано по таймауту ({deadline_secs}s)");
    let error_message = if filtered_apps > 0 {
        let top = format_top_app_reject_summary(app_reject_reasons);
        if top.is_empty() {
            format!("{base}: отсеяно по сервисам {filtered_apps}")
        } else {
            format!("{base}: отсеяно по сервисам {filtered_apps} ({top})")
        }
    } else {
        base
    };
    ScanAbortDecision::Abort { error_message }
}

/// Formats actionable `no_qualifying_candidates` status reason with filter counts, geo samples, or QUIC hint.
#[allow(clippy::too_many_arguments)]
pub(crate) fn format_no_qualifying_candidates_error(
    protocol: &str,
    startup_error_note: Option<&str>,
    probed_total: usize,
    meta_ok_total: usize,
    filtered_apps: usize,
    filtered_data: usize,
    filtered_geo: usize,
    observed_geo_samples: &[String],
) -> String {
    if let Some(startup_err) = startup_error_note
        && probed_total == 0
    {
        return format!("no_qualifying_candidates: {startup_err}");
    }
    if filtered_apps > 0 || filtered_data > 0 || filtered_geo > 0 {
        if filtered_geo > 0 && !observed_geo_samples.is_empty() {
            return format!(
                "no_qualifying_candidates (filtered: apps={filtered_apps}, data={filtered_data}, geo={filtered_geo}; observed exit: {})",
                observed_geo_samples.join(", ")
            );
        }
        return format!(
            "no_qualifying_candidates (filtered: apps={filtered_apps}, data={filtered_data}, geo={filtered_geo})"
        );
    }
    if probed_total > 0 && meta_ok_total == 0 {
        if WarpAutoProtocol::parse(protocol) == WarpAutoProtocol::Masque {
            return format!(
                "no_qualifying_candidates (0/{probed_total} handshakes succeeded; UDP/QUIC may be blocked — try masque-h2 or auto)"
            );
        }
        return format!("no_qualifying_candidates (0/{probed_total} handshakes succeeded)");
    }
    "no_qualifying_candidates".to_string()
}

pub async fn get_public_status(state: &AppState, source_id: Option<&str>) -> Value {
    let all = {
        let d = state.data.read().await;
        collect_all_public_statuses(state, &d)
    };
    let filter_id = source_id.map(str::trim).filter(|s| !s.is_empty());
    let filtered: Vec<WarpAutoPublicStatus> = match filter_id {
        Some(id) => all.into_iter().filter(|s| s.source_id == id).collect(),
        None => all,
    };
    let single = filter_id.and_then(|_| filtered.first().cloned());
    json!({
        "ok": true,
        "success": true,
        "native_scanner_available": true,
        "native_scanner_version": env!("CARGO_PKG_VERSION"),
        "scanner_installed": false,
        "scanner_path": "",
        "scanner_version": "",
        "scanner_compatible": false,
        "sources": filtered,
        "source": single,
    })
}

pub async fn start_warp_auto_scan_async(
    core: &Arc<CoreManager>,
    source_id: &str,
    force: bool,
) -> Value {
    let target = source_id.trim().to_string();
    if target.is_empty() {
        return json!({ "ok": false, "success": false, "error": "source id required for async scan" });
    }
    let exists = {
        let d = core.state.data.read().await;
        d.outbound_sources
            .iter()
            .any(|s| s.id == target && s.source_type == "warp_auto")
    };
    if !exists {
        return json!({
            "ok": false,
            "success": false,
            "error": format!("Источник WARP Auto '{target}' не найден")
        });
    }
    if !crate::is_daemon_process() {
        if get_scan_progress(&target).running {
            return json!({
                "ok": true,
                "success": true,
                "already_running": true,
                "source_id": target,
            });
        }
        let exe = std::env::current_exe()
            .unwrap_or_else(|_| crate::platform::paths().bin_dir.join("tachyon"));
        let force_arg = if force { "1" } else { "0" };
        match std::process::Command::new(exe)
            .args(["warp_auto_scan", &target, force_arg])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            Ok(_) => {
                return json!({
                    "ok": true,
                    "success": true,
                    "started": true,
                    "source_id": target,
                });
            }
            Err(e) => {
                return json!({
                    "ok": false,
                    "success": false,
                    "error": format!("failed to spawn background warp_auto_scan: {e}")
                });
            }
        }
    }
    let Some(reg) = ActiveScanRegistration::try_register(&target) else {
        return json!({
            "ok": true,
            "success": true,
            "already_running": true,
            "source_id": target,
        });
    };
    let core_c = Arc::clone(core);
    let target_c = target.clone();
    tokio::spawn(async move {
        let _ = Box::pin(scan_and_reconcile_source_with_reg(
            &core_c,
            &target_c,
            force,
            DEFAULT_COOLDOWN_SECS,
            reg,
        ))
        .await;
    });
    json!({
        "ok": true,
        "success": true,
        "started": true,
        "source_id": target,
    })
}

pub fn clear_source_backoff(state: &AppState, source_id: &str) -> anyhow::Result<()> {
    let target = source_id.trim();
    anyhow::ensure!(!target.is_empty(), "source id required");
    let data_dir = data_dir_for_state(state);
    let st_path = state_file_path(&data_dir, target);
    let mut st = load_state_file(&st_path).unwrap_or_else(|| WarpAutoStateFile {
        source_id: target.to_string(),
        ..Default::default()
    });
    st.next_allowed_scan_unix = 0;
    st.consecutive_scan_errors = 0;
    save_state_file(&st_path, &st).map(|_| ())
}

pub async fn reset_warp_auto_scan_results(
    core: &Arc<CoreManager>,
    source_id: &str,
) -> anyhow::Result<Value> {
    let target = source_id.trim();
    if target.is_empty() {
        anyhow::bail!("source id required for warp_auto reset");
    }
    let _ = cancel_warp_auto_scan(target);
    let _guard = scan_lock().lock().await;

    let data_dir = data_dir_for_state(&core.state);
    let (src_snapshot, manual_tags, failover_tags) = {
        let mut d = core.state.data.write().await;
        let mut cleared_sub_err = false;
        let Some(src) = d
            .outbound_sources
            .iter_mut()
            .find(|s| s.id == target && s.source_type == "warp_auto")
        else {
            anyhow::bail!("Источник WARP Auto '{target}' не найден");
        };
        if !src.sub_last_error.is_empty() {
            src.sub_last_error.clear();
            cleared_sub_err = true;
        }
        let snap = src.clone();
        if cleared_sub_err {
            let _ = core.state.save_locked(&d);
        }
        let (sec_sel, ft) = snapshot_protection_parts(&d, &snap.id);
        drop(d);
        let (_live_proxies, manual, failover) = fetch_protected_tags(core, &sec_sel, ft).await;
        (snap, manual, failover)
    };

    let st_path = state_file_path(&data_dir, &src_snapshot.id);
    let mut st = load_state_file(&st_path).unwrap_or_else(|| WarpAutoStateFile {
        source_id: src_snapshot.id.clone(),
        ..Default::default()
    });
    policy::apply_reset_scan_state(&mut st);
    save_state_file(&st_path, &st).map(|_| ())?;

    let status = to_public_status_with_protection(&src_snapshot, &st, &manual_tags, &failover_tags);
    Ok(json!({
        "ok": true,
        "success": true,
        "source": status,
    }))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PostApplyDisposition {
    AllHealthy,
    CommitPartialSuspect,
    RollbackAndRetry,
}

fn classify_post_apply_outcome(
    passed_count: usize,
    failed_are_all_wg: bool,
    is_last_attempt: bool,
) -> PostApplyDisposition {
    if is_last_attempt && passed_count > 0 && failed_are_all_wg {
        PostApplyDisposition::CommitPartialSuspect
    } else {
        PostApplyDisposition::RollbackAndRetry
    }
}

pub async fn run_warp_auto_scan_target(
    core: &Arc<CoreManager>,
    source_id: &str,
    force: bool,
) -> anyhow::Result<Value> {
    let target = source_id.trim();
    if target.is_empty() {
        let ids: Vec<String> = {
            let d = core.state.data.read().await;
            d.outbound_sources
                .iter()
                .filter(|s| s.enabled && s.source_type == "warp_auto")
                .map(|s| s.id.clone())
                .collect()
        };
        if ids.is_empty() {
            anyhow::bail!("Включённые источники WARP Auto не найдены");
        }
        let mut results = Vec::with_capacity(ids.len());
        for id in ids {
            let st = Box::pin(scan_and_reconcile_source(core, &id, force)).await?;
            results.push(st);
        }
        return Ok(json!({
            "ok": true,
            "success": true,
            "updated_sources": results.len(),
            "sources": results,
        }));
    }
    let st = Box::pin(scan_and_reconcile_source(core, target, force)).await?;
    Ok(json!({
        "ok": true,
        "success": true,
        "updated_sources": 1,
        "source": st,
    }))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ApplyHookOutcome {
    Ok,
    CoreRejected(String),
    SafeMinimalDowngrade,
    PostApplySlotFailed(u8, String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TwoPhaseCommitResult {
    Applied,
    DiscardedStale,
}

struct ApplyPoolParams<'a> {
    state: &'a Arc<AppState>,
    source_id: &'a str,
    scan_hash: &'a str,
    st_path: &'a Path,
    prev_st: &'a WarpAutoStateFile,
    next_st: &'a WarpAutoStateFile,
    validate_core_bin: Option<&'a str>,
}

struct PrevWarpSourceSnapshot {
    cached_nodes: Vec<crate::store::ParsedProxyNode>,
    last_updated_unix: i64,
    sub_last_error: String,
}

/// Two-phase atomic commit + Core apply + post-apply check + rollback on failure.
/// Factored so both production scans and fault-injection tests share one state machine.
async fn apply_reconciled_pool_with_hooks<F, Fut>(
    params: ApplyPoolParams<'_>,
    apply_hook: F,
) -> anyhow::Result<TwoPhaseCommitResult>
where
    F: FnOnce(Vec<(u8, String)>) -> Fut,
    Fut: std::future::Future<Output = ApplyHookOutcome>,
{
    // Heap-allocate the state-machine future so multi-stage commits stay well within 512 KiB stacks.
    Box::pin(apply_reconciled_pool_with_hooks_inner(
        params,
        |_, _| std::future::ready(()),
        apply_hook,
    ))
    .await
}

#[cfg(test)]
async fn apply_reconciled_pool_with_test_hooks<PreF, PreFut, F, Fut>(
    params: ApplyPoolParams<'_>,
    before_commit_hook: PreF,
    apply_hook: F,
) -> anyhow::Result<TwoPhaseCommitResult>
where
    PreF: FnMut(usize, u64) -> PreFut + Send,
    PreFut: std::future::Future<Output = ()> + Send,
    F: FnOnce(Vec<(u8, String)>) -> Fut,
    Fut: std::future::Future<Output = ApplyHookOutcome>,
{
    Box::pin(apply_reconciled_pool_with_hooks_inner(
        params,
        before_commit_hook,
        apply_hook,
    ))
    .await
}

async fn apply_reconciled_pool_with_hooks_inner<PreF, PreFut, F, Fut>(
    params: ApplyPoolParams<'_>,
    before_commit_hook: PreF,
    apply_hook: F,
) -> anyhow::Result<TwoPhaseCommitResult>
where
    PreF: FnMut(usize, u64) -> PreFut + Send,
    PreFut: std::future::Future<Output = ()> + Send,
    F: FnOnce(Vec<(u8, String)>) -> Fut,
    Fut: std::future::Future<Output = ApplyHookOutcome>,
{
    let ApplyPoolParams {
        state,
        source_id,
        scan_hash,
        st_path,
        prev_st,
        next_st,
        validate_core_bin,
    } = params;

    let record_error_on_prev = |err_msg: &str| {
        let mut rolled_st = prev_st.clone();
        if next_st
            .probe_wg_account
            .as_ref()
            .is_some_and(|a| !a.wg_private_key.is_empty())
        {
            rolled_st.probe_wg_account = next_st.probe_wg_account.clone();
        }
        if next_st
            .masque_shared
            .as_ref()
            .is_some_and(|a| !a.masque_private_key.is_empty())
        {
            rolled_st.masque_shared = next_st.masque_shared.clone();
        }
        rolled_st.last_scan_unix = unix_now_secs();
        rolled_st.consecutive_scan_errors = rolled_st.consecutive_scan_errors.saturating_add(1);
        let backoff = [60i64, 120, 300, 900, 1800]
            .get(usize::try_from(rolled_st.consecutive_scan_errors.saturating_sub(1)).unwrap_or(4))
            .copied()
            .unwrap_or(1800);
        rolled_st.next_allowed_scan_unix = rolled_st.last_scan_unix + backoff;
        rolled_st.last_error = err_msg.to_string();
        let _ = save_state_file(st_path, &rolled_st);
    };

    // Compile a transient preview for preflight validation without retaining a stale store snapshot.
    let changed_slot_tags = {
        let preview_opt = {
            let d = state.data.read().await;
            d.outbound_sources
                .iter()
                .find(|s| s.id == source_id && s.source_type == "warp_auto")
                .filter(|s| source_config_hash(s) == scan_hash)
                .map(|_| Box::new(d.clone()))
        };
        let Some(mut preview) = preview_opt else {
            return Ok(TwoPhaseCommitResult::DiscardedStale);
        };
        let Some(target_src) = preview
            .outbound_sources
            .iter_mut()
            .find(|s| s.id == source_id && s.source_type == "warp_auto")
        else {
            return Ok(TwoPhaseCommitResult::DiscardedStale);
        };

        let mut changed_slot_tags: Vec<(u8, String)> = Vec::new();
        for slot in &next_st.slots {
            if slot.health == SlotHealthState::Empty || slot.endpoint.is_empty() {
                continue;
            }
            let changed = prev_st
                .slots
                .iter()
                .find(|p| p.slot == slot.slot)
                .is_none_or(|p| p.endpoint != slot.endpoint || p.protocol != slot.protocol);
            if changed {
                changed_slot_tags.push((slot.slot, slot.tag.clone()));
            }
        }

        target_src.cached_nodes = materialize_cached_nodes_for_source(target_src, &next_st.slots);
        target_src.last_updated_unix = next_st.last_scan_unix;
        target_src.sub_last_error = next_st.last_error.clone();

        let compiled_cfg = match crate::config_gen::compile_core_config(&preview) {
            Ok(cfg) => cfg,
            Err(e) => {
                let msg = format!("compile_core_config rejected candidate: {e}");
                record_error_on_prev(&msg);
                anyhow::bail!("{msg}");
            }
        };
        let eff_core_path = CoreManager::effective_core_config_path_for(state, &preview.settings);
        if let Some(bin) = validate_core_bin
            && !bin.trim().is_empty()
            && Path::new(bin).is_file()
        {
            let use_yaml = crate::store::is_yaml_store_path(&eff_core_path);
            let overlay_opt = (!preview.settings.core_overlay_path.trim().is_empty())
                .then_some(preview.settings.core_overlay_path.as_str());
            let target_tags: std::collections::HashSet<String> = next_st
                .slots
                .iter()
                .map(|s| s.tag.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect();
            let check_res = check_warp_auto_candidate_quarantine_aware(
                &preview,
                compiled_cfg,
                source_id,
                &target_tags,
                |cfg| async move {
                    CoreManager::run_core_check_with_ext_and_overlay(
                        bin,
                        &cfg,
                        use_yaml,
                        overlay_opt,
                    )
                    .await
                },
            )
            .await;
            if let Err(e) = check_res {
                let msg = format!("tachyon-core check failed before commit: {e}");
                record_error_on_prev(&msg);
                anyhow::bail!("{msg}");
            }
        }
        changed_slot_tags
    };

    let pending_path = pending_state_file_path(st_path);
    save_state_file(&pending_path, next_st)?;

    let patch_outcome = match Box::pin(transaction::commit_patched_transaction_boxed_core(
        state,
        "warp_auto",
        transaction::MAX_PATCH_GENERATION_RETRIES,
        before_commit_hook,
        |store| {
            let Some(target_src) = store
                .outbound_sources
                .iter_mut()
                .find(|s| s.id == source_id && s.source_type == "warp_auto")
            else {
                return transaction::StorePatchOutcome::Abort(None);
            };
            if source_config_hash(target_src) != scan_hash {
                return transaction::StorePatchOutcome::Abort(None);
            }
            let prev_snapshot = PrevWarpSourceSnapshot {
                cached_nodes: target_src.cached_nodes.clone(),
                last_updated_unix: target_src.last_updated_unix,
                sub_last_error: target_src.sub_last_error.clone(),
            };
            target_src.cached_nodes =
                materialize_cached_nodes_for_source(target_src, &next_st.slots);
            target_src.last_updated_unix = next_st.last_scan_unix;
            target_src.sub_last_error = next_st.last_error.clone();
            transaction::StorePatchOutcome::Commit(Some(prev_snapshot))
        },
    ))
    .await
    {
        Ok(outcome) => outcome,
        Err(e) => {
            let _ = std::fs::remove_file(&pending_path);
            let msg = e.to_string();
            record_error_on_prev(&msg);
            return Err(e);
        }
    };

    let prev_snapshot = match patch_outcome {
        transaction::StorePatchOutcome::Commit(Some(prev)) => prev,
        transaction::StorePatchOutcome::Commit(None) | transaction::StorePatchOutcome::Abort(_) => {
            let _ = std::fs::remove_file(&pending_path);
            return Ok(TwoPhaseCommitResult::DiscardedStale);
        }
    };

    {
        let d_now = state.data.read().await;
        crate::ubus_bridge::sync_from_store_to_json_and_cache(&d_now);
    }

    match Box::pin(apply_hook(changed_slot_tags)).await {
        ApplyHookOutcome::Ok => {
            if let Some(parent) = st_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            std::fs::rename(&pending_path, st_path)?;
            Ok(TwoPhaseCommitResult::Applied)
        }
        err_outcome => {
            let err_msg = match err_outcome {
                ApplyHookOutcome::CoreRejected(e) => format!("Core apply_or_reload failed: {e}"),
                ApplyHookOutcome::SafeMinimalDowngrade => {
                    "Core downgraded to safe_minimal after candidate apply".to_string()
                }
                ApplyHookOutcome::PostApplySlotFailed(slot, tag) => {
                    format!("Post-apply verification failed for slot #{slot} ({tag})")
                }
                ApplyHookOutcome::Ok => unreachable!(),
            };
            // Targeted rollback mutates only this source's slot fields on the latest live store,
            // preserving concurrent subscription refreshes and user settings edits.
            let _ = Box::pin(transaction::commit_patched_transaction_boxed(
                state,
                "auto_rollback",
                |store| {
                    let Some(target_src) = store
                        .outbound_sources
                        .iter_mut()
                        .find(|s| s.id == source_id && s.source_type == "warp_auto")
                    else {
                        return transaction::StorePatchOutcome::Abort(());
                    };
                    target_src.cached_nodes = prev_snapshot.cached_nodes.clone();
                    target_src.last_updated_unix = prev_snapshot.last_updated_unix;
                    target_src.sub_last_error = prev_snapshot.sub_last_error.clone();
                    transaction::StorePatchOutcome::Commit(())
                },
            ))
            .await;
            {
                let d_now = state.data.read().await;
                crate::ubus_bridge::sync_from_store_to_json_and_cache(&d_now);
            }
            let _ = std::fs::remove_file(&pending_path);
            record_error_on_prev(&err_msg);
            anyhow::bail!("{err_msg}");
        }
    }
}

pub async fn scan_and_reconcile_source(
    core: &Arc<CoreManager>,
    source_id: &str,
    force: bool,
) -> anyhow::Result<WarpAutoPublicStatus> {
    scan_and_reconcile_source_with_cooldown(core, source_id, force, DEFAULT_COOLDOWN_SECS).await
}

pub(super) async fn scan_and_reconcile_source_with_cooldown(
    core: &Arc<CoreManager>,
    source_id: &str,
    force: bool,
    cooldown_secs: i64,
) -> anyhow::Result<WarpAutoPublicStatus> {
    let reg = ActiveScanRegistration::try_register(source_id)
        .ok_or_else(|| anyhow::anyhow!("WARP Auto scan already in progress"))?;
    Box::pin(scan_and_reconcile_source_with_reg(
        core,
        source_id,
        force,
        cooldown_secs,
        reg,
    ))
    .await
}

async fn scan_and_reconcile_source_with_reg(
    core: &Arc<CoreManager>,
    source_id: &str,
    force: bool,
    cooldown_secs: i64,
    reg: ActiveScanRegistration,
) -> anyhow::Result<WarpAutoPublicStatus> {
    let ctrl = Arc::clone(&reg.control);
    let _guard = scan_lock().lock().await;
    cleanup_stale_warp_probe_artifacts();
    let started = Instant::now();
    // Leave 5s headroom before the 180s scan deadline so timeout state persists cleanly.
    let deadline = started + Duration::from_secs(DEFAULT_SCAN_DEADLINE_SECS.saturating_sub(5));

    let data_dir = data_dir_for_state(&core.state);
    let (src_snapshot, settings_snapshot, scan_hash, section_selected, failover_tags_raw) = {
        let d = core.state.data.read().await;
        reconcile_pending_state_in_dir(&data_dir, &d);
        let Some(src) = d
            .outbound_sources
            .iter()
            .find(|s| s.id == source_id && s.source_type == "warp_auto")
            .cloned()
        else {
            anyhow::bail!("Источник WARP Auto '{source_id}' не найден");
        };
        let h = source_config_hash(&src);
        let (sec_sel, ft) = snapshot_protection_parts(&d, &src.id);
        (src, d.settings.clone(), h, sec_sel, ft)
    };
    let (live_proxies, manual_tags, failover_tags) =
        fetch_protected_tags(core, &section_selected, failover_tags_raw).await;
    let core_version = {
        let live = core.state.live.read().await;
        live.core_version.clone()
    };

    let st_path = state_file_path(&data_dir, &src_snapshot.id);
    let prev_st = load_state_file(&st_path).unwrap_or_else(|| WarpAutoStateFile {
        source_id: src_snapshot.id.clone(),
        ..Default::default()
    });
    let mut st = prev_st.clone();
    let now = unix_now_secs();
    if !force && now < st.next_allowed_scan_unix {
        anyhow::bail!(
            "WARP Auto находится на cooldown после ошибки до {}",
            st.next_allowed_scan_unix
        );
    }
    if !st.last_error.is_empty() {
        st.last_error.clear();
        let _ = save_state_file(&st_path, &st);
    }

    // 1. Verify direct WAN reachability before mutating healthy/existing pools.
    ctrl.set_phase("wan_check");
    let wan_ok = check_direct_wan_reachable().await;
    if !wan_ok {
        st.last_scan_unix = now;
        st.last_error = "WAN unreachable — conservative pool preserved".to_string();
        st.last_duration_ms = started.elapsed().as_millis() as u64;
        let _ = save_state_file(&st_path, &st);
        return Ok(to_public_status_with_protection(
            &src_snapshot,
            &st,
            &manual_tags,
            &failover_tags,
        ));
    }
    if ctrl.is_cancelled() {
        anyhow::bail!("Сканирование WARP Auto отменено пользователем");
    }

    // 2. Actively verify existing slots before launching temp discovery.
    ctrl.set_phase("verify_existing");
    let target_count = effective_pool_count(&src_snapshot);
    let core_running_with_slots = st.slots.iter().any(|s| {
        s.health != SlotHealthState::Empty
            && core_proxies_contains_tag(live_proxies.as_ref(), &s.tag)
    });
    if core_running_with_slots {
        for slot in &mut st.slots {
            if ctrl.is_cancelled() || Instant::now() >= deadline {
                break;
            }
            if slot.slot > target_count
                || slot.health == SlotHealthState::Empty
                || slot.endpoint.trim().is_empty()
            {
                continue;
            }
            if core_proxies_contains_tag(live_proxies.as_ref(), &slot.tag) {
                match check_primary_core_slot_delay(core, &slot.tag).await {
                    Ok(delay_ms) => {
                        slot.latency_ms = delay_ms;
                        slot.fail_streak = 0;
                        slot.last_verified_unix = unix_now_secs();
                        slot.last_error.clear();
                        if delay_ms > 1500 {
                            slot.degraded_streak = slot.degraded_streak.saturating_add(1);
                            slot.health = SlotHealthState::Degraded;
                        } else {
                            slot.degraded_streak = 0;
                            slot.health = SlotHealthState::Healthy;
                        }
                    }
                    Err(err_reason) => {
                        slot.fail_streak = slot.fail_streak.saturating_add(1);
                        slot.health = if slot.fail_streak >= 2 {
                            SlotHealthState::Unreachable
                        } else {
                            SlotHealthState::Suspect
                        };
                        slot.last_error = format!("Active delay probe failed: {err_reason}");
                    }
                }
            }
        }
    }

    let needed_slots = count_slots_needing_replacement(
        &src_snapshot,
        &st.slots,
        now,
        cooldown_secs,
        force,
        &manual_tags,
        &failover_tags,
    );
    let store_nodes_synced = !src_snapshot.cached_nodes.is_empty()
        && materialize_cached_nodes_for_source(&src_snapshot, &st.slots).len()
            == src_snapshot.cached_nodes.len();
    if needed_slots == 0 && store_nodes_synced && st.slots.len() == usize::from(target_count) {
        st.last_scan_unix = unix_now_secs();
        st.next_allowed_scan_unix = 0;
        st.consecutive_scan_errors = 0;
        st.last_error.clear();
        st.last_duration_ms = started.elapsed().as_millis() as u64;
        st.last_probes_sent = st
            .slots
            .iter()
            .filter(|s| s.health != SlotHealthState::Empty)
            .count();
        st.last_bytes_downloaded = 0;
        let _ = save_state_file(&st_path, &st);
        return Ok(to_public_status_with_protection(
            &src_snapshot,
            &st,
            &manual_tags,
            &failover_tags,
        ));
    }

    if !check_curl_available().await {
        st.last_scan_unix = now;
        st.last_error = MISSING_CURL_ERROR_MSG.to_string();
        st.last_duration_ms = started.elapsed().as_millis() as u64;
        let _ = save_state_file(&st_path, &st);
        return Ok(to_public_status_with_protection(
            &src_snapshot,
            &st,
            &manual_tags,
            &failover_tags,
        ));
    }

    let core_bin = core.resolve_bin_path().await;
    let proto_parsed = WarpAutoProtocol::parse(&src_snapshot.warp_auto_protocol);
    let need_masque = matches!(
        proto_parsed,
        WarpAutoProtocol::Auto | WarpAutoProtocol::Masque | WarpAutoProtocol::MasqueH2
    );
    let need_wg = proto_parsed == WarpAutoProtocol::Auto || proto_parsed.is_wg_family();

    // 3. Ensure dedicated probe credentials (NEVER reuse active slot WG keys to prevent WG session eviction!)
    ctrl.set_phase("ensure_account");
    let mut probe_bundle = st.masque_shared.clone().unwrap_or_default();
    if let Some(ref pw) = st.probe_wg_account
        && !pw.wg_private_key.is_empty()
    {
        probe_bundle.wg_device_id = pw.wg_device_id.clone();
        probe_bundle.wg_access_token = pw.wg_access_token.clone();
        probe_bundle.wg_private_key = pw.wg_private_key.clone();
        probe_bundle.wg_peer_public_key = pw.wg_peer_public_key.clone();
        probe_bundle.wg_ipv4 = pw.wg_ipv4.clone();
        probe_bundle.wg_ipv6 = pw.wg_ipv6.clone();
        probe_bundle.wg_reserved = pw.wg_reserved.clone();
    }

    let reg_wg = need_wg && probe_bundle.wg_private_key.is_empty();
    let reg_mq = need_masque && probe_bundle.masque_private_key.is_empty();
    if reg_wg || reg_mq {
        match core.register_warp_account_bundle(reg_wg, reg_mq).await {
            Ok(fresh) => {
                if reg_wg {
                    probe_bundle.wg_device_id = fresh.wg_device_id.clone();
                    probe_bundle.wg_access_token = fresh.wg_access_token.clone();
                    probe_bundle.wg_private_key = fresh.wg_private_key.clone();
                    probe_bundle.wg_peer_public_key = fresh.wg_peer_public_key.clone();
                    probe_bundle.wg_ipv4 = fresh.wg_ipv4.clone();
                    probe_bundle.wg_ipv6 = fresh.wg_ipv6.clone();
                    probe_bundle.wg_reserved = fresh.wg_reserved.clone();
                    st.probe_wg_account = Some(fresh.clone());
                }
                if reg_mq {
                    probe_bundle.masque_device_id = fresh.masque_device_id;
                    probe_bundle.masque_access_token = fresh.masque_access_token;
                    probe_bundle.masque_private_key = fresh.masque_private_key;
                    probe_bundle.masque_peer_public_key = fresh.masque_peer_public_key;
                    probe_bundle.masque_ipv4 = fresh.masque_ipv4;
                    probe_bundle.masque_ipv6 = fresh.masque_ipv6;
                    st.masque_shared = Some(probe_bundle.clone());
                }
            }
            Err(e) => {
                st.last_scan_unix = now;
                st.consecutive_scan_errors = st.consecutive_scan_errors.saturating_add(1);
                let backoff = [60i64, 120, 300, 900, 1800]
                    .get(usize::try_from(st.consecutive_scan_errors.saturating_sub(1)).unwrap_or(4))
                    .copied()
                    .unwrap_or(1800);
                st.next_allowed_scan_unix = now + backoff;
                st.last_error = format!("WARP registration error: {e}");
                st.last_duration_ms = started.elapsed().as_millis() as u64;
                let _ = save_state_file(&st_path, &st);
                anyhow::bail!("{}", st.last_error);
            }
        }
    }

    // 4. Candidate discovery (built-in native Pure-Rust UDP/AWG/QUIC scanner or fallback pool)
    ctrl.set_phase("discovery");
    let _scanner_mode = ScannerBackend::parse(&src_snapshot.warp_auto_scanner);
    let mut candidates = Vec::new();
    let mut discovered_wg_ports = Vec::new();
    let mut scanner_used = "built_in".to_string();
    let mut non_fatal_scanner_note = String::new();

    match run_native_warp_accelerator(
        &src_snapshot,
        &probe_bundle,
        Some(&ctrl),
        deadline,
        needed_slots.saturating_add(6),
    )
    .await
    {
        Ok(outcome) if !outcome.candidates.is_empty() => {
            scanner_used = "native".to_string();
            candidates = outcome.candidates;
            discovered_wg_ports = outcome.discovered_wg_ports;
        }
        Ok(outcome) => {
            discovered_wg_ports = outcome.discovered_wg_ports;
            if ctrl.is_cancelled() {
                anyhow::bail!("Сканирование WARP Auto отменено пользователем");
            }
        }
        Err(e) => {
            if ctrl.is_cancelled() {
                anyhow::bail!("Сканирование WARP Auto отменено пользователем");
            }
            non_fatal_scanner_note = format!("Нативный сканер завершился с предупреждением ({e})");
        }
    }

    if candidates.is_empty() {
        candidates = generate_candidate_endpoints(&src_snapshot, 10);
    } else if candidates.len() < 4 {
        let mut seen: HashSet<String> = candidates
            .iter()
            .map(|c| format!("{}:{}", c.protocol, c.endpoint))
            .collect();
        for fallback in generate_candidate_endpoints(&src_snapshot, 6) {
            if seen.insert(format!("{}:{}", fallback.protocol, fallback.endpoint)) {
                candidates.push(fallback);
            }
        }
    }

    // 5. Probe only enough candidates to satisfy needed replacements (+2 spares), low-RAM capped.
    ctrl.set_phase("probing");
    let cap_verified = needed_slots.saturating_add(2).max(4);
    let low_ram = is_low_ram_host();
    let mq_batch_size = if low_ram {
        cap_verified.clamp(2, 4)
    } else {
        cap_verified.clamp(3, 6)
    };

    let (mut mq_cands, wg_cands): (Vec<_>, Vec<_>) = candidates
        .iter()
        .cloned()
        .partition(|c| c.protocol == "masque" || c.protocol == "masque-h2");
    // Probe :443 and :8443 MASQUE endpoints first so dead non-443 fallback ports never delay healthy hits.
    mq_cands.sort_by_key(|c| match c.port {
        443 => 0u8,
        8443 => 1u8,
        _ => 2u8,
    });
    if scanner_used == "built_in" {
        let mut fallback_non_primary_kept = 0usize;
        mq_cands.retain(|c| {
            if c.protocol != "masque" || c.port == 443 || c.port == 8443 {
                true
            } else if fallback_non_primary_kept < 2 {
                fallback_non_primary_kept += 1;
                true
            } else {
                false
            }
        });
    }

    let total_candidates = mq_cands.len() + wg_cands.len();
    ctrl.set_counts(0, total_candidates, 0);

    let mut all_verified = Vec::new();
    let mut filtered_geo = 0usize;
    let mut filtered_data = 0usize;
    let mut filtered_apps = 0usize;
    let mut observed_geo_samples: Vec<String> = Vec::new();
    let mut app_reject_reasons: HashMap<String, usize> = HashMap::new();
    let mut probes_sent = 0usize;
    let mut bytes_downloaded = 0usize;
    let mut probed_total = 0usize;
    let mut meta_ok_total = 0usize;
    let mut aborted_msg: Option<String> = None;
    let route_settings = ProbeCoreRouteSettings::from_settings(&settings_snapshot);
    let tier =
        service_discovery::ResourceTier::parse_or_auto(&src_snapshot.warp_auto_resource_tier);
    let scan_budget = Arc::new(service_discovery::ScanBudgetTracker::for_tier(tier));
    let shared_matrix = Arc::new(StdMutex::new(
        service_discovery::load_runtime_compatibility_matrix(),
    ));
    let wan_route_fp = tokio::task::spawn_blocking(service_discovery::detect_wan_route_fingerprint)
        .await
        .unwrap_or_else(|_| "wan:unknown".to_string());
    let wan6_avail = tokio::task::spawn_blocking(crate::store::detect_wan6_runtime_available)
        .await
        .unwrap_or(false);
    let net_ctx = service_discovery::compute_network_context_hash(
        &settings_snapshot,
        &src_snapshot,
        wan6_avail,
        &wan_route_fp,
        &probe_bundle,
    );

    let mut startup_error_note: Option<String> = None;
    let mut tried_endpoints: HashSet<String> = HashSet::new();
    let auto_geo_mode = WarpAutoProtocol::parse(&src_snapshot.warp_auto_protocol)
        == WarpAutoProtocol::Auto
        && has_geo_filters(&src_snapshot);

    for chunk in mq_cands.chunks(mq_batch_size) {
        if all_verified.len() >= cap_verified {
            break;
        }
        if ctrl.is_cancelled() {
            aborted_msg = Some("cancelled_by_user".to_string());
            break;
        }
        if Instant::now() >= deadline {
            aborted_msg = Some("scan_timeout".to_string());
            break;
        }
        for c in chunk {
            tried_endpoints.insert(c.endpoint.clone());
        }
        let rem_need = cap_verified.saturating_sub(all_verified.len());
        let res = verify_candidates_batch_isolated(BatchProbeParams {
            core_bin: &core_bin,
            src: &src_snapshot,
            batch: chunk,
            bundle: &probe_bundle,
            early_stop_at: rem_need,
            base_checked: probed_total,
            total_candidates,
            base_found: all_verified.len(),
            ctrl: Some(&ctrl),
            deadline,
            data_dir: &data_dir,
            core_version: &core_version,
            route_settings: &route_settings,
            net_ctx: &net_ctx,
            scan_budget: &scan_budget,
            matrix: &shared_matrix,
        })
        .await;
        filtered_geo += res.filtered_geo;
        filtered_data += res.filtered_data;
        filtered_apps += res.filtered_apps;
        extend_unique_geo_samples(&mut observed_geo_samples, res.observed_geo_samples);
        merge_app_reject_reasons(&mut app_reject_reasons, res.app_reject_reasons);
        probes_sent += res.probes_sent;
        bytes_downloaded += res.bytes_downloaded;
        probed_total += res.probed_count;
        meta_ok_total += res.meta_ok_count;
        if res.startup_error.is_some() {
            startup_error_note = res.startup_error;
        }
        let fast_geo_switch = auto_geo_mode
            && res.verified.is_empty()
            && res.meta_ok_count > 0
            && res.filtered_geo > 0
            && !wg_cands.is_empty();
        all_verified.extend(res.verified);
        if let Some(reason) = res.aborted_reason {
            aborted_msg = Some(reason);
            break;
        }
        if fast_geo_switch {
            break;
        }
    }

    let wg_batch_size = if low_ram { 4 } else { 6 };
    let mut stage1_timeout_wg: Vec<CandidateEndpoint> = Vec::new();
    let mut stage1_timeout_seen: HashSet<String> = HashSet::new();
    if aborted_msg.is_none() {
        for chunk in wg_cands.chunks(wg_batch_size) {
            if all_verified.len() >= cap_verified {
                break;
            }
            if ctrl.is_cancelled() {
                aborted_msg = Some("cancelled_by_user".to_string());
                break;
            }
            if Instant::now() >= deadline {
                aborted_msg = Some("scan_timeout".to_string());
                break;
            }
            for c in chunk {
                tried_endpoints.insert(c.endpoint.clone());
            }
            let rem_need = cap_verified.saturating_sub(all_verified.len());
            let res = verify_candidates_batch_isolated(BatchProbeParams {
                core_bin: &core_bin,
                src: &src_snapshot,
                batch: chunk,
                bundle: &probe_bundle,
                early_stop_at: rem_need,
                base_checked: probed_total,
                total_candidates,
                base_found: all_verified.len(),
                ctrl: Some(&ctrl),
                deadline,
                data_dir: &data_dir,
                core_version: &core_version,
                route_settings: &route_settings,
                net_ctx: &net_ctx,
                scan_budget: &scan_budget,
                matrix: &shared_matrix,
            })
            .await;
            filtered_geo += res.filtered_geo;
            filtered_data += res.filtered_data;
            filtered_apps += res.filtered_apps;
            extend_unique_geo_samples(&mut observed_geo_samples, res.observed_geo_samples);
            merge_app_reject_reasons(&mut app_reject_reasons, res.app_reject_reasons);
            probes_sent += res.probes_sent;
            bytes_downloaded += res.bytes_downloaded;
            probed_total += res.probed_count;
            meta_ok_total += res.meta_ok_count;
            if res.startup_error.is_some() {
                startup_error_note = res.startup_error;
            }
            for c in chunk {
                if res.meta_failed_endpoints.contains(&c.endpoint)
                    && stage1_timeout_seen.insert(c.endpoint.clone())
                {
                    stage1_timeout_wg.push(c.clone());
                }
            }
            all_verified.extend(res.verified);
            if let Some(reason) = res.aborted_reason {
                aborted_msg = Some(reason);
                break;
            }
        }
    }

    // Polite multi-wave refill on WG/AWG31 whenever needed slots are still unfilled:
    // reuses Phase-0 open ports without re-probing extended ports and skips already-tried IPs.
    if aborted_msg.is_none() && need_wg && all_verified.len() < needed_slots && !ctrl.is_cancelled()
    {
        let wg_proto = match WarpAutoProtocol::parse(&src_snapshot.warp_auto_protocol) {
            WarpAutoProtocol::Wg => "wg",
            WarpAutoProtocol::Awg20 => "awg20",
            _ => "awg31",
        };
        for _wave in 0..2 {
            if all_verified.len() >= needed_slots
                || ctrl.is_cancelled()
                || Instant::now() + Duration::from_secs(18) >= deadline
            {
                break;
            }
            let Ok(wave_cands) = run_native_warp_accelerator_wave(
                &src_snapshot,
                &probe_bundle,
                Some(&ctrl),
                deadline,
                wg_proto,
                &discovered_wg_ports,
                &tried_endpoints,
            )
            .await
            else {
                break;
            };
            if wave_cands.is_empty() {
                break;
            }
            for chunk in wave_cands.chunks(wg_batch_size) {
                if all_verified.len() >= cap_verified {
                    break;
                }
                if ctrl.is_cancelled() {
                    aborted_msg = Some("cancelled_by_user".to_string());
                    break;
                }
                if Instant::now() >= deadline {
                    aborted_msg = Some("scan_timeout".to_string());
                    break;
                }
                for c in chunk {
                    tried_endpoints.insert(c.endpoint.clone());
                }
                let rem_need = cap_verified.saturating_sub(all_verified.len());
                let res = verify_candidates_batch_isolated(BatchProbeParams {
                    core_bin: &core_bin,
                    src: &src_snapshot,
                    batch: chunk,
                    bundle: &probe_bundle,
                    early_stop_at: rem_need,
                    base_checked: probed_total,
                    total_candidates,
                    base_found: all_verified.len(),
                    ctrl: Some(&ctrl),
                    deadline,
                    data_dir: &data_dir,
                    core_version: &core_version,
                    route_settings: &route_settings,
                    net_ctx: &net_ctx,
                    scan_budget: &scan_budget,
                    matrix: &shared_matrix,
                })
                .await;
                filtered_geo += res.filtered_geo;
                filtered_data += res.filtered_data;
                filtered_apps += res.filtered_apps;
                extend_unique_geo_samples(&mut observed_geo_samples, res.observed_geo_samples);
                merge_app_reject_reasons(&mut app_reject_reasons, res.app_reject_reasons);
                probes_sent += res.probes_sent;
                bytes_downloaded += res.bytes_downloaded;
                probed_total += res.probed_count;
                meta_ok_total += res.meta_ok_count;
                if res.startup_error.is_some() {
                    startup_error_note = res.startup_error;
                }
                for c in chunk {
                    if res.meta_failed_endpoints.contains(&c.endpoint)
                        && stage1_timeout_seen.insert(c.endpoint.clone())
                    {
                        stage1_timeout_wg.push(c.clone());
                    }
                }
                all_verified.extend(res.verified);
                if let Some(reason) = res.aborted_reason {
                    aborted_msg = Some(reason);
                    break;
                }
            }
            if aborted_msg.is_some() {
                break;
            }
        }
    }

    // One fresh-src_port isolated retry batch for Stage-1 timed-out WG/AWG candidates (TSPU 5-tuple mitigation).
    if aborted_msg.is_none()
        && need_wg
        && all_verified.len() < needed_slots
        && !stage1_timeout_wg.is_empty()
        && !ctrl.is_cancelled()
        && Instant::now() + Duration::from_secs(14) < deadline
    {
        let retry_batch: Vec<CandidateEndpoint> =
            stage1_timeout_wg.into_iter().take(wg_batch_size).collect();
        let rem_need = cap_verified.saturating_sub(all_verified.len());
        let res = verify_candidates_batch_isolated(BatchProbeParams {
            core_bin: &core_bin,
            src: &src_snapshot,
            batch: &retry_batch,
            bundle: &probe_bundle,
            early_stop_at: rem_need,
            base_checked: probed_total,
            total_candidates,
            base_found: all_verified.len(),
            ctrl: Some(&ctrl),
            deadline,
            data_dir: &data_dir,
            core_version: &core_version,
            route_settings: &route_settings,
            net_ctx: &net_ctx,
            scan_budget: &scan_budget,
            matrix: &shared_matrix,
        })
        .await;
        filtered_geo += res.filtered_geo;
        filtered_data += res.filtered_data;
        filtered_apps += res.filtered_apps;
        extend_unique_geo_samples(&mut observed_geo_samples, res.observed_geo_samples);
        merge_app_reject_reasons(&mut app_reject_reasons, res.app_reject_reasons);
        probes_sent += res.probes_sent;
        bytes_downloaded += res.bytes_downloaded;
        probed_total += res.probed_count;
        meta_ok_total += res.meta_ok_count;
        if res.startup_error.is_some() {
            startup_error_note = res.startup_error;
        }
        all_verified.extend(res.verified);
        if let Some(reason) = res.aborted_reason {
            aborted_msg = Some(reason);
        }
    }

    // Lazy SNI recovery backup if built-in MASQUE endpoints failed with default SNI
    // (or default SNI handshake failed inside tachyon-core despite QUIC Initial reply).
    if aborted_msg.is_none()
        && need_masque
        && opt_trimmed(src_snapshot.warp_auto_sni.as_deref()).is_none()
        && all_verified.is_empty()
        && probed_total > 0
        && meta_ok_total == 0
        && !ctrl.is_cancelled()
        && Instant::now() + Duration::from_secs(10) < deadline
        && let Some((mq_proto, fallback_sni)) = discover_working_masque_sni(
            &src_snapshot.warp_auto_protocol,
            Duration::from_millis(850),
            Some(&ctrl),
            deadline,
        )
        .await
    {
        let sni_cands: Vec<CandidateEndpoint> = BUILTIN_MASQUE_H3_IPS
            .iter()
            .map(|ip| CandidateEndpoint {
                protocol: mq_proto.to_string(),
                endpoint: format!("{ip}:443"),
                host: (*ip).to_string(),
                port: 443,
                sni: fallback_sni.clone(),
            })
            .collect();
        let rem_need = cap_verified.saturating_sub(all_verified.len());
        let res = verify_candidates_batch_isolated(BatchProbeParams {
            core_bin: &core_bin,
            src: &src_snapshot,
            batch: &sni_cands,
            bundle: &probe_bundle,
            early_stop_at: rem_need,
            base_checked: probed_total,
            total_candidates,
            base_found: all_verified.len(),
            ctrl: Some(&ctrl),
            deadline,
            data_dir: &data_dir,
            core_version: &core_version,
            route_settings: &route_settings,
            net_ctx: &net_ctx,
            scan_budget: &scan_budget,
            matrix: &shared_matrix,
        })
        .await;
        filtered_geo += res.filtered_geo;
        filtered_data += res.filtered_data;
        filtered_apps += res.filtered_apps;
        extend_unique_geo_samples(&mut observed_geo_samples, res.observed_geo_samples);
        merge_app_reject_reasons(&mut app_reject_reasons, res.app_reject_reasons);
        probes_sent += res.probes_sent;
        bytes_downloaded += res.bytes_downloaded;
        probed_total += res.probed_count;
        meta_ok_total += res.meta_ok_count;
        if res.startup_error.is_some() {
            startup_error_note = res.startup_error;
        }
        all_verified.extend(res.verified);
        if let Some(reason) = res.aborted_reason {
            aborted_msg = Some(reason);
        }
    }

    // Invalid WARP profile recovery: if WAN is up yet >=3 probes yielded 0 handshakes/meta,
    // re-register probe credentials AT MOST ONCE per scan and retry a small batch.
    if aborted_msg.is_none()
        && probed_total >= 3
        && meta_ok_total == 0
        && !ctrl.is_cancelled()
        && Instant::now() + Duration::from_secs(10) < deadline
        && let Ok(fresh) = core
            .register_warp_account_bundle(need_wg, need_masque)
            .await
    {
        if need_wg {
            probe_bundle.wg_device_id = fresh.wg_device_id.clone();
            probe_bundle.wg_access_token = fresh.wg_access_token.clone();
            probe_bundle.wg_private_key = fresh.wg_private_key.clone();
            probe_bundle.wg_peer_public_key = fresh.wg_peer_public_key.clone();
            probe_bundle.wg_ipv4 = fresh.wg_ipv4.clone();
            probe_bundle.wg_ipv6 = fresh.wg_ipv6.clone();
            probe_bundle.wg_reserved = fresh.wg_reserved.clone();
            st.probe_wg_account = Some(fresh.clone());
        }
        if need_masque {
            probe_bundle.masque_device_id = fresh.masque_device_id;
            probe_bundle.masque_access_token = fresh.masque_access_token;
            probe_bundle.masque_private_key = fresh.masque_private_key;
            probe_bundle.masque_peer_public_key = fresh.masque_peer_public_key;
            probe_bundle.masque_ipv4 = fresh.masque_ipv4;
            probe_bundle.masque_ipv6 = fresh.masque_ipv6;
            st.masque_shared = Some(probe_bundle.clone());
        }
        let retry_net_ctx = service_discovery::compute_network_context_hash(
            &settings_snapshot,
            &src_snapshot,
            wan6_avail,
            &wan_route_fp,
            &probe_bundle,
        );
        let retry_cands: Vec<CandidateEndpoint> = candidates.into_iter().take(4).collect();
        let res = verify_candidates_batch_isolated(BatchProbeParams {
            core_bin: &core_bin,
            src: &src_snapshot,
            batch: &retry_cands,
            bundle: &probe_bundle,
            early_stop_at: cap_verified,
            base_checked: probed_total,
            total_candidates,
            base_found: all_verified.len(),
            ctrl: Some(&ctrl),
            deadline,
            data_dir: &data_dir,
            core_version: &core_version,
            route_settings: &route_settings,
            net_ctx: &retry_net_ctx,
            scan_budget: &scan_budget,
            matrix: &shared_matrix,
        })
        .await;
        filtered_geo += res.filtered_geo;
        filtered_data += res.filtered_data;
        filtered_apps += res.filtered_apps;
        extend_unique_geo_samples(&mut observed_geo_samples, res.observed_geo_samples);
        merge_app_reject_reasons(&mut app_reject_reasons, res.app_reject_reasons);
        probes_sent += res.probes_sent;
        bytes_downloaded += res.bytes_downloaded;
        probed_total += res.probed_count;
        meta_ok_total += res.meta_ok_count;
        if res.startup_error.is_some() {
            startup_error_note = res.startup_error;
        }
        all_verified.extend(res.verified);
        if let Some(reason) = res.aborted_reason {
            aborted_msg = Some(reason);
        }
    }

    service_discovery::flush_runtime_compatibility_matrix(&shared_matrix, unix_now_secs());

    match resolve_scan_abort_decision(
        aborted_msg.as_deref(),
        all_verified.len(),
        usize::from(effective_pool_count(&src_snapshot)),
        filtered_apps,
        &app_reject_reasons,
        DEFAULT_SCAN_DEADLINE_SECS,
    ) {
        ScanAbortDecision::Continue { non_fatal_note } => {
            if let Some(note) = non_fatal_note {
                if non_fatal_scanner_note.is_empty() {
                    non_fatal_scanner_note = note;
                } else {
                    non_fatal_scanner_note.push_str("; ");
                    non_fatal_scanner_note.push_str(&note);
                }
            }
        }
        ScanAbortDecision::Abort { error_message } => {
            st.last_scan_unix = unix_now_secs();
            st.last_error = error_message.clone();
            st.scanner_used = scanner_used;
            st.last_candidates_count =
                all_verified.len() + filtered_geo + filtered_data + filtered_apps;
            st.filtered_out_geo = filtered_geo;
            st.filtered_out_data = filtered_data;
            st.filtered_out_apps = filtered_apps;
            st.last_duration_ms = started.elapsed().as_millis() as u64;
            st.last_probes_sent = probes_sent;
            st.last_bytes_downloaded = bytes_downloaded;
            let _ = save_state_file(&st_path, &st);
            anyhow::bail!("{error_message}");
        }
    }

    ctrl.set_phase("reconciling");
    let ranked = rank_verified_candidates(&src_snapshot, &all_verified);
    let (mut next_slots, plan) = plan_pool_reconciliation_with_protection(
        &src_snapshot,
        wan_ok,
        &st.slots,
        &ranked,
        unix_now_secs(),
        cooldown_secs,
        force,
        &manual_tags,
        &failover_tags,
    );

    // Ensure every active AWG/WG slot owns an independent WG registration key distinct from probe_bundle
    // and every other active slot so primary tachyon-core never contends on shared WG keys.
    let mut used_wg_keys: HashSet<String> = HashSet::new();
    if !probe_bundle.wg_private_key.is_empty() {
        used_wg_keys.insert(probe_bundle.wg_private_key.clone());
    }
    let mut registered_fresh_wg_count: usize = 0;
    for slot in &mut next_slots {
        let is_wg_proto = is_wg_family_protocol(&slot.protocol);
        if slot.health == SlotHealthState::Empty || slot.endpoint.is_empty() {
            continue;
        }
        if is_wg_proto {
            let clash = !slot.account.wg_private_key.is_empty()
                && used_wg_keys.contains(&slot.account.wg_private_key);
            if slot.account.wg_private_key.is_empty() || clash {
                if registered_fresh_wg_count > 0 {
                    tokio::time::sleep(Duration::from_millis(350)).await;
                }
                match core.register_warp_account_bundle(true, false).await {
                    Ok(slot_wg) => {
                        slot.account = slot_wg;
                        registered_fresh_wg_count += 1;
                    }
                    Err(e) => {
                        let redacted = crate::crypto_gen::redact_string(&e.to_string());
                        core.state.live.write().await.push_event(
                            "warn",
                            "warp_auto",
                            &format!(
                                "WARP Auto '{}' slot #{} fresh WG key registration failed ({redacted}); reusing probe bundle",
                                src_snapshot.id, slot.slot
                            ),
                        );
                        if slot.account.wg_private_key.is_empty() {
                            slot.account = probe_bundle.clone();
                        }
                    }
                }
            }
            if !slot.account.wg_private_key.is_empty() {
                used_wg_keys.insert(slot.account.wg_private_key.clone());
            }
        } else if slot.account.masque_private_key.is_empty() {
            slot.account = probe_bundle.clone();
        }
    }

    st.config_hash = scan_hash.clone();
    st.last_scan_unix = unix_now_secs();
    if plan.aborted_reason.is_some() {
        st.consecutive_scan_errors = st.consecutive_scan_errors.saturating_add(1);
        let backoff = [300i64, 600, 1200, 1800]
            .get(usize::try_from(st.consecutive_scan_errors.saturating_sub(1)).unwrap_or(3))
            .copied()
            .unwrap_or(1800);
        st.next_allowed_scan_unix = st.last_scan_unix + backoff;
    } else {
        st.next_allowed_scan_unix = 0;
        st.consecutive_scan_errors = 0;
    }
    st.last_error = match plan.aborted_reason.as_deref() {
        Some("no_qualifying_candidates") => format_no_qualifying_candidates_error(
            &src_snapshot.warp_auto_protocol,
            startup_error_note.as_deref(),
            probed_total,
            meta_ok_total,
            filtered_apps,
            filtered_data,
            filtered_geo,
            &observed_geo_samples,
        ),
        Some(other) => other.to_string(),
        None => non_fatal_scanner_note.clone(),
    };
    st.scanner_used = scanner_used;
    st.last_candidates_count = all_verified.len() + filtered_geo + filtered_data + filtered_apps;
    st.filtered_out_geo = filtered_geo;
    st.filtered_out_data = filtered_data;
    st.filtered_out_apps = filtered_apps;
    st.last_duration_ms = started.elapsed().as_millis() as u64;
    st.last_probes_sent = probes_sent;
    st.last_bytes_downloaded = bytes_downloaded;
    st.slots = next_slots;

    // Abort BEFORE any state/store write if user modified or deleted source mid-scan
    {
        let d_check = core.state.data.read().await;
        let still_same = d_check
            .outbound_sources
            .iter()
            .find(|s| s.id == src_snapshot.id && s.source_type == "warp_auto")
            .is_some_and(|s| source_config_hash(s) == scan_hash);
        if !still_same {
            anyhow::bail!(
                "Настройки WARP Auto '{}' изменены или удалены во время сканирования — результаты отброшены",
                src_snapshot.id
            );
        }
    }

    if plan.config_changed {
        ctrl.set_phase("applying");
        let fresh_wg_registered = registered_fresh_wg_count > 0;
        let mut failed_endpoints: HashSet<String> = HashSet::new();
        for apply_attempt in 0..4usize {
            let core_clone = Arc::clone(core);
            let src_id_for_log = src_snapshot.id.clone();
            let slot_meta: HashMap<u8, (String, String)> = st
                .slots
                .iter()
                .map(|s| (s.slot, (s.protocol.clone(), s.endpoint.clone())))
                .collect();
            let failed_slot_list =
                Arc::new(std::sync::Mutex::new(Vec::<(u8, String, String)>::new()));
            let failed_slot_list_hook = Arc::clone(&failed_slot_list);
            let partial_failed_slots =
                Arc::new(std::sync::Mutex::new(Vec::<(u8, String, String)>::new()));
            let partial_failed_slots_hook = Arc::clone(&partial_failed_slots);
            let is_last_attempt =
                apply_attempt == 3 || Instant::now() + Duration::from_secs(12) >= deadline;
            let commit_res = apply_reconciled_pool_with_hooks(
                ApplyPoolParams {
                    state: &core.state,
                    source_id: &src_snapshot.id,
                    scan_hash: &scan_hash,
                    st_path: &st_path,
                    prev_st: &prev_st,
                    next_st: &st,
                    validate_core_bin: Some(&core_bin),
                },
                move |changed_slot_tags| async move {
                    if let Err(e) = core_clone.apply_or_reload().await {
                        return ApplyHookOutcome::CoreRejected(e.to_string());
                    }
                    if core_clone.state.live.read().await.safe_minimal_active {
                        return ApplyHookOutcome::SafeMinimalDowngrade;
                    }
                    let post_live = core_clone.state.live.read().await.core_running;
                    if post_live && !changed_slot_tags.is_empty() {
                        tokio::time::sleep(Duration::from_millis(
                            if apply_attempt == 0 && fresh_wg_registered {
                                2500
                            } else {
                                500
                            },
                        ))
                        .await;
                        let post_proxies = tokio::time::timeout(
                            Duration::from_millis(1500),
                            core_clone.clash_request("GET", "/proxies", None),
                        )
                        .await
                        .ok()
                        .and_then(Result::ok);

                        let mut check_handles = Vec::new();
                        for (slot_num, tag) in changed_slot_tags {
                            if core_proxies_contains_tag(post_proxies.as_ref(), &tag) {
                                let core_task = Arc::clone(&core_clone);
                                check_handles.push(tokio::spawn(async move {
                                    let mut check_res =
                                        check_primary_core_slot_delay(&core_task, &tag).await;
                                    if let Err(ref reason) = check_res
                                        && should_retry_post_apply_404(reason)
                                    {
                                        tokio::time::sleep(Duration::from_millis(400)).await;
                                        check_res =
                                            check_primary_core_slot_delay(&core_task, &tag).await;
                                    }
                                    (slot_num, tag, check_res)
                                }));
                            }
                        }

                        let mut passed_slots: Vec<u8> = Vec::new();
                        let mut failed_slots: Vec<(u8, String, String)> = Vec::new();
                        let mut first_fail_detail = String::new();
                        for h in check_handles {
                            let Ok((slot_num, tag, check_res)) = h.await else {
                                continue;
                            };
                            let (proto, ep) = slot_meta
                                .get(&slot_num)
                                .cloned()
                                .unwrap_or_else(|| (String::new(), String::new()));
                            match check_res {
                                Ok(_) => passed_slots.push(slot_num),
                                Err(reason) => {
                                    core_clone.state.live.write().await.push_event(
                                        "warn",
                                        "warp_auto",
                                        &format!(
                                            "WARP Auto '{src_id_for_log}' post-apply check failed for slot #{slot_num} ({tag}, {proto} {ep}): {reason}"
                                        ),
                                    );
                                    if first_fail_detail.is_empty() {
                                        first_fail_detail = format!("{tag} [{proto} {ep}]: {reason}");
                                    }
                                    failed_slots.push((slot_num, ep, reason));
                                }
                            }
                        }

                        let disposition = if failed_slots.is_empty() {
                            PostApplyDisposition::AllHealthy
                        } else {
                            let failed_are_all_wg = failed_slots.iter().all(|(sn, _, _)| {
                                slot_meta
                                    .get(sn)
                                    .is_some_and(|(p, _)| is_wg_family_protocol(p))
                            });
                            classify_post_apply_outcome(
                                passed_slots.len(),
                                failed_are_all_wg,
                                is_last_attempt,
                            )
                        };
                        match disposition {
                            PostApplyDisposition::AllHealthy => {}
                            PostApplyDisposition::CommitPartialSuspect => {
                                if let Ok(mut g) = partial_failed_slots_hook.lock() {
                                    *g = failed_slots;
                                }
                                return ApplyHookOutcome::Ok;
                            }
                            PostApplyDisposition::RollbackAndRetry => {
                                let first_slot =
                                    failed_slots.first().map(|(s, _, _)| *s).unwrap_or(1);
                                if let Ok(mut g) = failed_slot_list_hook.lock() {
                                    *g = failed_slots;
                                }
                                return ApplyHookOutcome::PostApplySlotFailed(
                                    first_slot,
                                    first_fail_detail,
                                );
                            }
                        }
                    }
                    ApplyHookOutcome::Ok
                },
            )
            .await;

            match commit_res {
                Ok(TwoPhaseCommitResult::DiscardedStale) => {
                    anyhow::bail!(
                        "Настройки WARP Auto '{}' изменены во время сканирования",
                        src_snapshot.id
                    );
                }
                Ok(TwoPhaseCommitResult::Applied) => {
                    let partial_fails = partial_failed_slots
                        .lock()
                        .ok()
                        .map(|g| g.clone())
                        .unwrap_or_default();
                    if !partial_fails.is_empty() {
                        for (slot_num, _ep, reason) in &partial_fails {
                            if let Some(slot) = st.slots.iter_mut().find(|s| s.slot == *slot_num) {
                                slot.health = SlotHealthState::Suspect;
                                slot.fail_streak = 1;
                                slot.last_error = reason.clone();
                            }
                        }
                        let _ = save_state_file(&st_path, &st);
                    }
                    reset_runtime_dial_counters_for_slots(&st.slots);
                    let mut live = core.state.live.write().await;
                    live.push_event(
                        "info",
                        "warp_auto",
                        &format!(
                            "WARP Auto '{}': добавлено {}, заменено {}, сохранено {}",
                            src_snapshot.id,
                            plan.added_slots.len(),
                            plan.replaced_slots.len(),
                            plan.kept_healthy_slots.len()
                        ),
                    );
                    break;
                }
                Err(e) => {
                    let failed_list = failed_slot_list
                        .lock()
                        .ok()
                        .map(|g| g.clone())
                        .unwrap_or_default();
                    if apply_attempt < 3
                        && Instant::now() + Duration::from_secs(12) < deadline
                        && !failed_list.is_empty()
                    {
                        let mut can_retry = false;
                        for (bad_slot, bad_ep, _) in failed_list {
                            let spare_opt = ranked
                                .iter()
                                .find(|cand| {
                                    !failed_endpoints.contains(&cand.endpoint)
                                        && !st.slots.iter().any(|s| {
                                            s.health != SlotHealthState::Empty
                                                && s.endpoint == cand.endpoint
                                        })
                                })
                                .cloned();
                            if let Some(spare) = spare_opt
                                && let Some(slot) = st.slots.iter_mut().find(|s| s.slot == bad_slot)
                            {
                                if !bad_ep.is_empty() {
                                    failed_endpoints.insert(bad_ep);
                                }
                                let now_s = unix_now_secs();
                                slot.protocol = spare.protocol.clone();
                                slot.endpoint = spare.endpoint.clone();
                                slot.host = spare.host.clone();
                                slot.port = spare.port;
                                slot.sni = spare.sni.clone();
                                slot.i1 = spare.i1.clone();
                                slot.colo = spare.colo.clone();
                                slot.colo_country = spare.colo_country.clone();
                                slot.exit_country = spare.exit_country.clone();
                                slot.latency_ms = spare.latency_ms;
                                slot.jitter_ms = spare.jitter_ms;
                                slot.loss_pct = spare.loss_pct;
                                slot.data_ok = spare.data_ok;
                                slot.data_bytes = spare.data_bytes;
                                slot.youtube_ok = spare.youtube_ok;
                                slot.discord_ok = spare.discord_ok;
                                slot.telegram_ok = spare.telegram_ok;
                                slot.custom_url_ok = spare.custom_url_ok;
                                slot.service_evaluations = spare.service_evaluations.clone();
                                slot.service_match_mode = spare.service_match_mode.clone();
                                slot.service_and_matched = spare.service_and_matched;
                                slot.service_any_matched = spare.service_any_matched;
                                slot.health = SlotHealthState::Healthy;
                                slot.fail_streak = 0;
                                slot.degraded_streak = 0;
                                slot.last_dial_ok = 0;
                                slot.last_dial_fail = 0;
                                reset_runtime_dial_counters_for_slots(std::slice::from_ref(slot));
                                slot.last_verified_unix = spare.verified_unix.max(now_s);
                                slot.last_replaced_unix = now_s;
                                slot.last_error.clear();
                                let is_wg_proto = is_wg_family_protocol(&slot.protocol);
                                if is_wg_proto {
                                    if slot.account.wg_private_key.is_empty() {
                                        slot.account = core
                                            .register_warp_account_bundle(true, false)
                                            .await
                                            .unwrap_or_else(|_| probe_bundle.clone());
                                    }
                                } else if slot.account.masque_private_key.is_empty() {
                                    slot.account = probe_bundle.clone();
                                }
                                can_retry = true;
                            } else if st
                                .slots
                                .iter()
                                .find(|s| s.slot == bad_slot)
                                .is_some_and(|s| is_wg_family_protocol(&s.protocol))
                            {
                                // Rebind fresh UDP src_port on retry even when spare candidates are exhausted.
                                can_retry = true;
                            }
                        }
                        if can_retry {
                            continue;
                        }
                    }
                    let _ = core.apply_or_reload().await;
                    return Err(e);
                }
            }
        }
    } else {
        save_state_file(&st_path, &st).map(|_| ())?;
    }

    let status = to_public_status_with_protection(&src_snapshot, &st, &manual_tags, &failover_tags);
    drop(reg);
    cleanup_stale_warp_probe_artifacts();
    Ok(status)
}

pub async fn set_slot_pinned(
    core: &Arc<CoreManager>,
    source_id: &str,
    slot_num: u8,
    pinned: bool,
) -> anyhow::Result<WarpAutoPublicStatus> {
    let patch_outcome = Box::pin(transaction::commit_patched_transaction_boxed(
        &core.state,
        "save",
        |store| {
            let Some(src) = store
                .outbound_sources
                .iter_mut()
                .find(|s| s.id == source_id && s.source_type == "warp_auto")
            else {
                return transaction::StorePatchOutcome::Abort(None);
            };
            if pinned {
                if !src.warp_auto_pinned_slots.contains(&slot_num) {
                    src.warp_auto_pinned_slots.push(slot_num);
                    src.warp_auto_pinned_slots.sort_unstable();
                }
            } else {
                src.warp_auto_pinned_slots.retain(|&s| s != slot_num);
            }
            transaction::StorePatchOutcome::Commit(Some(src.clone()))
        },
    ))
    .await?;
    let src_clone = match patch_outcome {
        transaction::StorePatchOutcome::Commit(Some(src)) => src,
        transaction::StorePatchOutcome::Commit(None) | transaction::StorePatchOutcome::Abort(_) => {
            anyhow::bail!("Источник WARP Auto '{source_id}' не найден");
        }
    };

    let (section_selected, failover_bound) = {
        let d_now = core.state.data.read().await;
        snapshot_protection_parts(&d_now, source_id)
    };
    let (_, manual_tags, failover_tags) =
        fetch_protected_tags(core, &section_selected, failover_bound).await;
    let data_dir = data_dir_for_state(&core.state);
    let st_path = state_file_path(&data_dir, source_id);
    let mut st = load_state_file(&st_path).unwrap_or_else(|| WarpAutoStateFile {
        source_id: source_id.to_string(),
        ..Default::default()
    });
    if let Some(s) = st.slots.iter_mut().find(|x| x.slot == slot_num) {
        s.pinned = pinned;
        let _ = save_state_file(&st_path, &st);
    }
    Ok(to_public_status_with_protection(
        &src_clone,
        &st,
        &manual_tags,
        &failover_tags,
    ))
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct RuntimeDialBaseline {
    pub core_pid: u32,
    pub dial_ok: u64,
    pub dial_fail: u64,
    pub wg_rx_bytes: u64,
    pub wg_tx_bytes: u64,
}

static RUNTIME_DIAL_COUNTERS: OnceLock<StdMutex<HashMap<String, RuntimeDialBaseline>>> =
    OnceLock::new();

fn runtime_dial_counters() -> &'static StdMutex<HashMap<String, RuntimeDialBaseline>> {
    RUNTIME_DIAL_COUNTERS.get_or_init(|| StdMutex::new(HashMap::new()))
}

fn reset_runtime_dial_counters_for_slots(slots: &[WarpSlotState]) {
    if let Ok(mut guard) = runtime_dial_counters().lock() {
        for slot in slots {
            guard.remove(&slot.tag);
        }
    }
}

fn reset_runtime_dial_counters_for_source(source_id: &str) {
    let prefix = format!("warp-auto-{source_id}-");
    if let Ok(mut guard) = runtime_dial_counters().lock() {
        guard.retain(|tag, _| !tag.starts_with(&prefix));
    }
}

/// Minimum WireGuard TX byte growth across a tick with zero RX bytes treated as a peer blackhole.
const WG_BLACKHOLE_MIN_TX_DELTA_BYTES: u64 = 128;

/// Evaluates delta `dial_ok`/`dial_fail` and WireGuard RX/TX byte counters in RAM
/// (`RUNTIME_DIAL_COUNTERS` or caller-provided map) without writing persistent state JSON on
/// steady-state counter ticks.
/// Returns `(persist_mutated, needs_scan)` — `persist_mutated` is true only when `slot.health`
/// or `slot.fail_streak` changes.
pub(super) fn tick_slot_metrics_in_memory(
    counters: &mut HashMap<String, RuntimeDialBaseline>,
    st: &mut WarpAutoStateFile,
    hm: &HashMap<String, Value>,
    core_pid: u32,
) -> (bool, bool) {
    let mut persist_mutated = false;
    let mut should_scan = false;
    for slot in &mut st.slots {
        let Some(h) = hm.get(&slot.tag) else {
            continue;
        };
        let dial_ok = h.get("dial_ok").and_then(Value::as_u64).unwrap_or(0);
        let dial_fail = h.get("dial_fail").and_then(Value::as_u64).unwrap_or(0);
        let wg_up = h.get("wg_up").and_then(Value::as_bool);
        let wg_rx_bytes = h.get("wg_rx_bytes").and_then(Value::as_u64).unwrap_or(0);
        let wg_tx_bytes = h.get("wg_tx_bytes").and_then(Value::as_u64).unwrap_or(0);
        let wg_age_secs = h.get("wg_last_handshake_age_secs").and_then(Value::as_u64);
        let is_wireguard =
            wg_up.is_some() || h.get("type").and_then(Value::as_str) == Some("WireGuard");

        let effective_pid = if core_pid == 0 { 1 } else { core_pid };
        let Some(prev) = counters.get(&slot.tag).copied() else {
            counters.insert(
                slot.tag.clone(),
                RuntimeDialBaseline {
                    core_pid: effective_pid,
                    dial_ok,
                    dial_fail,
                    wg_rx_bytes,
                    wg_tx_bytes,
                },
            );
            continue;
        };

        let pid_changed = core_pid != 0 && prev.core_pid != 0 && prev.core_pid != core_pid;
        let counters_reset = dial_ok < prev.dial_ok
            || dial_fail < prev.dial_fail
            || wg_rx_bytes < prev.wg_rx_bytes
            || wg_tx_bytes < prev.wg_tx_bytes;
        if pid_changed || counters_reset {
            counters.insert(
                slot.tag.clone(),
                RuntimeDialBaseline {
                    core_pid: effective_pid,
                    dial_ok,
                    dial_fail,
                    wg_rx_bytes,
                    wg_tx_bytes,
                },
            );
            continue;
        }

        let delta_ok = dial_ok.saturating_sub(prev.dial_ok);
        let delta_fail = dial_fail.saturating_sub(prev.dial_fail);
        let delta_wg_rx = wg_rx_bytes.saturating_sub(prev.wg_rx_bytes);
        let delta_wg_tx = wg_tx_bytes.saturating_sub(prev.wg_tx_bytes);
        counters.insert(
            slot.tag.clone(),
            RuntimeDialBaseline {
                core_pid: if core_pid != 0 {
                    core_pid
                } else {
                    prev.core_pid
                },
                dial_ok,
                dial_fail,
                wg_rx_bytes,
                wg_tx_bytes,
            },
        );

        let wg_tx_only_stall = is_wireguard
            && delta_ok == 0
            && delta_wg_rx == 0
            && (delta_wg_tx >= WG_BLACKHOLE_MIN_TX_DELTA_BYTES
                || ((wg_up == Some(false) || wg_age_secs.is_some_and(|age| age > 180))
                    && delta_wg_tx > 0));
        let looks_bad = (wg_up == Some(false) && delta_fail > delta_ok && delta_fail >= 2)
            || (delta_fail >= 2 && delta_ok == 0)
            || wg_tx_only_stall;
        if looks_bad {
            slot.fail_streak = slot.fail_streak.saturating_add(1);
            slot.health = if slot.fail_streak >= 2 {
                should_scan = true;
                SlotHealthState::Unreachable
            } else {
                SlotHealthState::Suspect
            };
            persist_mutated = true;
        } else if (delta_ok > 0 || (is_wireguard && delta_wg_rx > 0)) && slot.fail_streak > 0 {
            slot.fail_streak = 0;
            slot.health = SlotHealthState::Healthy;
            persist_mutated = true;
        }
    }
    (persist_mutated, should_scan)
}

/// Evaluates delta `dial_ok`/`dial_fail` since the previous sample using process-local RAM baselines
/// so long-running nodes avoid periodic NAND rewrites on steady-state dial counter increments.
/// Returns `(persist_mutated, needs_scan)`.
#[cfg_attr(not(test), allow(dead_code))]
pub fn update_slot_health_from_runtime_metrics(
    st: &mut WarpAutoStateFile,
    hm: &HashMap<String, Value>,
    core_pid: u32,
) -> (bool, bool) {
    let mut guard = runtime_dial_counters()
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    tick_slot_metrics_in_memory(&mut guard, st, hm, core_pid)
}

/// Evaluates whether a source needs a state file persist and/or scheduled or reactive repair scan.
/// Returns `(mutated_state_to_save, optional_cooldown_secs_for_scan)`.
pub(super) fn evaluate_warp_auto_tick_action(
    src: &crate::store::OutboundSource,
    st_opt: Option<WarpAutoStateFile>,
    hm: Option<&HashMap<String, Value>>,
    core_pid: u32,
    counters: &mut HashMap<String, RuntimeDialBaseline>,
    now: i64,
    scan_running: bool,
) -> (Option<WarpAutoStateFile>, Option<i64>) {
    if !src.enabled || src.source_type != "warp_auto" || scan_running {
        return (None, None);
    }
    let interval_mins = effective_interval_mins(src);
    if interval_mins == 0 {
        // Manual-only interval (`0`): skip periodic and reactive background scans!
        return (None, None);
    }
    let next_ok = st_opt
        .as_ref()
        .map(|x| x.next_allowed_scan_unix)
        .unwrap_or(0);
    if now < next_ok {
        return (None, None);
    }

    let interval_secs = i64::from(interval_mins) * 60;
    let last_scan = st_opt.as_ref().map(|x| x.last_scan_unix).unwrap_or(0);
    let needs_initial = last_scan == 0 && src.cached_nodes.is_empty();
    let scheduled_due = needs_initial || now.saturating_sub(last_scan) >= interval_secs;

    let mut persist_state = None;
    let mut reactive_repair_ready = false;

    if let Some(mut st) = st_opt {
        let mut needs_repair = false;
        if let Some(hm_map) = hm {
            let (mutated, repair_flag) =
                tick_slot_metrics_in_memory(counters, &mut st, hm_map, core_pid);
            needs_repair = repair_flag;
            if mutated {
                persist_state = Some(st.clone());
            }
        }
        let has_unreachable_ready = st.slots.iter().any(|slot| {
            slot.health != SlotHealthState::Empty
                && !slot.endpoint.is_empty()
                && (slot.health == SlotHealthState::Unreachable || slot.fail_streak >= 2)
                && (slot.last_replaced_unix == 0
                    || now.saturating_sub(slot.last_replaced_unix) >= REACTIVE_REPAIR_COOLDOWN_SECS)
        });
        reactive_repair_ready = (needs_repair || has_unreachable_ready)
            && now.saturating_sub(st.last_scan_unix) >= REACTIVE_SCAN_MIN_GAP_SECS
            && has_unreachable_ready;
    } else if hm.is_some() {
        return (None, Some(DEFAULT_COOLDOWN_SECS));
    }

    let trigger_cooldown = if reactive_repair_ready {
        Some(REACTIVE_REPAIR_COOLDOWN_SECS)
    } else if scheduled_due {
        Some(DEFAULT_COOLDOWN_SECS)
    } else {
        None
    };

    (persist_state, trigger_cooldown)
}

/// Periodic lightweight health monitor & conservative maintenance tick called from `CoreManager::spawn_background_loop`.
pub async fn tick_due_warp_auto_sources(core: &Arc<CoreManager>) {
    let active_sources: Vec<crate::store::OutboundSource> = {
        let data = core.state.data.read().await;
        let now = unix_now_secs();
        let data_dir = data_dir_for_state(&core.state);
        data.outbound_sources
            .iter()
            .filter(|s| s.enabled && s.source_type == "warp_auto" && effective_interval_mins(s) > 0)
            .filter_map(|s| {
                if get_scan_progress(&s.id).running {
                    return None;
                }
                let st_path = state_file_path(&data_dir, &s.id);
                let next_ok = load_state_file(&st_path)
                    .map(|x| x.next_allowed_scan_unix)
                    .unwrap_or(0);
                if now < next_ok {
                    return None;
                }
                Some(s.clone())
            })
            .collect()
    };

    if active_sources.is_empty() {
        return;
    }

    let core_pid = {
        let live = core.state.live.read().await;
        live.core_pid.unwrap_or(0)
    };
    let health_map = core
        .clash_request("GET", "/tachyon/health", None)
        .await
        .ok()
        .and_then(|v| {
            let mut m = HashMap::new();
            for item in v.get("outbounds")?.as_array()? {
                if let Some(tag) = item.get("tag").and_then(Value::as_str) {
                    m.insert(tag.to_string(), item.clone());
                }
            }
            Some(m)
        });

    let now = unix_now_secs();
    let data_dir = data_dir_for_state(&core.state);
    for src in active_sources {
        let st_path = state_file_path(&data_dir, &src.id);
        let st_opt = load_state_file(&st_path);
        let (persist_st, scan_cooldown) = {
            let mut guard = runtime_dial_counters()
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            evaluate_warp_auto_tick_action(
                &src,
                st_opt,
                health_map.as_ref(),
                core_pid,
                &mut guard,
                now,
                get_scan_progress(&src.id).running,
            )
        };
        if let Some(st_to_save) = persist_st {
            let _ = save_state_file(&st_path, &st_to_save);
        }
        if let Some(cooldown) = scan_cooldown {
            let _ = Box::pin(scan_and_reconcile_source_with_cooldown(
                core, &src.id, false, cooldown,
            ))
            .await;
        }
    }
}

async fn check_warp_auto_candidate_quarantine_aware<F, Fut>(
    preview: &crate::store::RouterStoreData,
    initial_cfg: Value,
    source_id: &str,
    target_tags: &std::collections::HashSet<String>,
    mut checker: F,
) -> Result<(), String>
where
    F: FnMut(Value) -> Fut,
    Fut: std::future::Future<Output = Result<(), String>>,
{
    let present_tags = |cfg: &Value| -> std::collections::HashSet<String> {
        cfg.get("outbounds")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|o| o.get("tag").and_then(Value::as_str))
            .filter(|t| target_tags.contains(*t))
            .map(str::to_string)
            .collect()
    };

    let mut cfg = initial_cfg;
    let initial_warp_tags = present_tags(&cfg);
    let mut quarantined: std::collections::BTreeMap<String, String> =
        std::collections::BTreeMap::new();
    let mut last_err: Option<String> = None;

    for _ in 0..16 {
        match checker(cfg.clone()).await {
            Ok(()) => {
                let remaining = present_tags(&cfg);
                if let Some(lost) = initial_warp_tags.difference(&remaining).next() {
                    return Err(format!(
                        "WARP Auto outbound '{lost}' was stripped during validation"
                    ));
                }
                if let Some((k, msg)) = quarantined.iter().find(|(k, _)| {
                    *k == "_core_runtime"
                        || *k == source_id
                        || k.strip_prefix("outbound:")
                            .is_some_and(|t| target_tags.contains(t))
                }) {
                    return Err(format!("{k}: {msg}"));
                }
                return Ok(());
            }
            Err(reason) => {
                let can_continue = CoreManager::apply_quarantine_failure_step(
                    preview,
                    &mut cfg,
                    &mut quarantined,
                    &reason,
                );
                let touches_target = target_tags.iter().any(|t| reason.contains(t.as_str()))
                    || (!source_id.is_empty() && reason.contains(source_id));
                if touches_target {
                    return Err(reason);
                }
                last_err = Some(reason);
                if !can_continue {
                    break;
                }
            }
        }
    }

    Err(last_err.unwrap_or_else(|| "tachyon-core check failed".to_string()))
}

#[cfg(test)]
mod tests;
