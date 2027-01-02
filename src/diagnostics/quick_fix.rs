use super::doctor::*;
use super::*;

pub(super) async fn rollback_snapshot_boxed(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    prev: Box<RouterStoreData>,
) -> bool {
    if Box::pin(transaction::commit_transaction(state, *prev))
        .await
        .is_ok()
    {
        let _ = Box::pin(core.apply_or_reload()).await;
        true
    } else {
        false
    }
}

pub(super) async fn commit_and_reload_boxed(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    reload: bool,
    mutate: impl FnOnce(&mut RouterStoreData),
) -> anyhow::Result<()> {
    let mut candidate = Box::new(state.data.read().await.clone());
    mutate(&mut candidate);
    Box::pin(transaction::commit_transaction(state, *candidate)).await?;
    if reload {
        Box::pin(core.apply_or_reload()).await?;
    }
    Ok(())
}

#[inline(never)]
pub(super) fn qf_core_start(
    core: &Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
    Box::pin(core.start())
}

#[inline(never)]
pub(super) fn qf_core_stop(
    core: &Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
    Box::pin(core.stop())
}

#[inline(never)]
pub(super) fn qf_core_reload(
    core: &Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
    Box::pin(core.apply_or_reload())
}

#[inline(never)]
pub(super) fn qf_apply_net_stack(
    snap: &RouterStoreData,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
    Box::pin(net_stack::reconcile_network_stack(snap))
}

#[inline(never)]
pub(super) fn qf_commit_and_reload<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    reload: bool,
    mutate: fn(&mut RouterStoreData),
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + 'a>> {
    Box::pin(commit_and_reload_boxed(state, core, reload, mutate))
}

#[inline(never)]
pub(super) fn qf_refresh_subs(
    core: &Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<usize>> + Send + '_>> {
    Box::pin(core.refresh_all_subscriptions())
}

#[inline(never)]
pub(super) fn qf_component_action<'a>(
    core: &'a Arc<CoreManager>,
    comp: &'a str,
    act: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Value> + Send + 'a>> {
    Box::pin(core.component_action(comp, act, None))
}

#[inline(never)]
pub(super) fn qf_capture_blackbox<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    reason: &'a str,
) -> std::pin::Pin<
    Box<
        dyn std::future::Future<Output = anyhow::Result<crate::store::BlackboxSummary>> + Send + 'a,
    >,
> {
    Box::pin(watchdog::capture_blackbox(state, core, reason))
}

#[inline(never)]
pub(super) fn qf_commit_tx(
    state: &Arc<AppState>,
    data: Box<RouterStoreData>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
    Box::pin(async move {
        transaction::commit_transaction(state, *data).await?;
        Ok(())
    })
}

#[inline(never)]
pub(super) fn qf_sync_flow_offload(
    snap: &RouterStoreData,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>> {
    Box::pin(net_stack::sync_fw4_flow_offload_guard(snap))
}

#[inline(never)]
pub(super) fn qf_single<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    fix_id: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<String>> + Send + 'a>> {
    Box::pin(apply_quick_fix_single(state, core, fix_id))
}

#[inline(never)]
pub(super) fn is_builtin_non_proxy_outbound(tag: &str) -> bool {
    matches!(
        tag.trim().to_ascii_lowercase().as_str(),
        "block" | "block-out" | "reject" | "dns" | "dns-out"
    )
}

pub(super) fn select_reset_outbound_candidate(
    live_outbounds: &[crate::store::OutboundHealthEntry],
    active_tags: &[String],
) -> Option<String> {
    if active_tags.is_empty() {
        return None;
    }
    let active_set: HashSet<&str> = active_tags.iter().map(String::as_str).collect();
    live_outbounds
        .iter()
        .filter(|o| o.dial_fail > 0 && active_set.contains(o.tag.as_str()))
        .max_by_key(|o| o.dial_fail)
        .map(|o| o.tag.clone())
        .or_else(|| active_tags.first().cloned())
}

pub(super) fn apply_fix_dnsmasq_dropins(
    store: &RouterStoreData,
    conf_dirs: &[std::path::PathBuf],
    adguard_mode: bool,
) {
    if adguard_mode {
        for dir in conf_dirs {
            let _ = std::fs::remove_file(dir.join("tachyon.conf"));
        }
        return;
    }
    let dropin = crate::net_stack::build_dnsmasq_dropin_config(store);
    for dir in conf_dirs {
        if dir.is_dir() {
            let conf_path = dir.join("tachyon.conf");
            let _ = crypto_gen::write_file_with_mode_if_changed(&conf_path, &dropin, 0o644);
        }
    }
}

pub async fn apply_quick_fix(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    fix_id: &str,
) -> anyhow::Result<String> {
    if fix_id.contains(',') {
        let mut results = Vec::new();
        for part in fix_id.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let msg = qf_single(state, core, part).await?;
            results.push(msg);
        }
        anyhow::ensure!(!results.is_empty(), "Пустой список действий quick_fix");
        return Ok(results.join("; "));
    }
    qf_single(state, core, fix_id).await
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub(crate) fn check_routing_table_rules_output_with_aliases(
    ip_rule_out: &str,
    ip_route_out: &str,
    proxy_mode: &str,
    table_aliases: &[String],
) -> Result<(), String> {
    let mode = proxy_mode.trim().to_ascii_lowercase();
    if mode == "tproxy" || mode == "ebpf" {
        let has_rule = ip_rule_out.lines().any(|l| {
            let low = l.to_ascii_lowercase();
            let has_mark = low.contains("fwmark") || low.contains("mark");
            if !has_mark {
                return false;
            }
            let tokens: Vec<&str> = low.split_whitespace().collect();
            tokens.windows(2).any(|pair| {
                (pair[0] == "lookup" || pair[0] == "table")
                    && (pair[1] == "100"
                        || pair[1] == "tachyon"
                        || table_aliases
                            .iter()
                            .any(|a| a.eq_ignore_ascii_case(pair[1])))
            })
        });
        let has_local_route = ip_route_out
            .lines()
            .any(|l| l.contains("local") && l.contains("dev lo"));
        if !has_rule {
            return Err("В `ip rule show` отсутствует правило fwmark -> lookup 100".to_string());
        }
        if !has_local_route {
            return Err("В `ip route show table 100` отсутствует local маршрут dev lo".to_string());
        }
    }
    Ok(())
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub(crate) fn check_routing_table_rules_output(
    ip_rule_out: &str,
    ip_route_out: &str,
    proxy_mode: &str,
) -> Result<(), String> {
    let aliases = crate::net_stack::tproxy_route_table_aliases();
    check_routing_table_rules_output_with_aliases(ip_rule_out, ip_route_out, proxy_mode, aliases)
}

pub(crate) fn parse_http_date_rfc2822(raw: &str) -> Option<i64> {
    // Example: "Sun, 19 Dec 2026 09:44:11 GMT"
    let parts: Vec<&str> = raw.split_whitespace().collect();
    if parts.len() < 5 {
        return None;
    }
    let idx = if parts[0].ends_with(',') { 1 } else { 0 };
    let day: i64 = parts.get(idx)?.parse().ok()?;
    let month: i64 = match parts.get(idx + 1)?.to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };
    let year: i64 = parts.get(idx + 2)?.parse().ok()?;
    let hms: Vec<&str> = parts.get(idx + 3)?.split(':').collect();
    if hms.len() != 3 {
        return None;
    }
    let hour: i64 = hms[0].parse().ok()?;
    let min: i64 = hms[1].parse().ok()?;
    let sec: i64 = hms[2].parse().ok()?;
    if !(1..=31).contains(&day) || year < 1970 || hour > 23 || min > 59 || sec > 60 {
        return None;
    }
    // Howard Hinnant days_from_civil algorithm (Gregorian calendar).
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let m = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hour * 3_600 + min * 60 + sec)
}

pub(super) async fn fetch_http_date_unix(addr: &str) -> Option<i64> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::time::timeout(
        Duration::from_secs(3),
        crate::net_stack::connect_tcp_bypass_host(addr),
    )
    .await
    .ok()?
    .ok()?;
    let req = b"HEAD / HTTP/1.0\r\nHost: 1.1.1.1\r\nConnection: close\r\n\r\n";
    tokio::time::timeout(Duration::from_secs(2), stream.write_all(req))
        .await
        .ok()?
        .ok()?;
    let mut buf = [0u8; 1024];
    let n = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buf))
        .await
        .ok()?
        .ok()?;
    let resp = String::from_utf8_lossy(&buf[..n]);
    for line in resp.lines() {
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case("date")
        {
            return parse_http_date_rfc2822(v.trim());
        }
    }
    None
}

pub(crate) fn repair_busybox_ip_symlink_in(
    symlink_path: &Path,
    real_bin: &Path,
) -> anyhow::Result<()> {
    anyhow::ensure!(
        real_bin.is_file(),
        "Целевой бинарник {} не найден",
        real_bin.display()
    );
    #[cfg(unix)]
    {
        let tmp = symlink_path.with_extension("tachyon-tmp");
        let _ = std::fs::remove_file(&tmp);
        std::os::unix::fs::symlink(real_bin, &tmp)?;
        if let Err(e) = std::fs::rename(&tmp, symlink_path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.into());
        }
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = symlink_path;
        Ok(())
    }
}

pub(crate) fn cleanup_tmpfs_dir_in(dir: &Path) -> u64 {
    let mut freed = 0u64;
    let Ok(rd) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut blackboxes: Vec<(std::time::SystemTime, PathBuf, u64)> = Vec::new();
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".log.prev")
            || name.ends_with(".tmp")
            || name.starts_with("warp-probe-")
            || name.starts_with("fuzzer-tmp-")
        {
            let sz = meta.len();
            if std::fs::remove_file(&path).is_ok() {
                freed = freed.saturating_add(sz);
            }
        } else if name.starts_with("blackbox-") && name.ends_with(".json") {
            let mtime = meta.modified().unwrap_or(std::time::UNIX_EPOCH);
            blackboxes.push((mtime, path, meta.len()));
        }
    }
    if blackboxes.len() > 2 {
        blackboxes.sort_by_key(|(mt, _, _)| *mt);
        let remove_count = blackboxes.len() - 2;
        for (_, path, sz) in blackboxes.into_iter().take(remove_count) {
            if std::fs::remove_file(&path).is_ok() {
                freed = freed.saturating_add(sz);
            }
        }
    }
    freed
}

pub(crate) fn select_non_colliding_fakeip_cidr_with(
    current: &str,
    collides: impl Fn(&str) -> bool,
) -> Option<&'static str> {
    const CANDIDATES: &[&str] = &[
        "198.18.0.0/15",
        "198.19.0.0/16",
        "198.18.64.0/18",
        "240.0.0.0/16",
    ];
    CANDIDATES
        .iter()
        .copied()
        .find(|c| *c != current.trim() && !collides(c))
}

pub(super) fn clamp_hysteria_json_str(raw: &mut String, cap_mbps: u64) -> usize {
    let mut changed = 0usize;
    if let Ok(mut v) = serde_json::from_str::<Value>(raw.trim())
        && let Some(obj) = v.as_object_mut()
    {
        let proto = obj
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        if proto.contains("hysteria") {
            let mut touched = false;
            if json_u64_flexible(obj.get("up_mbps")).is_some_and(|n| n > 1000) {
                obj.insert("up_mbps".to_string(), json!(cap_mbps));
                changed += 1;
                touched = true;
            }
            if json_u64_flexible(obj.get("down_mbps")).is_some_and(|n| n > 1000) {
                obj.insert("down_mbps".to_string(), json!(cap_mbps));
                changed += 1;
                touched = true;
            }
            if touched && let Ok(s) = serde_json::to_string(&v) {
                *raw = s;
            }
        }
    }
    changed
}

pub(crate) fn clamp_hysteria2_brutal_in_store(store: &mut RouterStoreData, cap_mbps: u64) -> usize {
    let mut changed = 0usize;
    #[cfg(feature = "server-inbounds")]
    for srv in &mut store.servers {
        if srv.hysteria2_up_mbps > 1000 {
            srv.hysteria2_up_mbps = cap_mbps;
            changed += 1;
        }
        if srv.hysteria2_down_mbps > 1000 {
            srv.hysteria2_down_mbps = cap_mbps;
            changed += 1;
        }
    }
    for src in &mut store.outbound_sources {
        for raw in &mut src.outbound_jsons {
            changed += clamp_hysteria_json_str(raw, cap_mbps);
        }
    }
    changed
}

pub(super) fn normalize_masque_json_str(raw: &mut String) -> usize {
    let mut changed = 0usize;
    if let Ok(mut v) = serde_json::from_str::<Value>(raw.trim())
        && let Some(obj) = v.as_object_mut()
    {
        let proto = obj
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        if proto == "masque"
            && let Some(mtu) = json_u64_flexible(obj.get("mtu"))
        {
            if mtu > 1420 {
                obj.insert("mtu".to_string(), json!(1360));
                changed += 1;
            } else if mtu > 0 && mtu < 1200 {
                obj.insert("mtu".to_string(), json!(1280));
                changed += 1;
            }
            if changed > 0
                && let Ok(s) = serde_json::to_string(&v)
            {
                *raw = s;
            }
        }
    }
    changed
}

pub(crate) fn normalize_masque_mtu_in_store(store: &mut RouterStoreData) -> usize {
    let mut changed = 0usize;
    for src in &mut store.outbound_sources {
        if src.source_type.eq_ignore_ascii_case("masque") {
            if src.masque_mtu > 1420 {
                src.masque_mtu = 1360;
                changed += 1;
            } else if src.masque_mtu > 0 && src.masque_mtu < 1200 {
                src.masque_mtu = 1280;
                changed += 1;
            }
        }
        for raw in &mut src.outbound_jsons {
            changed += normalize_masque_json_str(raw);
        }
        for raw in &mut src.masque_configs {
            changed += normalize_masque_json_str(raw);
        }
    }
    changed
}

pub(crate) fn relax_quic_urltest_in_store(
    store: &mut RouterStoreData,
    target_id: Option<&str>,
) -> usize {
    let mut changed = 0usize;
    for bal in &mut store.balancers {
        if let Some(tid) = target_id
            && bal.id != tid
            && bal.name != tid
        {
            continue;
        }
        let mut modified = false;
        if bal.check_interval > 0 && bal.check_interval < 60 {
            bal.check_interval = 60;
            modified = true;
        }
        if parse_probe_interval_secs(&bal.urltest_active_check_interval).is_some_and(|s| s < 60) {
            bal.urltest_active_check_interval = "60s".to_string();
            modified = true;
        }
        if bal.tolerance < 150 {
            bal.tolerance = 150;
            modified = true;
        }
        if modified {
            changed += 1;
        }
    }
    changed
}

pub(crate) fn reorder_shadowed_sections_in_store(store: &mut RouterStoreData) -> usize {
    let mut first_catchall: Option<usize> = None;
    for (idx, sec) in store.sections.iter().enumerate() {
        if sec.enabled && sec.match_all {
            first_catchall = Some(idx);
            break;
        }
    }
    let Some(ca_idx) = first_catchall else {
        return 0;
    };
    let mut to_move = Vec::new();
    for (idx, sec) in store.sections.iter().enumerate().skip(ca_idx + 1) {
        if sec.enabled
            && !sec.match_all
            && !sec.ignore_order_conflicts
            && !matches!(
                sec.action.trim().to_ascii_lowercase().as_str(),
                "dns" | "hosts"
            )
        {
            to_move.push(idx);
        }
    }
    if to_move.is_empty() {
        return 0;
    }
    let moved_count = to_move.len();
    let mut moved_sections = Vec::with_capacity(moved_count);
    for &idx in to_move.iter().rev() {
        moved_sections.push(store.sections.remove(idx));
    }
    moved_sections.reverse();
    for (offset, sec) in moved_sections.into_iter().enumerate() {
        store.sections.insert(ca_idx + offset, sec);
    }
    moved_count
}

pub(super) fn spawn_detached_daemon_restart(init_script: &Path) -> anyhow::Result<()> {
    #[cfg(unix)]
    {
        let script = format!(
            "sleep 1; '{}' restart >/dev/null 2>&1",
            init_script.display()
        );
        std::process::Command::new("/bin/sh")
            .args(["-c", &script])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let _ = init_script;
        Ok(())
    }
}

#[inline(never)]
pub(super) fn core_health_ok_boxed<'a>(
    core: &'a Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + 'a>> {
    Box::pin(async move { core.get_core_health().await.is_ok() })
}

#[inline(never)]
pub(super) fn qf_part_prefix_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    fix_id: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<anyhow::Result<String>>> + Send + 'a>>
{
    Box::pin(qf_part_prefix(state, core, fix_id))
}

#[inline(never)]
pub(super) fn qf_part_core_dns_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    fix_id: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<String>> + Send + 'a>> {
    Box::pin(qf_part_core_dns(state, core, fix_id))
}

#[inline(never)]
pub(super) fn qf_part_runtime_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    fix_id: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<String>> + Send + 'a>> {
    Box::pin(qf_part_runtime(state, core, fix_id))
}

#[inline(never)]
pub(super) fn qf_part_tuning_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    fix_id: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<String>> + Send + 'a>> {
    Box::pin(qf_part_tuning(state, core, fix_id))
}

pub(super) async fn apply_quick_fix_single(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    fix_id: &str,
) -> anyhow::Result<String> {
    if let Some(res) = qf_part_prefix_boxed(state, core, fix_id).await {
        return res;
    }
    match fix_id {
        "restart_core"
        | "start_core"
        | "start_tachyon_core"
        | "hot_reload_core"
        | "doctor_fix"
        | "heal_network_stack"
        | "rebuild_rules"
        | "reset_firewall"
        | "reconcile_nftables"
        | "reconcile_firewall"
        | "fix_bootstrap_dns"
        | "switch_to_doh"
        | "clear_dns_cache"
        | "restart_core_dns"
        | "restart_tachyon_core_dns"
        | "flush_core_dns"
        | "fix_dnsmasq"
        | "fix_odhcpd_ipv6_dns"
        | "fix_resolv_symlink"
        | "start_watchdog"
        | "optimize_memory"
        | "trim_core_memory"
        | "optimize_mtu"
        | "flush_conntrack" => qf_part_core_dns_boxed(state, core, fix_id).await,
        "fix_system_time"
        | "update_subscriptions"
        | "restart_providers"
        | "fix_wan_interface"
        | "fix_gateway"
        | "restart_network"
        | "reset_outbound_pool"
        | "restore_primary_failover"
        | "rollback_core_binary"
        | "capture_blackbox"
        | "restore_native_internet"
        | "enable_safe_bypass"
        | "flush_nftables"
        | "enable_autostart"
        | "enable_default_desync"
        | "rollback_known_good"
        | "restore_lkg"
        | "reset_desync_cache"
        | "switch_core_full"
        | "fix_fakeip_cidr"
        | "fix_ip_symlink"
        | "restart_tachyon_daemon"
        | "repair_warp_auto" => qf_part_runtime_boxed(state, core, fix_id).await,
        "fix_quic_brutal_rate"
        | "fix_masque_mtu"
        | "fix_quic_urltest"
        | "enable_fakeip_for_domain_sections"
        | "repair_tun_or_switch_tproxy"
        | "install_entware_netfilter_pkgs"
        | "cleanup_tmpfs_artifacts"
        | "update_rulesets"
        | "restart_stream_service"
        | "fix_route_guard_order"
        | "ack_store_recovery"
        | "upgrade_core"
        | "sync_flow_offload_guard"
        | "disable_flow_offloading" => qf_part_tuning_boxed(state, core, fix_id).await,
        _ => anyhow::bail!("Неизвестный код быстрого исправления: {fix_id}"),
    }
}

pub(super) async fn qf_part_prefix(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    fix_id: &str,
) -> Option<anyhow::Result<String>> {
    if let Some(src_id) = fix_id.strip_prefix("repair_warp_auto:") {
        let src_id = src_id.trim();
        if src_id.is_empty() {
            return Some(Err(anyhow::anyhow!(
                "Пустой source_id для repair_warp_auto"
            )));
        }
        #[cfg(feature = "warp-auto")]
        {
            let _ = crate::warp_auto::clear_source_backoff(state, src_id);
            let res = Box::pin(crate::warp_auto::start_warp_auto_scan_async(
                core, src_id, true,
            ))
            .await;
            let ok = res.get("success").and_then(Value::as_bool).unwrap_or(false)
                || res.get("ok").and_then(Value::as_bool).unwrap_or(false);
            if !ok {
                return Some(Err(anyhow::anyhow!(
                    "{}",
                    res.get("error")
                        .and_then(Value::as_str)
                        .unwrap_or("не удалось запустить WARP Auto скан")
                )));
            }
            return Some(Ok(format!(
                "Пауза ошибок сброшена и запущено сканирование WARP Auto '{src_id}'"
            )));
        }
        #[cfg(not(feature = "warp-auto"))]
        {
            let _ = (state, core);
            return Some(Err(anyhow::anyhow!(
                "Модуль WARP Auto недоступен в сборке Light"
            )));
        }
    }

    if let Some(bal_id) = fix_id.strip_prefix("fix_quic_urltest:") {
        let bal_id = bal_id.trim();
        if bal_id.is_empty() {
            return Some(Err(anyhow::anyhow!(
                "Пустой balancer_id для fix_quic_urltest"
            )));
        }
        let mut changed = 0usize;
        let mut candidate = Box::new(state.data.read().await.clone());
        changed += relax_quic_urltest_in_store(&mut candidate, Some(bal_id));
        if changed > 0 {
            if let Err(e) = Box::pin(transaction::commit_transaction(state, *candidate)).await {
                return Some(Err(e));
            }
            if let Err(e) = Box::pin(core.apply_or_reload()).await {
                return Some(Err(e));
            }
        }
        return Some(Ok(format!(
            "Параметры urltest для балансировщика '{bal_id}' смягчены (>= 60 с, tolerance >= 150 мс; изменений: {changed})"
        )));
    }

    if fix_id == "stabilize_flapping_group" {
        return Some(Box::pin(stabilize_flapping_group_exec(state, core, None)).await);
    }

    if let Some(group) = fix_id.strip_prefix("stabilize_flapping_group:") {
        let group = group.trim();
        if group.is_empty() {
            return Some(Err(anyhow::anyhow!(
                "Пустая группа для stabilize_flapping_group"
            )));
        }
        return Some(Box::pin(stabilize_flapping_group_exec(state, core, Some(group))).await);
    }

    if let Some(group) = fix_id.strip_prefix("reselect_outbound_group:") {
        let group = group.trim();
        if group.is_empty() {
            return Some(Err(anyhow::anyhow!(
                "Пустая группа для reselect_outbound_group"
            )));
        }
        return Some(Box::pin(reselect_outbound_group_exec(core, group)).await);
    }

    if let Some(host) = fix_id.strip_prefix("reset_desync_host:") {
        let host = host.trim();
        if host.is_empty() {
            return Some(Err(anyhow::anyhow!("Пустой хост для reset_desync_host")));
        }
        return Some(Box::pin(reset_desync_host_exec(core, host)).await);
    }

    if let Some(tag) = fix_id.strip_prefix("reset_outbound_pool:") {
        let tag = tag.trim();
        if tag.is_empty() {
            return Some(Err(anyhow::anyhow!(
                "Пустой тег outbound для reset_outbound_pool"
            )));
        }
        let res = match core.reset_core_outbound(tag, true, None).await {
            Ok(v) => v,
            Err(e) => return Some(Err(e)),
        };
        let kicked = core
            .kick_core_filtered(None, None, Some(tag), Some(30_000))
            .await
            .ok()
            .and_then(|v| v.get("closed").and_then(Value::as_u64))
            .unwrap_or(0);
        let closed = res
            .get("closed_sessions")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        return Some(Ok(format!(
            "Пул узла '{tag}' сброшен (rebind/probe, закрыто сессий: {}, зависших: {kicked})",
            closed
        )));
    }

    None
}

pub(super) async fn qf_part_core_dns(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    fix_id: &str,
) -> anyhow::Result<String> {
    match fix_id {
        "restart_core" | "start_core" | "start_tachyon_core" => {
            qf_core_start(core).await?;
            Ok("Ядро tachyon-core перезапущено и синхронизировано".to_string())
        }
        "hot_reload_core" => {
            qf_core_reload(core).await?;
            Ok("Конфигурация ядра обновлена через Hot-Reload".to_string())
        }
        "doctor_fix" => {
            if qf_core_reload(core).await.is_err() {
                let _ = qf_component_action(core, "lists", "update").await;
                qf_core_reload(core).await?;
            }
            Ok("Выполнено автовосстановление конфигурации, правил IPv6 и списков".to_string())
        }
        "heal_network_stack" | "rebuild_rules" | "reset_firewall" | "reconcile_nftables"
        | "reconcile_firewall" => {
            let snap = Box::new(state.data.read().await.clone());
            qf_apply_net_stack(&snap).await?;
            state.live.write().await.nft_table_active = net_stack::check_nft_table_active().await;
            if crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables {
                Ok("Сетевой стек (цепочки iptables/ipset и ip rule) перестроен".to_string())
            } else {
                Ok("Сетевой стек (inet TachyonTable и ip rule) перестроен".to_string())
            }
        }
        "fix_bootstrap_dns" => {
            let candidates = [
                "77.88.8.8",
                "1.1.1.1",
                "9.9.9.9",
                "8.8.8.8",
                "77.88.8.1",
                "223.5.5.5",
            ];
            let mut healthy_servers: Vec<String> = Vec::new();
            #[cfg(feature = "monitoring-full")]
            for ip in candidates {
                let target = format!("{ip}:53").parse();
                if let Ok(addr) = target
                    && let Ok(obs) = tokio::time::timeout(
                        Duration::from_millis(1200),
                        crate::dns_doctor::probe_dns_udp_classified(addr, "ya.ru", ""),
                    )
                    .await
                    && obs.classification == "ok"
                {
                    healthy_servers.push(ip.to_string());
                    if healthy_servers.len() >= 2 {
                        break;
                    }
                }
            }
            #[cfg(not(feature = "monitoring-full"))]
            for ip in candidates {
                if let Ok(addr) = format!("{ip}:53").parse() {
                    let (ok, _) = watchdog::probe_local_dns_health(addr, "ya.ru").await;
                    if ok {
                        healthy_servers.push(ip.to_string());
                        if healthy_servers.len() >= 2 {
                            break;
                        }
                    }
                }
            }
            let selected = finalize_bootstrap_dns_selection(healthy_servers)?;
            let selected_disp = selected.join(" / ");
            let mut candidate = Box::new(state.data.read().await.clone());
            candidate.settings.bootstrap_dns_servers = selected;
            Box::pin(transaction::commit_transaction(state, *candidate)).await?;
            Box::pin(core.apply_or_reload()).await?;
            Ok(format!(
                "Bootstrap DNS обновлён на проверенные серверы: {selected_disp}"
            ))
        }
        "switch_to_doh" => {
            qf_commit_and_reload(state, core, true, mutate_switch_to_doh).await?;
            Ok("DNS переключён на защищённый DoH (Cloudflare + Google)".to_string())
        }
        "clear_dns_cache" | "restart_core_dns" | "restart_tachyon_core_dns" | "flush_core_dns" => {
            let mut msg_parts = Vec::new();
            match core.flush_core_dns("all").await {
                Ok(v) => {
                    let evicted = v.get("evicted_cache").and_then(Value::as_u64).unwrap_or(0);
                    msg_parts.push(format!(
                        "DNS-кэш и апстримы ядра очищены (записей: {evicted})"
                    ));
                }
                Err(e) => msg_parts.push(format!("Сброс DNS ядра не выполнен: {e}")),
            }
            if fix_id != "flush_core_dns" && !cfg!(windows) && !crate::platform::is_entware() {
                let _ = Command::new("/etc/init.d/dnsmasq")
                    .arg("restart")
                    .status()
                    .await;
                msg_parts.push("dnsmasq перезапущен".to_string());
            }
            Ok(msg_parts.join("; "))
        }
        "fix_dnsmasq" => {
            if crate::platform::is_entware() {
                let _ = core.flush_core_dns("all").await;
                return Ok(
                    "Среда Entware: DNS-кэш ядра очищен (OpenWrt dnsmasq не используется)"
                        .to_string(),
                );
            }
            let snap = Box::new(state.data.read().await.clone());
            if !cfg!(windows) {
                if !snap.settings.dont_touch_dhcp {
                    let (_, adguard_mode) =
                        crate::net_stack::sync_dnsmasq_uci_for_settings(&snap.settings)
                            .await
                            .unwrap_or((false, false));
                    let dirs = crate::net_stack::collect_dnsmasq_conf_dirs_in(
                        std::path::Path::new("/tmp"),
                    );
                    apply_fix_dnsmasq_dropins(&snap, &dirs, adguard_mode);
                    if !adguard_mode {
                        let _ = crate::net_stack::wait_local_dns_ready(
                            &snap,
                            Duration::from_millis(1200),
                        )
                        .await;
                    }
                }
                crate::net_stack::run_dnsmasq_init("restart").await;
                let (cascade_ok, reason) = Box::pin(crate::net_stack::check_dnsmasq_cascade_live())
                    .await
                    .evaluate();
                anyhow::ensure!(
                    cascade_ok,
                    "После перезапуска dnsmasq каскад всё ещё неисправен ({})",
                    reason.unwrap_or("unknown")
                );
            }
            Ok("Конфигурация dnsmasq (tachyon.conf) проверена и служба перезапущена".to_string())
        }
        "fix_odhcpd_ipv6_dns" => {
            if crate::platform::is_entware() {
                return Ok("Среда Entware: OpenWrt odhcpd не используется".to_string());
            }
            let snap = Box::new(state.data.read().await.clone());
            let wan6 = crate::store::probe_wan6_runtime_state();
            let ipv6_state =
                crate::store::resolve_effective_ipv6_state(&snap.settings, wan6.wan6_available);
            if !cfg!(windows) {
                Box::pin(crate::net_stack::sync_odhcpd_lan_ipv6(&snap, ipv6_state)).await;
                let dhcp_raw = std::fs::read_to_string("/etc/config/dhcp").unwrap_or_default();
                let (ok, detail) = evaluate_odhcpd_ipv6_dns(&dhcp_raw, true);
                anyhow::ensure!(ok, "Настройка IPv6 DNS в odhcpd не подтверждена: {detail}");
            }
            Ok("IPv6 DNS в odhcpd (ra_dns / list dns) синхронизирован".to_string())
        }
        "fix_resolv_symlink" => {
            if !cfg!(windows) {
                let dont_touch = state.data.read().await.settings.dont_touch_dhcp;
                let target = if dont_touch
                    && std::path::Path::new("/tmp/resolv.conf.d/resolv.conf.auto").exists()
                {
                    "/tmp/resolv.conf.d/resolv.conf.auto"
                } else {
                    let local_resolv = std::path::Path::new("/tmp/resolv.conf");
                    let cur = std::fs::read_to_string(local_resolv).unwrap_or_default();
                    let needs_local =
                        cur.trim().is_empty() || (!dont_touch && !cur.contains("127.0.0.1"));
                    if needs_local {
                        crypto_gen::write_file_with_mode_if_changed(
                            local_resolv,
                            "search lan\nnameserver 127.0.0.1\nnameserver ::1\n",
                            0o644,
                        )?;
                    }
                    "/tmp/resolv.conf"
                };
                if std::path::Path::new(target).exists() {
                    let _ = std::fs::remove_file("/etc/resolv.conf");
                    #[cfg(unix)]
                    std::os::unix::fs::symlink(target, "/etc/resolv.conf")?;
                }
                let content = std::fs::read_to_string("/etc/resolv.conf")
                    .map_err(|e| anyhow::anyhow!("Не удалось прочитать /etc/resolv.conf: {e}"))?;
                anyhow::ensure!(
                    content.lines().any(|l| l.trim().starts_with("nameserver")),
                    "/etc/resolv.conf пуст или не содержит nameserver"
                );
            }
            Ok("Симлинк /etc/resolv.conf проверен и восстановлен".to_string())
        }
        "start_watchdog" => {
            qf_commit_and_reload(state, core, false, mutate_start_watchdog).await?;
            core.set_manual_stop(false);
            Ok("Автономный Watchdog включён".to_string())
        }
        "optimize_memory" | "trim_core_memory" => {
            let res = core
                .clash_request("POST", "/tachyon/memory/trim", Some("{}"))
                .await
                .map_err(|e| anyhow::anyhow!("Не удалось сжать память tachyon-core: {e}"))?;
            if let Some(false) = res.get("ok").and_then(Value::as_bool) {
                let err = res
                    .get("error")
                    .and_then(Value::as_str)
                    .unwrap_or("ядро отклонило запрос trim");
                anyhow::bail!("Не удалось сжать память tachyon-core: {err}");
            }
            if fix_id == "optimize_memory" && !cfg!(windows) {
                let _ = std::fs::write("/proc/sys/vm/drop_caches", "1\n");
            }
            Ok("Буферы памяти и кэши tachyon-core сжаты".to_string())
        }
        "optimize_mtu" => {
            qf_commit_and_reload(state, core, true, mutate_optimize_mtu).await?;
            Ok("MTU интерфейса установлен на 1400 байт".to_string())
        }
        "flush_conntrack" => {
            let mut conntrack_flushed = false;
            let mut conntrack_missing = false;
            if !cfg!(windows) {
                match Command::new("conntrack").arg("-F").status().await {
                    Ok(st) if st.success() => conntrack_flushed = true,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => conntrack_missing = true,
                    _ => {}
                }
            }
            let core_res = core.clash_request("DELETE", "/connections", None).await;
            let core_ok = core_res.is_ok();
            anyhow::ensure!(
                core_ok || conntrack_flushed || cfg!(windows),
                "Не удалось сбросить сессии ядра и conntrack"
            );
            if conntrack_missing {
                Ok("Активные сессии ядра закрыты (утилита conntrack не установлена)".to_string())
            } else {
                Ok("Таблица активных сессий ядра и conntrack очищена".to_string())
            }
        }
        _ => anyhow::bail!("Неизвестный код быстрого исправления: {fix_id}"),
    }
}

pub(super) async fn qf_part_runtime(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    fix_id: &str,
) -> anyhow::Result<String> {
    match fix_id {
        "fix_system_time" => {
            if !cfg!(windows) {
                let ntp_servers = ["216.239.35.0", "162.159.200.1", "pool.ntp.org"];
                for srv in ntp_servers {
                    let _ = Command::new("ntpd")
                        .args(["-q", "-n", "-p", srv])
                        .status()
                        .await;
                    if unix_now_secs() >= 1_700_000_000 {
                        return Ok(format!("Системное время синхронизировано по NTP ({srv})"));
                    }
                }
                let _ = Command::new("chronyc").arg("makestep").status().await;
                if unix_now_secs() >= 1_700_000_000 {
                    return Ok("Системное время синхронизировано через chronyc".to_string());
                }
                for addr in ["216.239.35.0:80", "1.1.1.1:80"] {
                    if let Some(ts) = fetch_http_date_unix(addr).await
                        && ts >= 1_700_000_000
                    {
                        let _ = Command::new("date")
                            .args(["-u", "-s", &format!("@{ts}")])
                            .status()
                            .await;
                        if unix_now_secs() >= 1_700_000_000 {
                            return Ok(format!(
                                "Системное время восстановлено по HTTP Date ({addr})"
                            ));
                        }
                    }
                }
                anyhow::ensure!(
                    unix_now_secs() >= 1_700_000_000,
                    "Не удалось синхронизировать системное время (NTP и HTTP Date недоступны)"
                );
            }
            Ok("Системное время проверено и синхронизировано".to_string())
        }
        "update_subscriptions" | "restart_providers" => {
            let updated = qf_refresh_subs(core).await?;
            Ok(format!("Обновлено подписок: {updated}"))
        }
        "fix_wan_interface" | "fix_gateway" | "restart_network" => {
            if !cfg!(windows) && !crate::platform::is_entware() {
                if fix_id == "restart_network" {
                    let _ = Command::new("/etc/init.d/network")
                        .arg("reload")
                        .status()
                        .await;
                } else {
                    let _ = Command::new("ifup").arg("wan").status().await;
                }
            }
            let (wan_ok, rtt_ms) =
                watchdog::probe_wan_health(&watchdog::default_wan_targets()).await;
            let snap = Box::new(state.data.read().await.clone());
            if matches!(snap.settings.proxy_mode.as_str(), "tproxy" | "ebpf") {
                let _ = qf_apply_net_stack(&snap).await;
            }
            let nft_ok =
                net_stack::check_nft_table_active_for_mode(&snap.settings.proxy_mode).await;
            {
                let mut live = state.live.write().await;
                live.wan_healthy = wan_ok;
                live.wan_probe_ms = rtt_ms;
                live.nft_table_active = nft_ok;
            }
            anyhow::ensure!(
                wan_ok,
                "После проверки WAN внешний канал остаётся недоступным (RTT {rtt_ms} мс)"
            );
            Ok(format!(
                "Проверка WAN и маршрутизации завершена: канал доступен, RTT {rtt_ms} мс"
            ))
        }
        "reset_outbound_pool" => {
            let candidate_tag = {
                let d = state.data.read().await;
                let live = state.live.read().await;
                let active_tags =
                    super::collect_live_selected_proxy_tags(&live.outbound_health, &d);
                select_reset_outbound_candidate(&live.outbound_health, &active_tags)
            };
            let Some(tag) = candidate_tag else {
                anyhow::bail!("Нет активных выбранных proxy-узлов для сброса");
            };
            let _ = core.reset_core_outbound(&tag, true, None).await?;
            let _ = core
                .kick_core_filtered(None, None, Some(&tag), Some(30_000))
                .await;
            Ok(format!("Пул соединений узла '{tag}' сброшен"))
        }
        "restore_primary_failover" => {
            let res = core.restore_core_failover("").await;
            let ok = res.get("ok").and_then(Value::as_bool).unwrap_or(false);
            let err_msg = res
                .get("error")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            anyhow::ensure!(
                ok && err_msg.is_none(),
                "Не удалось вернуть основной узел: {}",
                err_msg.unwrap_or("ошибка запроса failover")
            );
            Ok(format!(
                "Выполнена проверка и возврат основного узла: {}",
                res.get("any_on_backup")
                    .and_then(Value::as_bool)
                    .map(|b| if b {
                        "резерв ещё активен"
                    } else {
                        "основной активен"
                    })
                    .unwrap_or("завершено")
            ))
        }
        "rollback_core_binary" => {
            let data_dir = state
                .path
                .parent()
                .unwrap_or_else(|| Path::new("data"))
                .to_path_buf();
            let target_bin = PathBuf::from(core.resolve_bin_path().await);
            let meta = tokio::task::spawn_blocking(move || {
                snapshots::rollback_binary(&data_dir, "tachyon-core", &target_bin)
            })
            .await??;
            let _ = qf_core_stop(core).await;
            let _ = qf_core_start(core).await;
            Ok(format!(
                "Выполнен откат бинарника tachyon-core к версии {} и перезапуск",
                meta.version
            ))
        }
        "capture_blackbox" => {
            let summary = qf_capture_blackbox(state, core, "manual").await?;
            Ok(format!("Дамп состояния сохранён в tmpfs: {}", summary.id))
        }
        "restore_native_internet" | "enable_safe_bypass" | "flush_nftables" => {
            core.set_manual_stop(true);
            let _ = qf_core_stop(core).await;
            if !cfg!(windows) {
                Box::pin(net_stack::restore_native_network_stack()).await?;
            }
            state.live.write().await.nft_table_active = false;
            Ok(
                "Перехват трафика отключён, штатный стек и прямой интернет восстановлены"
                    .to_string(),
            )
        }
        "enable_autostart" => {
            if !cfg!(windows) {
                let init_script = &crate::platform::paths().init_script;
                anyhow::ensure!(
                    init_script.exists(),
                    "Скрипт запуска {} не найден",
                    init_script.display()
                );
                if crate::platform::is_entware() {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        std::fs::set_permissions(
                            init_script,
                            std::fs::Permissions::from_mode(0o755),
                        )?;
                    }
                } else {
                    let st = Command::new(init_script).arg("enable").status().await?;
                    anyhow::ensure!(
                        st.success(),
                        "Команда {} enable завершилась с ошибкой ({st})",
                        init_script.display()
                    );
                }
            }
            Ok("Автозапуск службы Tachyon при загрузке роутера проверен и включён".to_string())
        }
        "enable_default_desync" => {
            let mut candidate = Box::new(state.data.read().await.clone());
            let enabled_count = mutate_enable_default_desync(&mut candidate)?;
            Box::pin(transaction::commit_transaction(state, *candidate)).await?;
            Box::pin(core.apply_or_reload()).await?;
            Ok(format!("Включены секции маршрутизации ({enabled_count})"))
        }
        "rollback_known_good" | "restore_lkg" => {
            let lkg = Box::new(transaction::load_known_good(&state.lkg_path)?);
            qf_commit_tx(state, lkg).await?;
            let _ = qf_core_reload(core).await;
            Ok("Выполнен откат к снимку Last Known Good".to_string())
        }
        "reset_desync_cache" => {
            let res = core
                .clash_request("DELETE", "/tachyon/desync/domains", None)
                .await
                .map_err(|e| anyhow::anyhow!("Не удалось сбросить кэш desync: {e}"))?;
            let ok = res.get("ok").and_then(Value::as_bool).unwrap_or(false);
            anyhow::ensure!(
                ok,
                "Ядро отклонило сброс кэша desync: {}",
                res.get("message")
                    .or_else(|| res.get("error"))
                    .and_then(Value::as_str)
                    .unwrap_or("ответ без ok=true")
            );
            Ok("Кэш адаптивных стратегий desync очищен".to_string())
        }
        "switch_core_full" => {
            let msg = Box::pin(crate::updater::switch_core_edition_to_full(core))
                .await
                .map_err(|e| anyhow::anyhow!("{e}"))?;
            Ok(msg)
        }
        "fix_fakeip_cidr" => {
            let mut candidate = Box::new(state.data.read().await.clone());
            let chosen_s = mutate_fix_fakeip_cidr(&mut candidate)?;
            Box::pin(transaction::commit_transaction(state, *candidate)).await?;
            Box::pin(core.apply_or_reload()).await?;
            Ok(format!(
                "Диапазон FakeIP изменён на неконфликтный {chosen_s}"
            ))
        }
        "fix_ip_symlink" => {
            if let Some((sym, real)) = crate::net_stack::detect_busybox_clobbered_ip_symlink() {
                repair_busybox_ip_symlink_in(Path::new(sym), Path::new(real))?;
                return Ok(format!("Ссылка {sym} восстановлена на {real}"));
            }
            Ok("Ссылка /sbin/ip уже указывает на корректный бинарник".to_string())
        }
        "restart_tachyon_daemon" => {
            let init_script = crate::platform::paths().init_script.clone();
            spawn_detached_daemon_restart(&init_script)?;
            Ok("Запланирован перезапуск службы Tachyon через 1 с".to_string())
        }
        "repair_warp_auto" => {
            #[cfg(feature = "warp-auto")]
            {
                let ids: Vec<String> = {
                    let d = state.data.read().await;
                    d.outbound_sources
                        .iter()
                        .filter(|s| s.enabled && s.source_type == "warp_auto")
                        .map(|s| s.id.clone())
                        .collect()
                };
                anyhow::ensure!(!ids.is_empty(), "Нет активных источников WARP Auto");
                for id in &ids {
                    let _ = crate::warp_auto::clear_source_backoff(state, id);
                    let _ = Box::pin(crate::warp_auto::start_warp_auto_scan_async(core, id, true))
                        .await;
                }
                Ok(format!(
                    "Запущено восстановление WARP Auto источников: {}",
                    ids.len()
                ))
            }
            #[cfg(not(feature = "warp-auto"))]
            {
                anyhow::bail!("Модуль WARP Auto недоступен в сборке Light");
            }
        }
        _ => anyhow::bail!("Неизвестный код быстрого исправления: {fix_id}"),
    }
}

pub(super) async fn qf_part_tuning(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    fix_id: &str,
) -> anyhow::Result<String> {
    match fix_id {
        "fix_quic_brutal_rate" => {
            let cap_mbps = hysteria_brutal_cap_mbps();
            let mut candidate = Box::new(state.data.read().await.clone());
            let changed = clamp_hysteria2_brutal_in_store(&mut candidate, cap_mbps);
            if changed > 0 {
                Box::pin(transaction::commit_transaction(state, *candidate)).await?;
                Box::pin(core.apply_or_reload()).await?;
            }
            Ok(format!(
                "Лимиты Hysteria2 Brutal ограничены до {cap_mbps} Мбит/с (обновлено полей: {changed})"
            ))
        }
        "fix_masque_mtu" => {
            let mut candidate = Box::new(state.data.read().await.clone());
            let changed = normalize_masque_mtu_in_store(&mut candidate);
            if changed > 0 {
                Box::pin(transaction::commit_transaction(state, *candidate)).await?;
                Box::pin(core.apply_or_reload()).await?;
            }
            Ok(format!(
                "MTU узлов MASQUE выровнен в диапазон 1280..1360 (обновлено: {changed})"
            ))
        }
        "fix_quic_urltest" => {
            let mut candidate = Box::new(state.data.read().await.clone());
            let changed = relax_quic_urltest_in_store(&mut candidate, None);
            if changed > 0 {
                Box::pin(transaction::commit_transaction(state, *candidate)).await?;
                Box::pin(core.apply_or_reload()).await?;
            }
            Ok(format!(
                "Параметры QUIC urltest смягчены (>= 60 с, tolerance >= 150 мс; балансировщиков: {changed})"
            ))
        }
        "enable_fakeip_for_domain_sections" => {
            let mut candidate = Box::new(state.data.read().await.clone());
            let changed = mutate_enable_fakeip_for_domain_sections(&mut candidate);
            if changed > 0 {
                Box::pin(transaction::commit_transaction(state, *candidate)).await?;
                Box::pin(core.apply_or_reload()).await?;
            }
            Ok(format!(
                "FakeIP включён для доменных секций (обновлено: {changed})"
            ))
        }
        "repair_tun_or_switch_tproxy" => {
            if !cfg!(windows) {
                let _ = Command::new("modprobe").arg("tun").status().await;
                if !Path::new("/dev/net/tun").exists() {
                    let _ = std::fs::create_dir_all("/dev/net");
                    let _ = Command::new("mknod")
                        .args(["-m", "666", "/dev/net/tun", "c", "10", "200"])
                        .status()
                        .await;
                }
                if Path::new("/dev/net/tun").exists() {
                    let snap = Box::new(state.data.read().await.clone());
                    let _ = qf_apply_net_stack(&snap).await;
                    return Ok(
                        "Устройство /dev/net/tun восстановлено и стек пересобран".to_string()
                    );
                }
            }
            let mut candidate = Box::new(state.data.read().await.clone());
            candidate.settings.proxy_mode = "tproxy".to_string();
            Box::pin(transaction::commit_transaction(state, *candidate)).await?;
            Box::pin(core.apply_or_reload()).await?;
            Ok("Модуль TUN недоступен; режим прокси переключён на TProxy".to_string())
        }
        "install_entware_netfilter_pkgs" => {
            anyhow::ensure!(
                crate::platform::is_entware(),
                "Действие opkg применимо только на платформе Entware"
            );
            if !cfg!(windows) {
                let _ = Command::new("/opt/bin/opkg").arg("update").status().await;
                let mut pkgs = Vec::new();
                if !bin_available_in_system("iptables") {
                    pkgs.push("iptables");
                }
                if !bin_available_in_system("ipset") {
                    pkgs.push("ipset");
                }
                if !pkgs.is_empty() {
                    let st = Command::new("/opt/bin/opkg")
                        .arg("install")
                        .args(&pkgs)
                        .status()
                        .await?;
                    anyhow::ensure!(
                        st.success(),
                        "opkg install {} завершился с ошибкой ({st})",
                        pkgs.join(" ")
                    );
                }
                let snap = Box::new(state.data.read().await.clone());
                let _ = qf_apply_net_stack(&snap).await;
            }
            Ok("Пакеты iptables/ipset проверены и установлены через opkg".to_string())
        }
        "cleanup_tmpfs_artifacts" => {
            let mut freed = cleanup_tmpfs_dir_in(&crate::store::runtime_state_dir());
            freed = freed.saturating_add(cleanup_tmpfs_dir_in(Path::new("/tmp/tachyon-core")));
            let _ = core
                .clash_request("POST", "/tachyon/memory/trim", Some("{}"))
                .await;
            Ok(format!(
                "Временные файлы tmpfs очищены (освобождено {} КБ)",
                freed / 1024
            ))
        }
        "update_rulesets" => {
            let res = Box::pin(crate::updater::run_list_update_now(core)).await;
            let ok = res.get("success").and_then(Value::as_bool).unwrap_or(false)
                || res.get("ok").and_then(Value::as_bool).unwrap_or(false);
            let msg = res
                .get("message")
                .or_else(|| res.get("error"))
                .and_then(Value::as_str)
                .unwrap_or("Обновление списков .trs выполнено")
                .to_string();
            anyhow::ensure!(ok, "{msg}");
            Ok(msg)
        }
        "restart_stream_service" => {
            #[cfg(feature = "stream")]
            {
                match Box::pin(crate::stream_mgr::run_stream_service_action(
                    state, "restart",
                ))
                .await
                {
                    Ok(res) => {
                        let ok = res.get("success").and_then(Value::as_bool).unwrap_or(false)
                            || res.get("ok").and_then(Value::as_bool).unwrap_or(false);
                        anyhow::ensure!(
                            ok,
                            "{}",
                            res.get("error")
                                .or_else(|| res.get("message"))
                                .and_then(Value::as_str)
                                .unwrap_or("Не удалось перезапустить tachyon-stream")
                        );
                        Ok("Служба tachyon-stream перезапущена".to_string())
                    }
                    Err(e) => anyhow::bail!("{e}"),
                }
            }
            #[cfg(not(feature = "stream"))]
            {
                anyhow::bail!("Служба tachyon-stream недоступна в сборке Light");
            }
        }
        "fix_route_guard_order" => {
            let mut candidate = Box::new(state.data.read().await.clone());
            let moved = reorder_shadowed_sections_in_store(&mut candidate);
            if moved > 0 {
                Box::pin(transaction::commit_transaction(state, *candidate)).await?;
                Box::pin(core.apply_or_reload()).await?;
            }
            Ok(format!(
                "Порядок секций маршрутизации обновлён (поднято выше match_all: {moved})"
            ))
        }
        "ack_store_recovery" => {
            let mut live = state.live.write().await;
            live.last_store_recovery_warning = None;
            live.push_event(
                "info",
                "diagnostics",
                "Предупреждение о восстановлении хранилища подтверждено",
            );
            Ok("Предупреждение о восстановлении хранилища сброшено".to_string())
        }
        "upgrade_core" => {
            let res = qf_component_action(core, "tachyon-core", "update").await;
            let ok = res
                .get("ok")
                .and_then(Value::as_bool)
                .or_else(|| res.get("success").and_then(Value::as_bool))
                .or_else(|| res.pointer("/result/ok").and_then(Value::as_bool))
                .unwrap_or(false);
            let err_msg = res
                .get("error")
                .or_else(|| res.pointer("/result/error"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty());
            let msg = res
                .get("message")
                .or_else(|| res.pointer("/result/message"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or("Задача обновления tachyon-core запущена");
            anyhow::ensure!(ok && err_msg.is_none(), "{}", err_msg.unwrap_or(msg));
            Ok(msg.to_string())
        }
        "sync_flow_offload_guard" => {
            if crate::platform::is_entware() {
                return Ok(
                    "Среда Entware: защита fw4 Flow Offloading применяется только на OpenWrt"
                        .to_string(),
                );
            }
            let store_snapshot = Box::new(state.data.read().await.clone());
            qf_sync_flow_offload(&store_snapshot).await;
            if !cfg!(windows) {
                let wan6 = crate::store::probe_wan6_runtime_state();
                let ipv6_active = crate::store::resolve_effective_ipv6_state(
                    &store_snapshot.settings,
                    wan6.wan6_available,
                )
                .is_active();
                anyhow::ensure!(
                    flow_offload_guard_installed(&store_snapshot, ipv6_active),
                    "Файл защиты Flow Offloading (10-tachyon-offload.nft) не подтверждён после записи"
                );
            }
            Ok("Защитные правила Flow Offloading (10-tachyon-offload.nft) установлены".to_string())
        }
        "disable_flow_offloading" => {
            if crate::platform::is_entware() {
                return Ok(
                    "Среда Entware: отключение Flow Offloading через uci применяется только на OpenWrt; на Keenetic проверьте настройки аппаратного ускорения NAT (PPE)"
                        .to_string(),
                );
            }
            if !cfg!(windows) {
                for args in [
                    ["-q", "set", "firewall.@defaults[0].flow_offloading=0"],
                    ["-q", "set", "firewall.@defaults[0].flow_offloading_hw=0"],
                    ["-q", "commit", "firewall"],
                ] {
                    let st = Command::new("uci")
                        .args(args)
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .status()
                        .await?;
                    anyhow::ensure!(st.success(), "Ошибка uci {} ({st})", args.join(" "));
                }
                let fw_st = Command::new("/etc/init.d/firewall")
                    .arg("reload")
                    .status()
                    .await?;
                anyhow::ensure!(
                    fw_st.success(),
                    "Ошибка /etc/init.d/firewall reload ({fw_st})"
                );
                let _ = std::fs::remove_file(crate::net_stack::fw4_flow_offload_include_path());
                let _ =
                    std::fs::remove_file(crate::net_stack::fw4_flow_offload_legacy_include_path());
                let (sw, hw) = read_firewall_flow_offloading();
                anyhow::ensure!(
                    !sw && !hw,
                    "Flow Offloading остался активным после перезагрузки firewall (sw={sw}, hw={hw})"
                );
            }
            Ok(
                "Аппаратный и программный Flow Offloading отключены, firewall перезагружен"
                    .to_string(),
            )
        }
        _ => anyhow::bail!("Неизвестный код быстрого исправления: {fix_id}"),
    }
}

pub fn incidents_path() -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        crate::store::runtime_state_dir().join("incidents.json")
    }
    #[cfg(not(target_os = "linux"))]
    {
        std::env::temp_dir().join("tachyon-incidents.json")
    }
}

pub fn load_incidents_from(path: &Path) -> Vec<IncidentRecord> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    crate::store::from_json_str_via_value::<Vec<IncidentRecord>>(&raw).unwrap_or_default()
}

pub fn append_incident_in(path: &Path, mut rec: IncidentRecord) -> Vec<IncidentRecord> {
    rec.detail = crypto_gen::redact_string(&rec.detail);
    let mut list = load_incidents_from(path);
    list.push(rec);
    if list.len() > MAX_INCIDENTS {
        let excess = list.len() - MAX_INCIDENTS;
        list.drain(..excess);
    }
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(bytes) = crate::store::to_json_vec_pretty_via_compact(&list) {
        let _ = std::fs::write(path, bytes);
    }
    list
}

pub fn load_incidents() -> Vec<IncidentRecord> {
    load_incidents_from(&incidents_path())
}

#[inline(never)]
pub(super) fn run_local_doctor_with_core_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = DoctorReport> + Send + 'a>> {
    Box::pin(run_local_doctor_with_core(state, core))
}

#[inline(never)]
pub(super) fn apply_quick_fix_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    fix_id: &'a str,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<String>> + Send + 'a>> {
    Box::pin(apply_quick_fix(state, core, fix_id))
}

#[inline(never)]
pub(crate) fn rollback_snapshot_pinned<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    prev: Box<RouterStoreData>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + 'a>> {
    Box::pin(rollback_snapshot_boxed(state, core, prev))
}

#[inline(never)]
pub(crate) fn poll_telemetry_and_reconcile_boxed<'a>(
    core: &'a Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
    Box::pin(async move {
        struct VerifyFixGuard<'b>(&'b std::sync::atomic::AtomicBool);
        impl Drop for VerifyFixGuard<'_> {
            fn drop(&mut self) {
                self.0.store(false, std::sync::atomic::Ordering::Release);
            }
        }
        let acquired = core
            .in_verify_fix
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_ok();
        let _guard = acquired.then_some(VerifyFixGuard(&core.in_verify_fix));
        core.poll_telemetry_and_reconcile(0).await;
    })
}

#[inline(never)]
pub(crate) fn clone_store_boxed_sync(d: &RouterStoreData) -> Box<RouterStoreData> {
    Box::new(d.clone())
}

#[inline(never)]
pub(crate) fn clone_state_data_boxed<'a>(
    state: &'a Arc<AppState>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Box<RouterStoreData>> + Send + 'a>> {
    Box::pin(async move { clone_store_boxed_sync(&*state.data.read().await) })
}

#[inline(never)]
pub(crate) fn run_local_doctor_report_boxed<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Box<DoctorReport>> + Send + 'a>> {
    Box::pin(async move { Box::new(run_local_doctor_with_core_boxed(state, core).await) })
}

pub(super) fn finalize_bootstrap_dns_selection(
    healthy_servers: Vec<String>,
) -> anyhow::Result<Vec<String>> {
    anyhow::ensure!(
        !healthy_servers.is_empty(),
        "Ни один из проверочных bootstrap DNS не ответил — проверьте WAN и порт UDP/53"
    );
    Ok(healthy_servers)
}

pub(super) fn hysteria_brutal_cap_mbps() -> u64 {
    if sys_info::collect_host_info().mem_total_bytes <= 268_435_456 {
        200
    } else {
        500
    }
}

pub(super) fn mutate_switch_to_doh(candidate: &mut RouterStoreData) {
    candidate.settings.dns_type = "doh".to_string();
    candidate.settings.dns_servers = vec![
        "https://1.1.1.1/dns-query".to_string(),
        "https://dns.google/dns-query".to_string(),
    ];
}

pub(super) fn mutate_start_watchdog(candidate: &mut RouterStoreData) {
    candidate.settings.enable_watchdog = true;
}

pub(super) fn mutate_optimize_mtu(candidate: &mut RouterStoreData) {
    candidate.settings.tun_mtu = 1400;
}

pub(super) fn mutate_enable_fakeip_for_domain_sections(candidate: &mut RouterStoreData) -> usize {
    let mut changed = 0usize;
    for sec in &mut candidate.sections {
        if sec.enabled && sec.disable_fakeip {
            sec.disable_fakeip = false;
            changed += 1;
        }
    }
    changed
}

pub(super) fn mutate_enable_default_desync(
    candidate: &mut RouterStoreData,
) -> anyhow::Result<usize> {
    let mut enabled_count = 0usize;
    for s in &mut candidate.sections {
        let act = s.action.trim().to_ascii_lowercase();
        let conn = s.connection_type.trim().to_ascii_lowercase();
        if matches!(act.as_str(), "block" | "reject") || matches!(conn.as_str(), "block" | "reject")
        {
            continue;
        }
        if !s.enabled {
            s.enabled = true;
            enabled_count += 1;
        }
    }
    anyhow::ensure!(
        enabled_count > 0,
        "Нет отключённых не-block секций для включения (создайте или настройте секцию маршрутизации вручную)"
    );
    if candidate.outbound_sources.is_empty() {
        candidate.outbound_sources.push(OutboundSource {
            id: "src_adaptive_desync".to_string(),
            enabled: true,
            name: "Adaptive Desync 2.0".to_string(),
            source_type: "desync".to_string(),
            desync_preset: "adaptive".to_string(),
            desync_auto_tune: true,
            ..Default::default()
        });
    }
    Ok(enabled_count)
}

pub(super) fn mutate_fix_fakeip_cidr(candidate: &mut RouterStoreData) -> anyhow::Result<String> {
    let cur = candidate.settings.fakeip_inet4_range.clone();
    let chosen = select_non_colliding_fakeip_cidr_with(&cur, |cidr| {
        #[cfg(feature = "monitoring-full")]
        {
            crate::dns_doctor::check_fakeip_cidr_collision(cidr).is_some()
        }
        #[cfg(not(feature = "monitoring-full"))]
        {
            let _ = cidr;
            false
        }
    })
    .ok_or_else(|| anyhow::anyhow!("Не найден свободный диапазон FakeIP RFC 2544"))?;
    let chosen_s = chosen.to_string();
    candidate.settings.fakeip_inet4_range = chosen_s.clone();
    Ok(chosen_s)
}

fn compact_json_str<T: serde::Serialize>(val: &T) -> String {
    serde_json::to_string(val).unwrap_or_default()
}

pub(crate) fn diff_store_changes(
    before: &RouterStoreData,
    after: &RouterStoreData,
) -> Vec<DryRunChange> {
    let mut changes = Vec::new();
    let mut push = |path: String, label: String, b: String, a: String| {
        if b != a {
            changes.push(DryRunChange {
                path,
                label,
                before: b,
                after: a,
            });
        }
    };

    let bs = &before.settings;
    let ns = &after.settings;
    push(
        "settings.proxy_mode".to_string(),
        "Режим перехвата".to_string(),
        bs.proxy_mode.clone(),
        ns.proxy_mode.clone(),
    );
    push(
        "settings.dns_type".to_string(),
        "Протокол DNS".to_string(),
        bs.dns_type.clone(),
        ns.dns_type.clone(),
    );
    push(
        "settings.dns_servers".to_string(),
        "DNS-серверы".to_string(),
        compact_json_str(&bs.dns_servers),
        compact_json_str(&ns.dns_servers),
    );
    push(
        "settings.bootstrap_dns_servers".to_string(),
        "Bootstrap DNS".to_string(),
        compact_json_str(&bs.bootstrap_dns_servers),
        compact_json_str(&ns.bootstrap_dns_servers),
    );
    push(
        "settings.fakeip_enabled".to_string(),
        "FakeIP".to_string(),
        bs.fakeip_enabled.to_string(),
        ns.fakeip_enabled.to_string(),
    );
    push(
        "settings.fakeip_inet4_range".to_string(),
        "Подсеть FakeIP IPv4".to_string(),
        bs.fakeip_inet4_range.clone(),
        ns.fakeip_inet4_range.clone(),
    );
    push(
        "settings.tun_mtu".to_string(),
        "MTU интерфейса".to_string(),
        bs.tun_mtu.to_string(),
        ns.tun_mtu.to_string(),
    );
    push(
        "settings.enable_watchdog".to_string(),
        "Автономный Watchdog".to_string(),
        bs.enable_watchdog.to_string(),
        ns.enable_watchdog.to_string(),
    );
    push(
        "settings.ipv6_mode".to_string(),
        "Режим IPv6".to_string(),
        bs.ipv6_mode.clone(),
        ns.ipv6_mode.clone(),
    );
    push(
        "settings.selective_tproxy".to_string(),
        "Выборочный TProxy".to_string(),
        bs.selective_tproxy.to_string(),
        ns.selective_tproxy.to_string(),
    );

    let b_order: Vec<&str> = before.sections.iter().map(|s| s.id.as_str()).collect();
    let a_order: Vec<&str> = after.sections.iter().map(|s| s.id.as_str()).collect();
    if b_order != a_order {
        push(
            "sections".to_string(),
            "Порядок/состав секций".to_string(),
            compact_json_str(&b_order),
            compact_json_str(&a_order),
        );
    }
    for nsec in &after.sections {
        if let Some(bsec) = before.sections.iter().find(|s| s.id == nsec.id) {
            let tag = if nsec.label.trim().is_empty() {
                nsec.id.as_str()
            } else {
                nsec.label.as_str()
            };
            push(
                format!("sections[{}].enabled", nsec.id),
                format!("Секция «{tag}» активна"),
                bsec.enabled.to_string(),
                nsec.enabled.to_string(),
            );
            push(
                format!("sections[{}].disable_fakeip", nsec.id),
                format!("Секция «{tag}» disable_fakeip"),
                bsec.disable_fakeip.to_string(),
                nsec.disable_fakeip.to_string(),
            );
            push(
                format!("sections[{}].action", nsec.id),
                format!("Секция «{tag}» действие"),
                bsec.action.clone(),
                nsec.action.clone(),
            );
            push(
                format!("sections[{}].connection_type", nsec.id),
                format!("Секция «{tag}» тип подключения"),
                bsec.connection_type.clone(),
                nsec.connection_type.clone(),
            );
            push(
                format!("sections[{}].outbound_detour_enabled", nsec.id),
                format!("Секция «{tag}» fallback активен"),
                bsec.outbound_detour_enabled.to_string(),
                nsec.outbound_detour_enabled.to_string(),
            );
            push(
                format!("sections[{}].outbound_detour_section", nsec.id),
                format!("Секция «{tag}» fallback"),
                bsec.outbound_detour_section.clone(),
                nsec.outbound_detour_section.clone(),
            );
            push(
                format!("sections[{}].outbound_source_refs", nsec.id),
                format!("Секция «{tag}» источники"),
                compact_json_str(&bsec.outbound_source_refs),
                compact_json_str(&nsec.outbound_source_refs),
            );
            push(
                format!("sections[{}].outbound_group_ref", nsec.id),
                format!("Секция «{tag}» группа узлов"),
                bsec.outbound_group_ref.clone(),
                nsec.outbound_group_ref.clone(),
            );
            push(
                format!("sections[{}].balancer_refs", nsec.id),
                format!("Секция «{tag}» балансировщики"),
                compact_json_str(&bsec.balancer_refs),
                compact_json_str(&nsec.balancer_refs),
            );
            push(
                format!("sections[{}].active_selected_tag", nsec.id),
                format!("Секция «{tag}» выбранный узел"),
                bsec.active_selected_tag.clone(),
                nsec.active_selected_tag.clone(),
            );
        }
    }

    for nbal in &after.balancers {
        if let Some(bbal) = before.balancers.iter().find(|b| b.id == nbal.id) {
            let tag = if nbal.name.trim().is_empty() {
                nbal.id.as_str()
            } else {
                nbal.name.as_str()
            };
            push(
                format!("balancers[{}].check_interval", nbal.id),
                format!("Балансировщик «{tag}» интервал"),
                bbal.check_interval.to_string(),
                nbal.check_interval.to_string(),
            );
            push(
                format!("balancers[{}].urltest_active_check_interval", nbal.id),
                format!("Балансировщик «{tag}» active_check_interval"),
                bbal.urltest_active_check_interval.clone(),
                nbal.urltest_active_check_interval.clone(),
            );
            push(
                format!("balancers[{}].tolerance", nbal.id),
                format!("Балансировщик «{tag}» tolerance"),
                bbal.tolerance.to_string(),
                nbal.tolerance.to_string(),
            );
            push(
                format!("balancers[{}].fallback_section", nbal.id),
                format!("Балансировщик «{tag}» fallback"),
                bbal.fallback_section.clone(),
                nbal.fallback_section.clone(),
            );
        }
    }

    let b_src_ids: Vec<&str> = before
        .outbound_sources
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    let a_src_ids: Vec<&str> = after
        .outbound_sources
        .iter()
        .map(|s| s.id.as_str())
        .collect();
    if b_src_ids != a_src_ids {
        push(
            "outbound_sources".to_string(),
            "Источники узлов".to_string(),
            compact_json_str(&b_src_ids),
            compact_json_str(&a_src_ids),
        );
    }
    for nsrc in &after.outbound_sources {
        if let Some(bsrc) = before.outbound_sources.iter().find(|s| s.id == nsrc.id) {
            push(
                format!("outbound_sources[{}].masque_mtu", nsrc.id),
                format!("Источник «{}» MASQUE MTU", nsrc.id),
                bsrc.masque_mtu.to_string(),
                nsrc.masque_mtu.to_string(),
            );
            push(
                format!("outbound_sources[{}].desync_preset", nsrc.id),
                format!("Источник «{}» desync_preset", nsrc.id),
                bsrc.desync_preset.clone(),
                nsrc.desync_preset.clone(),
            );
            push(
                format!("outbound_sources[{}].desync_auto_tune", nsrc.id),
                format!("Источник «{}» desync_auto_tune", nsrc.id),
                bsrc.desync_auto_tune.to_string(),
                nsrc.desync_auto_tune.to_string(),
            );
            push(
                format!("outbound_sources[{}].desync_mode", nsrc.id),
                format!("Источник «{}» desync_mode", nsrc.id),
                bsrc.desync_mode.clone(),
                nsrc.desync_mode.clone(),
            );
            push(
                format!("outbound_sources[{}].desync_fooling", nsrc.id),
                format!("Источник «{}» desync_fooling", nsrc.id),
                bsrc.desync_fooling.clone(),
                nsrc.desync_fooling.clone(),
            );
            push(
                format!("outbound_sources[{}].desync_split_pos", nsrc.id),
                format!("Источник «{}» desync_split_pos", nsrc.id),
                bsrc.desync_split_pos.clone(),
                nsrc.desync_split_pos.clone(),
            );
            push(
                format!("outbound_sources[{}].desync_ttl", nsrc.id),
                format!("Источник «{}» desync_ttl", nsrc.id),
                bsrc.desync_ttl.to_string(),
                nsrc.desync_ttl.to_string(),
            );
            push(
                format!("outbound_sources[{}].desync_fake_sni", nsrc.id),
                format!("Источник «{}» desync_fake_sni", nsrc.id),
                bsrc.desync_fake_sni.clone(),
                nsrc.desync_fake_sni.clone(),
            );
            push(
                format!("outbound_sources[{}].desync_repeats", nsrc.id),
                format!("Источник «{}» desync_repeats", nsrc.id),
                bsrc.desync_repeats.to_string(),
                nsrc.desync_repeats.to_string(),
            );
            push(
                format!("outbound_sources[{}].desync_split_delay_ms", nsrc.id),
                format!("Источник «{}» desync_split_delay_ms", nsrc.id),
                bsrc.desync_split_delay_ms.to_string(),
                nsrc.desync_split_delay_ms.to_string(),
            );
            push(
                format!("outbound_sources[{}].desync_tlsrec_first", nsrc.id),
                format!("Источник «{}» desync_tlsrec_first", nsrc.id),
                bsrc.desync_tlsrec_first.to_string(),
                nsrc.desync_tlsrec_first.to_string(),
            );
            push(
                format!("outbound_sources[{}].desync_seqovl", nsrc.id),
                format!("Источник «{}» desync_seqovl", nsrc.id),
                bsrc.desync_seqovl.to_string(),
                nsrc.desync_seqovl.to_string(),
            );
            push(
                format!("outbound_sources[{}].desync_syndata", nsrc.id),
                format!("Источник «{}» desync_syndata", nsrc.id),
                bsrc.desync_syndata.to_string(),
                nsrc.desync_syndata.to_string(),
            );
            push(
                format!("outbound_sources[{}].desync_wsize", nsrc.id),
                format!("Источник «{}» desync_wsize", nsrc.id),
                bsrc.desync_wsize.to_string(),
                nsrc.desync_wsize.to_string(),
            );
            push(
                format!("outbound_sources[{}].desync_ipfrag", nsrc.id),
                format!("Источник «{}» desync_ipfrag", nsrc.id),
                bsrc.desync_ipfrag.to_string(),
                nsrc.desync_ipfrag.to_string(),
            );
            push(
                format!("outbound_sources[{}].desync_quic_fake", nsrc.id),
                format!("Источник «{}» desync_quic_fake", nsrc.id),
                bsrc.desync_quic_fake.to_string(),
                nsrc.desync_quic_fake.to_string(),
            );
            push(
                format!("outbound_sources[{}].desync_udplen", nsrc.id),
                format!("Источник «{}» desync_udplen", nsrc.id),
                bsrc.desync_udplen.to_string(),
                nsrc.desync_udplen.to_string(),
            );
            push(
                format!("outbound_sources[{}].desync_udp_repeats", nsrc.id),
                format!("Источник «{}» desync_udp_repeats", nsrc.id),
                bsrc.desync_udp_repeats.to_string(),
                nsrc.desync_udp_repeats.to_string(),
            );
            push(
                format!("outbound_sources[{}].desync_udp_fake_ttl", nsrc.id),
                format!("Источник «{}» desync_udp_fake_ttl", nsrc.id),
                bsrc.desync_udp_fake_ttl.to_string(),
                nsrc.desync_udp_fake_ttl.to_string(),
            );
            push(
                format!("outbound_sources[{}].desync_host_fake", nsrc.id),
                format!("Источник «{}» desync_host_fake", nsrc.id),
                bsrc.desync_host_fake.to_string(),
                nsrc.desync_host_fake.to_string(),
            );
            push(
                format!("outbound_sources[{}].desync_wscale", nsrc.id),
                format!("Источник «{}» desync_wscale", nsrc.id),
                bsrc.desync_wscale
                    .map(|v| v.to_string())
                    .unwrap_or_default(),
                nsrc.desync_wscale
                    .map(|v| v.to_string())
                    .unwrap_or_default(),
            );
            if bsrc.outbound_jsons != nsrc.outbound_jsons {
                push(
                    format!("outbound_sources[{}].outbound_jsons", nsrc.id),
                    format!("Источник «{}» параметры узлов", nsrc.id),
                    format!("{} записей", bsrc.outbound_jsons.len()),
                    "обновлены лимиты/MTU".to_string(),
                );
            }
            if bsrc.masque_configs != nsrc.masque_configs {
                push(
                    format!("outbound_sources[{}].masque_configs", nsrc.id),
                    format!("Источник «{}» MASQUE конфиги", nsrc.id),
                    format!("{} записей", bsrc.masque_configs.len()),
                    "обновлён MTU".to_string(),
                );
            }
        }
    }

    #[cfg(feature = "server-inbounds")]
    for nsrv in &after.servers {
        if let Some(bsrv) = before.servers.iter().find(|s| s.id == nsrv.id) {
            push(
                format!("servers[{}].hysteria2_up_mbps", nsrv.id),
                format!("Сервер «{}» Hysteria2 up_mbps", nsrv.id),
                bsrv.hysteria2_up_mbps.to_string(),
                nsrv.hysteria2_up_mbps.to_string(),
            );
            push(
                format!("servers[{}].hysteria2_down_mbps", nsrv.id),
                format!("Сервер «{}» Hysteria2 down_mbps", nsrv.id),
                bsrv.hysteria2_down_mbps.to_string(),
                nsrv.hysteria2_down_mbps.to_string(),
            );
        }
    }

    changes
}

#[inline(never)]
pub(super) async fn build_quick_fix_dry_run_preview(
    state: &Arc<AppState>,
    fix_id: &str,
) -> DryRunPreview {
    let wf = crate::remediation::writes_flash(fix_id);
    if fix_id.contains(',') {
        let mut all_changes = Vec::new();
        let mut impact = "none";
        for part in fix_id.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            let sub = Box::pin(build_quick_fix_dry_run_preview(state, part)).await;
            if sub.restart_impact == "cold_restart" {
                impact = "cold_restart";
            } else if sub.restart_impact == "hot_reload" && impact == "none" {
                impact = "hot_reload";
            }
            all_changes.extend(sub.changes);
        }
        return DryRunPreview {
            changes: all_changes,
            restart_impact: impact.to_string(),
            writes_flash: wf,
        };
    }

    let (base_id, arg) = match fix_id.trim().split_once(':') {
        Some((h, t)) => (h.trim(), Some(t.trim())),
        None => (fix_id.trim(), None),
    };

    let before_store = clone_state_data_boxed(state).await;
    let mut candidate = clone_store_boxed_sync(&before_store);
    let mut extra_changes: Vec<DryRunChange> = Vec::new();
    let mut is_store_fix = true;
    let mut is_lkg_loaded = false;
    let mut no_reload = false;
    let mut explicit_impact: Option<&'static str> = None;

    match base_id {
        "fix_bootstrap_dns" => {
            extra_changes.push(DryRunChange {
                path: "settings.bootstrap_dns_servers".to_string(),
                label: "Bootstrap DNS".to_string(),
                before: compact_json_str(&before_store.settings.bootstrap_dns_servers),
                after: "до 2 проверенных из [77.88.8.8, 1.1.1.1, 9.9.9.9, 8.8.8.8, 77.88.8.1, 223.5.5.5]".to_string(),
            });
            explicit_impact = Some("hot_reload");
        }
        "switch_to_doh" => mutate_switch_to_doh(&mut candidate),
        "fix_fakeip_cidr" => {
            if let Err(e) = mutate_fix_fakeip_cidr(&mut candidate) {
                extra_changes.push(DryRunChange {
                    path: "settings.fakeip_inet4_range".to_string(),
                    label: "Подсеть FakeIP IPv4".to_string(),
                    before: before_store.settings.fakeip_inet4_range.clone(),
                    after: format!("без изменений ({e})"),
                });
                explicit_impact = Some("none");
            }
        }
        "enable_fakeip_for_domain_sections" => {
            let _ = mutate_enable_fakeip_for_domain_sections(&mut candidate);
        }
        "fix_quic_brutal_rate" => {
            let _ = clamp_hysteria2_brutal_in_store(&mut candidate, hysteria_brutal_cap_mbps());
        }
        "fix_masque_mtu" => {
            let _ = normalize_masque_mtu_in_store(&mut candidate);
        }
        "fix_quic_urltest" => {
            let _ = relax_quic_urltest_in_store(&mut candidate, arg);
        }
        "stabilize_flapping_group" => match resolve_flapping_group(state, arg).await {
            Ok(group) => {
                let _ = relax_quic_urltest_in_store(&mut candidate, Some(&group));
                extra_changes.push(DryRunChange {
                    path: format!("runtime.group[{group}]"),
                    label: format!("Стабилизация группы «{group}»"),
                    before: "активные зависшие сессии".to_string(),
                    after: "закрыть зависшие сессии (>30 с) и сбросить историю переключений"
                        .to_string(),
                });
            }
            Err(e) => {
                extra_changes.push(DryRunChange {
                    path: "runtime.group_selection_history".to_string(),
                    label: "Стабилизация группы".to_string(),
                    before: "нет данных".to_string(),
                    after: format!("без изменений ({e})"),
                });
                explicit_impact = Some("none");
            }
        },
        "fix_route_guard_order" => {
            let _ = reorder_shadowed_sections_in_store(&mut candidate);
        }
        "enable_default_desync" => {
            if let Err(e) = mutate_enable_default_desync(&mut candidate) {
                extra_changes.push(DryRunChange {
                    path: "sections".to_string(),
                    label: "Секции маршрутизации".to_string(),
                    before: "без подходящих отключённых секций".to_string(),
                    after: format!("ошибка: {e}"),
                });
                explicit_impact = Some("none");
            }
        }
        "optimize_mtu" => mutate_optimize_mtu(&mut candidate),
        "start_watchdog" => {
            mutate_start_watchdog(&mut candidate);
            no_reload = true;
        }
        "repair_tun_or_switch_tproxy" => {
            if cfg!(windows) || !Path::new("/dev/net/tun").exists() {
                candidate.settings.proxy_mode = "tproxy".to_string();
            } else {
                extra_changes.push(DryRunChange {
                    path: "/dev/net/tun".to_string(),
                    label: "Устройство TUN".to_string(),
                    before: "доступно".to_string(),
                    after: "проверка modprobe tun и пересборка сетевого стека".to_string(),
                });
                explicit_impact = Some("cold_restart");
            }
        }
        "rollback_known_good" | "restore_lkg" => {
            match transaction::load_known_good(&state.lkg_path) {
                Ok(lkg) => {
                    *candidate = lkg;
                    is_lkg_loaded = true;
                }
                Err(e) => {
                    extra_changes.push(DryRunChange {
                        path: "known_good".to_string(),
                        label: "Снимок Last Known Good".to_string(),
                        before: "текущая конфигурация".to_string(),
                        after: format!("недоступен ({e})"),
                    });
                    explicit_impact = Some("none");
                }
            }
        }
        _ => {
            is_store_fix = false;
        }
    }

    if is_store_fix {
        let mut changes = diff_store_changes(&before_store, &candidate);
        let mut has_store_diff = !changes.is_empty();
        if is_lkg_loaded && !has_store_diff && store_data_changed(&before_store, &candidate) {
            changes.push(DryRunChange {
                path: "store".to_string(),
                label: "Восстановление конфигурации из LKG".to_string(),
                before: "текущий store".to_string(),
                after: "снимок LKG".to_string(),
            });
            has_store_diff = true;
        }
        changes.extend(extra_changes);
        let restart_impact = if let Some(imp) = explicit_impact {
            imp
        } else if no_reload || !has_store_diff {
            "none"
        } else {
            transaction::compute_restart_impact(&before_store, &candidate)
        };
        return DryRunPreview {
            changes,
            restart_impact: restart_impact.to_string(),
            writes_flash: wf,
        };
    }

    let (path, label, before, after, impact) = match base_id {
        "disable_flow_offloading" => {
            let (sw, hw) = if cfg!(windows) || crate::platform::is_entware() {
                (false, false)
            } else {
                read_firewall_flow_offloading_exact()
            };
            (
                "uci:firewall.@defaults[0]",
                "Flow Offloading",
                format!("sw={sw}, hw={hw}"),
                "sw=false, hw=false + firewall reload".to_string(),
                "none",
            )
        }
        "sync_flow_offload_guard" => (
            "/etc/nftables.d/10-tachyon-offload.nft",
            "Защита Flow Offloading",
            "отсутствует/устарела".to_string(),
            "установить защитные правила fw4".to_string(),
            "none",
        ),
        "fix_dnsmasq" => (
            "/tmp/dnsmasq.d/tachyon.conf",
            "Каскад dnsmasq",
            "требует проверки".to_string(),
            "синхронизировать drop-in и перезапустить dnsmasq".to_string(),
            "none",
        ),
        "fix_odhcpd_ipv6_dns" => (
            "/etc/config/dhcp",
            "IPv6 DNS в odhcpd",
            "требует проверки".to_string(),
            "синхронизировать ra_dns / list dns и odhcpd".to_string(),
            "none",
        ),
        "fix_resolv_symlink" => (
            "/etc/resolv.conf",
            "Симлинк resolv.conf",
            "требует проверки".to_string(),
            "указать на локальный resolv.conf с nameserver".to_string(),
            "none",
        ),
        "fix_ip_symlink" => (
            "/sbin/ip",
            "Симлинк iproute2",
            "требует проверки".to_string(),
            "восстановить ссылку на полный бинарник ip".to_string(),
            "none",
        ),
        "enable_autostart" => (
            "init.d/tachyon",
            "Автозапуск службы",
            "отключён".to_string(),
            "включить при загрузке роутера".to_string(),
            "none",
        ),
        "restart_core" | "start_core" | "start_tachyon_core" => (
            "service:tachyon-core",
            "Процесс ядра",
            "остановлен/требует перезапуска".to_string(),
            "запустить/перезапустить tachyon-core".to_string(),
            "cold_restart",
        ),
        "hot_reload_core" | "doctor_fix" => (
            "service:tachyon-core",
            "Конфигурация ядра",
            "текущая".to_string(),
            "применить через Hot-Reload".to_string(),
            "hot_reload",
        ),
        "heal_network_stack" | "rebuild_rules" | "reset_firewall" | "reconcile_nftables"
        | "reconcile_firewall" => (
            "runtime:net_stack",
            "Правила перехвата и маршруты",
            "требует пересборки".to_string(),
            "перестроить nftables/iptables и ip rule".to_string(),
            "none",
        ),
        "flush_conntrack" => (
            "runtime:conntrack",
            "Таблица сессий и conntrack",
            "активные соединения".to_string(),
            "закрыть соединения ядра и очистить conntrack".to_string(),
            "none",
        ),
        "reset_outbound_pool" => (
            "clash:/tachyon/outbound/reset",
            "Пул узла",
            arg.unwrap_or("автовыбор").to_string(),
            "rebind/probe и закрытие зависших сессий".to_string(),
            "none",
        ),
        "reselect_outbound_group" => (
            "clash:/proxies/{group}",
            "Выбор узла группы",
            arg.unwrap_or("").to_string(),
            "замерить задержку участников и переключить на быстрый живой узел".to_string(),
            "none",
        ),
        "reset_desync_cache" => (
            "clash:DELETE /tachyon/desync/domains",
            "Кэш стратегий desync",
            "обученные записи".to_string(),
            "очистить кэш адаптивных стратегий".to_string(),
            "none",
        ),
        "reset_desync_host" => (
            "clash:POST /tachyon/desync/domains",
            "Стратегия desync хоста",
            arg.unwrap_or("").to_string(),
            "сбросить обученную стратегию и QUIC-состояние (action=relearn)".to_string(),
            "none",
        ),
        "clear_dns_cache" | "restart_core_dns" | "restart_tachyon_core_dns" | "flush_core_dns" => (
            "clash:/tachyon/dns/flush",
            "Кэш DNS ядра",
            "текущий кэш".to_string(),
            if base_id == "flush_core_dns" {
                "очистить DNS-кэш и апстримы ядра".to_string()
            } else {
                "очистить DNS-кэш ядра и перезапустить dnsmasq".to_string()
            },
            "none",
        ),
        _ => (
            base_id,
            crate::remediation::lookup_fix(fix_id)
                .map(|(s, _)| s.label_ru)
                .unwrap_or(base_id),
            "текущее состояние".to_string(),
            crate::remediation::lookup_fix(fix_id)
                .map(|(s, _)| s.description_ru.to_string())
                .unwrap_or_else(|| format!("выполнить {fix_id}")),
            "none",
        ),
    };
    DryRunPreview {
        changes: vec![DryRunChange {
            path: path.to_string(),
            label: label.to_string(),
            before,
            after,
        }],
        restart_impact: impact.to_string(),
        writes_flash: wf,
    }
}

fn is_excluded_group_reselect_member(tag: &str) -> bool {
    is_builtin_non_proxy_outbound(tag)
        || matches!(
            tag.trim().to_ascii_lowercase().as_str(),
            "direct" | "direct-out" | "lo-direct-out" | "lan-direct-out"
        )
}

pub(super) async fn reselect_outbound_group_exec(
    core: &Arc<CoreManager>,
    group: &str,
) -> anyhow::Result<String> {
    let enc_group = crate::store::url_encode_component(group);
    let info_path = format!("/proxies/{enc_group}");
    let group_info = core
        .clash_request("GET", &info_path, None)
        .await
        .map_err(|e| anyhow::anyhow!("Не удалось получить группу '{group}': {e}"))?;
    let allowed: Option<std::collections::HashSet<String>> =
        group_info.get("all").and_then(Value::as_array).map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| {
                    !s.is_empty()
                        && !is_excluded_group_reselect_member(s)
                        && !s.eq_ignore_ascii_case(group)
                })
                .map(ToOwned::to_owned)
                .collect()
        });
    if allowed
        .as_ref()
        .is_some_and(std::collections::HashSet::is_empty)
    {
        anyhow::bail!("В группе '{group}' нет доступных выбираемых прокси-узлов");
    }

    let delay_path = format!(
        "/group/{enc_group}/delay?url=https%3A%2F%2Fwww.gstatic.com%2Fgenerate_204&timeout=4000"
    );
    let delays_val = core
        .clash_request("GET", &delay_path, None)
        .await
        .map_err(|e| anyhow::anyhow!("Не удалось измерить задержку группы '{group}': {e}"))?;
    let Some(map) = delays_val.as_object() else {
        anyhow::bail!("Некорректный ответ /group/{group}/delay");
    };
    let best = map
        .iter()
        .filter_map(|(name, v)| {
            let ms = v.as_u64()?;
            if ms == 0
                || is_excluded_group_reselect_member(name)
                || name.eq_ignore_ascii_case(group)
                || allowed.as_ref().is_some_and(|set| !set.contains(name))
            {
                return None;
            }
            Some((ms, name.as_str()))
        })
        .min_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));
    let Some((best_ms, best_name)) = best else {
        anyhow::bail!("В группе '{group}' нет доступных (живых) узлов для переключения");
    };
    let put_body = json!({ "name": best_name }).to_string();
    core.clash_request("PUT", &info_path, Some(&put_body))
        .await
        .map_err(|e| {
            anyhow::anyhow!("Не удалось переключить группу '{group}' на '{best_name}': {e}")
        })?;
    Ok(format!(
        "Группа '{group}' переключена на живой узел '{best_name}' ({best_ms} мс)"
    ))
}

pub(super) async fn reset_desync_host_exec(
    core: &Arc<CoreManager>,
    host: &str,
) -> anyhow::Result<String> {
    let body = json!({ "host": host, "action": "relearn" }).to_string();
    let res = core
        .clash_request("POST", "/tachyon/desync/domains", Some(&body))
        .await
        .map_err(|e| anyhow::anyhow!("Не удалось сбросить desync для '{host}': {e}"))?;
    let ok = res.get("ok").and_then(Value::as_bool).unwrap_or(false);
    anyhow::ensure!(
        ok,
        "Ядро отклонило сброс desync для '{host}': {}",
        res.get("message")
            .or_else(|| res.get("error"))
            .and_then(Value::as_str)
            .unwrap_or("ответ без ok=true")
    );
    Ok(format!(
        "Стратегия desync и состояние QUIC сброшены для хоста '{host}'"
    ))
}

pub(super) async fn resolve_flapping_group(
    state: &Arc<AppState>,
    explicit_group: Option<&str>,
) -> anyhow::Result<String> {
    match explicit_group {
        Some(g) => {
            let g = g.trim();
            anyhow::ensure!(!g.is_empty(), "Пустая группа для stabilize_flapping_group");
            Ok(g.to_string())
        }
        None => {
            let now = unix_now_secs();
            let live = state.live.read().await;
            live.group_selection_history
                .iter()
                .filter_map(|(g, hist)| {
                    let switches_10m = hist
                        .switch_timestamps
                        .iter()
                        .filter(|&&ts| {
                            ts > 0
                                && ts <= now.saturating_add(60)
                                && now.saturating_sub(ts) <= crate::store::GROUP_FLAP_WINDOW_SECS
                        })
                        .count();
                    (switches_10m >= crate::store::GROUP_FLAP_THRESHOLD)
                        .then(|| (g.clone(), switches_10m, hist.last_seen_ts))
                })
                .max_by_key(|(_, sw, ts)| (*sw, *ts))
                .map(|(g, _, _)| g)
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "Нет нестабильных (flapping) групп в телеметрии для стабилизации"
                    )
                })
        }
    }
}

pub(super) async fn stabilize_flapping_group_exec(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    explicit_group: Option<&str>,
) -> anyhow::Result<String> {
    let group = resolve_flapping_group(state, explicit_group).await?;
    let kicked = core
        .kick_core_filtered(None, None, Some(&group), Some(30_000))
        .await
        .ok()
        .and_then(|v| v.get("closed").and_then(Value::as_u64))
        .unwrap_or(0);
    let mut candidate = Box::new(state.data.read().await.clone());
    let relaxed = relax_quic_urltest_in_store(&mut candidate, Some(&group));
    if relaxed > 0 {
        Box::pin(transaction::commit_transaction(state, *candidate)).await?;
        Box::pin(core.apply_or_reload()).await?;
    }
    state
        .live
        .write()
        .await
        .group_selection_history
        .remove(&group);
    Ok(format!(
        "Группа '{group}' стабилизирована (закрыто зависших сессий: {kicked}, обновлено балансировщиков: {relaxed})"
    ))
}

pub(super) fn count_target_findings(
    findings: &[DoctorFinding],
    fix_id: &str,
    target_prefixes: &[&str],
    target_arg: Option<&str>,
) -> usize {
    let suffix = target_arg.map(|arg| format!("_{arg}"));
    findings
        .iter()
        .filter(|f| {
            if f.suppressed_by.is_some() {
                return false;
            }
            let matches_prefix = target_prefixes.iter().any(|p| f.id.starts_with(p));
            if let Some(ref sfx) = suffix {
                f.quick_fix_id == fix_id || (matches_prefix && f.id.ends_with(sfx.as_str()))
            } else {
                matches_prefix
            }
        })
        .count()
}

#[inline(never)]
pub(crate) fn store_data_changed(prev: &RouterStoreData, cur: &RouterStoreData) -> bool {
    let Ok(prev_bytes) = crate::store::to_json_vec_pretty_via_compact(prev) else {
        return true;
    };
    let Ok(cur_bytes) = crate::store::to_json_vec_pretty_via_compact(cur) else {
        return true;
    };
    prev_bytes != cur_bytes
}

async fn restore_firewall_flow_offloading(sw: bool, hw: bool) -> bool {
    if cfg!(windows) || crate::platform::is_entware() {
        return false;
    }
    let sw_arg = if sw {
        "firewall.@defaults[0].flow_offloading=1"
    } else {
        "firewall.@defaults[0].flow_offloading=0"
    };
    let hw_arg = if hw {
        "firewall.@defaults[0].flow_offloading_hw=1"
    } else {
        "firewall.@defaults[0].flow_offloading_hw=0"
    };
    for args in [
        ["-q", "set", sw_arg],
        ["-q", "set", hw_arg],
        ["-q", "commit", "firewall"],
    ] {
        match Command::new("uci")
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .await
        {
            Ok(st) if st.success() => {}
            _ => return false,
        }
    }
    Command::new("/etc/init.d/firewall")
        .arg("reload")
        .status()
        .await
        .is_ok_and(|st| st.success())
}

#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn record_quick_fix_incident_boxed<'a>(
    state: &'a Arc<AppState>,
    fix_id: &'a str,
    trigger: &'a str,
    message: &'a str,
    before_healthy: bool,
    after_healthy: bool,
    before_count: usize,
    after_count: usize,
    rolled_back: bool,
    outcome: &'a str,
    final_ok: bool,
    duration_ms: u64,
    subsystem: String,
    root_cause_str: String,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
    Box::pin(async move {
        let inc = IncidentRecord {
            id: format!("inc-{}-{}", unix_now_secs(), crypto_gen::generate_hex(3)),
            timestamp: unix_now_secs(),
            subsystem,
            root_cause: root_cause_str,
            fix_id: fix_id.to_string(),
            before_ok: before_healthy,
            after_ok: after_healthy,
            rolled_back,
            outcome: outcome.to_string(),
            detail: message.to_string(),
            trigger: trigger.to_string(),
            before_findings: before_count,
            after_findings: after_count,
            duration_ms,
        };
        let incidents = append_incident_in(&incidents_path(), inc);
        let mut live = state.live.write().await;
        live.incidents = incidents;
        live.push_event(
            if final_ok { "info" } else { "warn" },
            "diagnostics",
            &format!("QuickFix '{fix_id}' [{trigger}]: {message}"),
        );
    })
}

/// Verified Quick Fix executor with dry-run preview, per-action cooldown, settle wait,
/// target verification, automatic config rollback on regression, and zero-flash-wear tmpfs IncidentMemory recording.
#[cfg_attr(not(test), allow(dead_code))]
#[inline(never)]
pub async fn apply_quick_fix_verified(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    fix_id: &str,
    dry_run: bool,
    force: bool,
) -> anyhow::Result<VerifiedFixResult> {
    Box::pin(apply_quick_fix_verified_with_trigger(
        state, core, fix_id, dry_run, force, "manual",
    ))
    .await
}

#[inline(never)]
pub fn apply_quick_fix_verified_with_trigger<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    fix_id: &'a str,
    dry_run: bool,
    force: bool,
    trigger: &'a str,
) -> std::pin::Pin<
    Box<dyn std::future::Future<Output = anyhow::Result<VerifiedFixResult>> + Send + 'a>,
> {
    Box::pin(async move {
        let (res, _) = apply_quick_fix_verified_with_before(
            state, core, fix_id, dry_run, force, trigger, None,
        )
        .await?;
        Ok(res)
    })
}

#[inline(never)]
pub fn apply_quick_fix_verified_with_before<'a>(
    state: &'a Arc<AppState>,
    core: &'a Arc<CoreManager>,
    fix_id: &'a str,
    dry_run: bool,
    force: bool,
    trigger: &'a str,
    before_report: Option<Box<DoctorReport>>,
) -> std::pin::Pin<
    Box<dyn std::future::Future<Output = anyhow::Result<VerifiedFixOutcome>> + Send + 'a>,
> {
    Box::pin(async move {
        let risk_tier = quick_fix_risk_tier(fix_id).to_string();
        let label = crate::remediation::format_fix_label(fix_id, false);
        anyhow::ensure!(
            is_known_quick_fix(fix_id),
            "Неизвестный код быстрого исправления: {fix_id}"
        );
        let cooldown_secs = crate::remediation::cooldown_secs_of(fix_id);

        if let Some((spec, _)) = crate::remediation::lookup_fix(fix_id) {
            let is_entware = crate::platform::is_entware();
            let is_keenetic = crate::platform::is_keenetic();
            if !crate::remediation::is_applicable_for_platform(spec, is_entware, is_keenetic) {
                return Ok((
                    VerifiedFixResult {
                        ok: false,
                        fix_id: fix_id.to_string(),
                        risk_tier,
                        dry_run,
                        message: format!(
                            "Действие '{fix_id}' неприменимо на текущей платформе ({})",
                            if is_entware { "Entware" } else { "OpenWrt" }
                        ),
                        before_healthy: true,
                        after_healthy: true,
                        before_findings: 0,
                        after_findings: 0,
                        rolled_back: false,
                        cooldown_blocked: false,
                        duration_ms: 0,
                        target_resolved: false,
                        cooldown_remaining_secs: 0,
                        new_critical_findings: 0,
                        label,
                        trigger: trigger.to_string(),
                        status: "failed".to_string(),
                        preview: None,
                    },
                    before_report,
                ));
            }
            if !crate::remediation::is_applicable_for_edition(spec) {
                return Ok((
                    VerifiedFixResult {
                        ok: false,
                        fix_id: fix_id.to_string(),
                        risk_tier,
                        dry_run,
                        message: format!(
                            "Действие '{fix_id}' недоступно в текущей редакции Tachyon"
                        ),
                        before_healthy: true,
                        after_healthy: true,
                        before_findings: 0,
                        after_findings: 0,
                        rolled_back: false,
                        cooldown_blocked: false,
                        duration_ms: 0,
                        target_resolved: false,
                        cooldown_remaining_secs: 0,
                        new_critical_findings: 0,
                        label,
                        trigger: trigger.to_string(),
                        status: "failed".to_string(),
                        preview: None,
                    },
                    before_report,
                ));
            }
        }

        if dry_run {
            let report = match before_report {
                Some(r) => r,
                None => run_local_doctor_report_boxed(state, core).await,
            };
            let active_findings = report
                .findings
                .iter()
                .filter(|f| f.suppressed_by.is_none())
                .count();
            let preview = Box::pin(build_quick_fix_dry_run_preview(state, fix_id)).await;
            let changes_count = preview.changes.len();
            let impact = preview.restart_impact.clone();
            let wf = preview.writes_flash;
            return Ok((
                VerifiedFixResult {
                    ok: true,
                    fix_id: fix_id.to_string(),
                    risk_tier: risk_tier.clone(),
                    dry_run: true,
                    message: format!(
                        "Dry-Run: '{fix_id}' (риск: {risk_tier}, изменений: {changes_count}, перезапуск: {impact}, запись на flash: {wf}, текущих проблем: {active_findings})"
                    ),
                    before_healthy: report.healthy,
                    after_healthy: report.healthy,
                    before_findings: active_findings,
                    after_findings: active_findings,
                    rolled_back: false,
                    cooldown_blocked: false,
                    duration_ms: 0,
                    target_resolved: false,
                    cooldown_remaining_secs: 0,
                    new_critical_findings: 0,
                    label,
                    trigger: trigger.to_string(),
                    status: String::new(),
                    preview: Some(preview),
                },
                Some(report),
            ));
        }

        let now = unix_now_secs();
        if !force {
            let key = format!("qfix:{fix_id}");
            let (ready, rem) = {
                let mut wd = core.watchdog.lock().await;
                let rem = wd.cooldown_remaining_secs(&key, now, cooldown_secs);
                if rem > 0 {
                    (false, rem)
                } else {
                    wd.action_cooldowns.insert(key, now);
                    (true, 0)
                }
            };
            if !ready {
                let report = match before_report {
                    Some(r) => r,
                    None => run_local_doctor_report_boxed(state, core).await,
                };
                let active_findings = report
                    .findings
                    .iter()
                    .filter(|f| f.suppressed_by.is_none())
                    .count();
                return Ok((
                    VerifiedFixResult {
                        ok: false,
                        fix_id: fix_id.to_string(),
                        risk_tier,
                        dry_run: false,
                        message: format!(
                            "Действие '{fix_id}' ограничено паузой cooldown (осталось {rem} с, можно повторить принудительно)"
                        ),
                        before_healthy: report.healthy,
                        after_healthy: report.healthy,
                        before_findings: active_findings,
                        after_findings: active_findings,
                        rolled_back: false,
                        cooldown_blocked: true,
                        duration_ms: 0,
                        target_resolved: false,
                        cooldown_remaining_secs: rem,
                        new_critical_findings: 0,
                        label,
                        trigger: trigger.to_string(),
                        status: "failed".to_string(),
                        preview: None,
                    },
                    Some(report),
                ));
            }
        }

        let started = Instant::now();
        let before = match before_report {
            Some(r) => r,
            None => run_local_doctor_report_boxed(state, core).await,
        };
        let before_count = before
            .findings
            .iter()
            .filter(|f| f.suppressed_by.is_none())
            .count();
        let before_critical = before
            .findings
            .iter()
            .filter(|f| f.suppressed_by.is_none() && f.severity == "critical")
            .count();
        let base_id = fix_id
            .split_once(':')
            .map(|(head, _)| head)
            .unwrap_or(fix_id);
        let prev_flow_offloading: Option<((bool, bool), bool)> = if base_id
            == "disable_flow_offloading"
            && !crate::platform::is_entware()
            && !cfg!(windows)
        {
            Some((
                read_firewall_flow_offloading_exact(),
                crate::net_stack::fw4_flow_offload_include_path().exists(),
            ))
        } else {
            None
        };
        let prev_snapshot: Option<Box<RouterStoreData>> =
            if risk_tier == "config_change" && base_id != "disable_flow_offloading" {
                Some(clone_state_data_boxed(state).await)
            } else {
                None
            };

        let fix_res = if trigger == "auto" && base_id == "update_subscriptions" {
            Box::pin(core.refresh_auto_update_subscriptions())
                .await
                .map(|n| format!("Автообновлено подписок: {n}"))
        } else {
            apply_quick_fix_boxed(state, core, fix_id).await
        };
        let (exec_ok, mut message) = match fix_res {
            Ok(m) => (true, m),
            Err(e) => (false, format!("Ошибка выполнения '{fix_id}': {e}")),
        };

        // Restarting actions poll core health until ready; non-restarting actions wait full settle_ms.
        let settle_ms = crate::remediation::settle_ms_of(fix_id);
        if exec_ok && settle_ms > 0 {
            let restarts_core = matches!(
                base_id,
                "restart_core"
                    | "start_core"
                    | "start_tachyon_core"
                    | "rollback_core_binary"
                    | "switch_core_full"
            );
            if cfg!(test) {
                tokio::time::sleep(Duration::from_millis(settle_ms.min(20))).await;
            } else if restarts_core {
                let deadline = Instant::now() + Duration::from_millis(settle_ms);
                while Instant::now() < deadline {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    if core_health_ok_boxed(core).await {
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        break;
                    }
                }
            } else {
                tokio::time::sleep(Duration::from_millis(settle_ms)).await;
            }
        }

        let core_c = core.clone();
        poll_telemetry_and_reconcile_boxed(&core_c).await;
        let after = run_local_doctor_report_boxed(state, core).await;
        let after_count = after
            .findings
            .iter()
            .filter(|f| f.suppressed_by.is_none())
            .count();
        let after_critical = after
            .findings
            .iter()
            .filter(|f| f.suppressed_by.is_none() && f.severity == "critical")
            .count();
        let new_critical_findings = after_critical.saturating_sub(before_critical);

        let (target_prefixes, target_arg) = crate::remediation::lookup_fix(fix_id)
            .map(|(s, a)| (s.resolves_prefixes, a))
            .unwrap_or((&[], None));
        let (had_target_finding, target_resolved) =
            if target_prefixes.is_empty() && target_arg.is_none() {
                (false, exec_ok && after_count <= before_count)
            } else {
                let before_t =
                    count_target_findings(&before.findings, fix_id, target_prefixes, target_arg);
                let after_t =
                    count_target_findings(&after.findings, fix_id, target_prefixes, target_arg);
                (before_t > 0, before_t == 0 || after_t < before_t)
            };

        let preserve_bypass_on_ok = exec_ok
            && matches!(
                base_id,
                "restore_native_internet"
                    | "enable_safe_bypass"
                    | "flush_nftables"
                    | "rollback_known_good"
                    | "restore_lkg"
            );
        let mut rolled_back = false;
        let regressed = !exec_ok
            || new_critical_findings > 0
            || (before.healthy && !after.healthy)
            || (after_count > before_count && !target_resolved);
        if let Some(((orig_sw, orig_hw), had_guard_before)) = prev_flow_offloading
            && regressed
        {
            let guard_path = crate::net_stack::fw4_flow_offload_include_path();
            let uci_changed = read_firewall_flow_offloading_exact() != (orig_sw, orig_hw);
            let guard_removed = had_guard_before && !guard_path.exists();
            if uci_changed || guard_removed {
                let mut restored = true;
                if uci_changed {
                    restored &= restore_firewall_flow_offloading(orig_sw, orig_hw).await;
                }
                if guard_removed {
                    let store_snapshot = clone_state_data_boxed(state).await;
                    qf_sync_flow_offload(&store_snapshot).await;
                    restored &= guard_path.exists();
                }
                if restored {
                    rolled_back = true;
                    message = format!(
                        "{message}. Обнаружено ухудшение состояния ({before_count} -> {after_count} проблем); исходные параметры Flow Offloading (sw={orig_sw}, hw={orig_hw}) восстановлены."
                    );
                }
            }
        } else if let Some(prev) = prev_snapshot
            && !preserve_bypass_on_ok
            && regressed
        {
            let cur_snapshot = clone_state_data_boxed(state).await;
            if store_data_changed(&prev, &cur_snapshot)
                && rollback_snapshot_pinned(state, core, prev).await
            {
                rolled_back = true;
                message = format!(
                    "{message}. Обнаружено ухудшение состояния ({before_count} -> {after_count} проблем); выполнен автоматический откат конфигурации."
                );
            }
        }

        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let (status, final_ok, outcome) = if rolled_back {
            ("rolled_back", false, "rolled_back")
        } else if !exec_ok {
            ("failed", false, "failed")
        } else if had_target_finding && !target_resolved {
            ("unresolved", false, "unresolved")
        } else {
            ("resolved", true, "verified_ok")
        };
        let subsystem = before
            .findings
            .iter()
            .find(|f| f.suppressed_by.is_none())
            .map(|f| f.subsystem.clone())
            .unwrap_or_else(|| "system".to_string());
        let root_cause_str = before
            .root_causes
            .first()
            .cloned()
            .unwrap_or_else(|| before.summary.clone());
        let before_healthy = before.healthy;
        let after_healthy = after.healthy;
        drop(before);
        let next_report = if rolled_back { None } else { Some(after) };
        record_quick_fix_incident_boxed(
            state,
            fix_id,
            trigger,
            &message,
            before_healthy,
            after_healthy,
            before_count,
            after_count,
            rolled_back,
            outcome,
            final_ok,
            duration_ms,
            subsystem,
            root_cause_str,
        )
        .await;

        Ok((
            VerifiedFixResult {
                ok: final_ok,
                fix_id: fix_id.to_string(),
                risk_tier,
                dry_run: false,
                message,
                before_healthy,
                after_healthy,
                before_findings: before_count,
                after_findings: after_count,
                rolled_back,
                cooldown_blocked: false,
                duration_ms,
                target_resolved,
                cooldown_remaining_secs: 0,
                new_critical_findings,
                label,
                trigger: trigger.to_string(),
                status: status.to_string(),
                preview: None,
            },
            next_report,
        ))
    })
}

#[cfg(test)]
mod reset_outbound_tests {
    use super::*;

    #[test]
    fn select_reset_outbound_candidate_prefers_active_failing_tag() {
        let live = vec![
            crate::store::OutboundHealthEntry {
                tag: "unused_dead".to_string(),
                dial_fail: 99,
                ..Default::default()
            },
            crate::store::OutboundHealthEntry {
                tag: "active_ok".to_string(),
                dial_fail: 0,
                ..Default::default()
            },
            crate::store::OutboundHealthEntry {
                tag: "active_fail".to_string(),
                dial_fail: 3,
                ..Default::default()
            },
        ];
        let active = vec!["active_ok".to_string(), "active_fail".to_string()];
        assert_eq!(
            select_reset_outbound_candidate(&live, &active).as_deref(),
            Some("active_fail")
        );
        assert_eq!(
            select_reset_outbound_candidate(&live[..2], &["active_ok".to_string()]).as_deref(),
            Some("active_ok")
        );
        assert!(select_reset_outbound_candidate(&live, &[]).is_none());
    }
}
