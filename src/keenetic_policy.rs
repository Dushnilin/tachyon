//! Only NDM decides which policy belongs to a connection. RCI supplies names,
//! marks and access restrictions, never a second IP/MAC membership database.
use crate::platform::{self, FirewallKind, PlatformKind};
use crate::platform_keenetic::{self as rci, KeeneticHostEntry, Policy, RciError};
use crate::store::{GlobalSettings, RouterStoreData};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;
use tokio::sync::Mutex;

pub fn default_mode() -> String {
    "all".into()
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scope {
    pub bindings: BTreeMap<String, u32>,
    // Keep an applied, temporarily unmarked ID distinct from a new selection.
    // It must never produce a rule matching mark zero.
    pub inactive: BTreeSet<String>,
    pub denied: BTreeSet<String>,
}

impl Scope {
    // A diagnostic refresh may have observed a change since the last apply.
    fn matches_catalog(&self, catalog: &[Policy]) -> bool {
        let known = |id: &String, mark| catalog.iter().any(|p| p.id == *id && p.mark == mark);
        self.bindings.iter().all(|(id, mark)| known(id, *mark))
            && self.inactive.iter().all(|id| known(id, 0))
    }
}

impl GlobalSettings {
    pub(crate) fn keenetic_ru(&self) -> bool {
        self.lang
            .trim()
            .split(['-', '_'])
            .next()
            .is_some_and(|lang| lang.eq_ignore_ascii_case("ru"))
    }

    pub(crate) fn policy_text(&self, ru: &'static str, en: &'static str) -> &'static str {
        if self.keenetic_ru() { ru } else { en }
    }

    fn rci_error(&self, err: RciError) -> anyhow::Error {
        anyhow::anyhow!(err.message(self.keenetic_ru()))
    }

    pub fn selected_policies(&self) -> bool {
        self.keenetic_policy_mode == "selected"
    }
}

pub fn validate(store: &RouterStoreData) -> Result<()> {
    if store.settings.keenetic_policy_mode == "all" {
        return Ok(());
    }
    validate_for(
        store,
        platform::detect_platform(),
        platform::firewall_kind(),
    )
}

// Check the effective listeners, including both legacy and v1 overlays.
// Redirecting only selected DNS clients requires the firmware to keep :53.
pub fn validate_listeners(s: &GlobalSettings, config: &Value, ipv6_active: bool) -> Result<()> {
    if !s.selected_policies() && !platform::is_keenetic() {
        return Ok(());
    }
    validate_keenetic_listeners(s, config, ipv6_active)
}

fn validate_keenetic_listeners(
    s: &GlobalSettings,
    config: &Value,
    ipv6_active: bool,
) -> Result<()> {
    let selected = s.selected_policies();
    if !selected
        && (s.proxy_mode != "tproxy" || s.entware_dns_mode.trim().eq_ignore_ascii_case("override"))
    {
        return Ok(());
    }
    let overlay;
    let effective = if s.core_overlay_path.trim().is_empty() {
        config
    } else {
        overlay = crate::yaml_codec::compile_legacy_ir_to_tachyon_v1_with_overlay(
            config,
            &s.core_overlay_path,
        )
        .map_err(|_| {
            anyhow::anyhow!(s.policy_text(
                "Не удалось проверить адреса и порты DNS в файле переопределений ядра.",
                "Cannot verify DNS listeners in the core overlay"
            ))
        })?;
        &overlay
    };
    let (addr, expected) =
        crate::config_gen::resolve_dns_inbound_bind(PlatformKind::KeeneticEntware, s, ipv6_active);
    let endpoint = if addr == "::" {
        format!("[::]:{expected}")
    } else {
        format!("{addr}:{expected}")
    };
    let listeners = effective
        .get("listeners")
        .or_else(|| effective.get("inbounds"))
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    fn listen(v: &Value) -> &str {
        v.get("listen").and_then(Value::as_str).unwrap_or_default()
    }
    let mut dns = None;
    for inbound in listeners {
        let port = crate::yaml_codec::extract_inbound_port(inbound);
        ensure!(
            !selected || (port != Some(53) && !listen(inbound).ends_with(":53")),
            s.policy_text(
                "Оставьте порт 53 свободным для DNS Keenetic.",
                "Keenetic policies require port 53 to remain available for the firmware"
            )
        );
        if crate::yaml_codec::extract_inbound_tag(inbound) == "dns-in" {
            ensure!(
                dns.is_none() && (!selected || (port == Some(expected)
                    && (listen(inbound) == addr || listen(inbound) == endpoint))),
                s.policy_text("Адрес или порт DNS в конфигурации ядра не соответствует перенаправлению на Keenetic.", "Keenetic DNS listener does not match the configured redirect")
            );
            dns = Some(inbound);
        }
    }
    let Some(dns) = dns else {
        ensure!(
            !selected || s.dont_touch_dhcp,
            s.policy_text(
                "В конфигурации ядра отсутствует входящее подключение dns-in для перенаправления DNS.",
                "Missing Keenetic DNS redirect listener"
            )
        );
        return Ok(());
    };
    let Some(port) = crate::yaml_codec::extract_inbound_port(dns) else {
        return Ok(());
    };
    let overlaps = |other: &str| bind_addresses_overlap(listen(dns), other);
    // The panel tries [::] first for 0.0.0.0 on dual-stack hosts. Reserve
    // that bind even if a particular start could fall back to IPv4.
    let panel = s.listen_port == port
        && (overlaps(&s.listen_addr) || crate::api::panel_prefers_dual_stack(&s.listen_addr));
    let api = crate::yaml_codec::extract_clash_api(effective).is_some_and(|(api, _)| {
        api.rsplit_once(':')
            .is_some_and(|(_, p)| p.parse() == Ok(port))
            && overlaps(api)
    });
    let other = listeners.iter().any(|inbound| {
        crate::yaml_codec::extract_inbound_tag(inbound) != "dns-in"
            && crate::yaml_codec::extract_inbound_port(inbound) == Some(port)
            && overlaps(listen(inbound))
    });
    ensure!(
        !(panel || api || other),
        "{} {port}.",
        s.policy_text(
            "Выберите другой порт DNS. Панель или другое входящее подключение уже использует порт",
            "Choose a different DNS port. The panel or another listener already uses port"
        )
    );
    Ok(())
}

// The core's unspecified IPv6 socket accepts both families. A concrete
// IPv6 address can coexist with an IPv4-only redirect on the same port.
fn bind_addresses_overlap(a: &str, b: &str) -> bool {
    use std::net::{IpAddr, Ipv6Addr, SocketAddr};
    fn host(s: &str) -> Option<IpAddr> {
        s.parse::<SocketAddr>()
            .map(|v| v.ip())
            .or_else(|_| s.trim_matches(['[', ']']).parse::<IpAddr>())
            .ok()
            .map(|ip| ip.to_canonical())
    }
    let (Some(a), Some(b)) = (host(a), host(b)) else {
        return true;
    };
    a == b
        || a == Ipv6Addr::UNSPECIFIED
        || b == Ipv6Addr::UNSPECIFIED
        || (a.is_ipv4() && b.is_ipv4() && (a.is_unspecified() || b.is_unspecified()))
}

fn validate_for(store: &RouterStoreData, platform: PlatformKind, fw: FirewallKind) -> Result<()> {
    let s = &store.settings;
    ensure!(
        s.selected_policies(),
        s.policy_text(
            "Для keenetic_policy_mode укажите all или selected.",
            "keenetic_policy_mode must be all or selected"
        )
    );
    ensure!(
        platform.is_keenetic() && fw == FirewallKind::Iptables && s.proxy_mode == "tproxy",
        s.policy_text(
            "Для выбора политик нужен Keenetic с Entware, iptables и TProxy.",
            "Selected policies require Keenetic Entware with iptables and TProxy"
        )
    );
    ensure!(
        matches!(s.routing_strategy.as_str(), "split" | "full_tunnel"),
        s.policy_text(
            "Для политик Keenetic выберите стратегию split или full_tunnel.",
            "Unsupported routing strategy for Keenetic policies"
        )
    );
    ensure!(
        s.entware_dns_mode.eq_ignore_ascii_case("redirect")
            && crate::config_gen::resolve_dns_inbound_bind(platform, s, false).1 != 53,
        s.policy_text("Выберите режим DNS redirect и порт, отличный от 53. Порт 53 нужен прошивке Keenetic.", "Selected policies require Entware DNS redirect on a port other than 53 (or disable DNS interception and keep port 53 free)")
    );
    let managed = crate::net_stack::collect_managed_lan_ifaces(store);
    ensure!(
        !s.source_network_interfaces.is_empty()
            && s.source_network_interfaces.iter().all(|i| {
                managed.contains(i)
                    && !i.ends_with('+')
                    && crate::net_stack::sanitize_iface_name(i).is_some()
            }),
        s.policy_text(
            "Явно укажите интерфейсы локальной сети для политик Keenetic.",
            "Select explicit LAN interfaces for Keenetic policies"
        )
    );
    let ids = &s.keenetic_policy_ids;
    ensure!(
        !ids.is_empty()
            && ids.len() <= 256
            && ids.iter().all(|id| rci::valid_policy_id(id))
            && ids.iter().collect::<BTreeSet<_>>().len() == ids.len(),
        s.policy_text("Выберите хотя бы одну политику Keenetic. Проверьте идентификаторы и удалите дубликаты.", "Select one or more distinct Keenetic policies")
    );
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VerifiedRules {
    pub fingerprint: [u8; 32],
    pub ipv6_active: bool,
}

#[derive(Default)]
struct Discovery {
    catalog: Vec<Policy>,
    denied: BTreeSet<String>,
    conflicts: BTreeSet<String>,
    error: Option<RciError>,
    ready: bool,
    applied: Option<Scope>,
    applied_rules: Option<VerifiedRules>,
    last_failure: bool,
}
static DISCOVERY: LazyLock<Mutex<Discovery>> = LazyLock::new(|| Mutex::new(Discovery::default()));

fn disabled_path() -> std::path::PathBuf {
    platform::paths().data_dir.join("keenetic-removed.json")
}

// Retain observed deletions across a reboot. To re-use such an ID the user
// must first save a selection without it (or return to all).
fn removed() -> Result<BTreeSet<String>> {
    match std::fs::read(disabled_path()) {
        Ok(raw) => Ok(serde_json::from_slice(&raw)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(BTreeSet::new()),
        Err(e) => Err(e.into()),
    }
}

fn remember_removed(
    s: &GlobalSettings,
    catalog: &[Policy],
    applied: bool,
) -> Result<BTreeSet<String>> {
    let mut ids = removed()?;
    let prev = ids.clone();
    if applied {
        ids.retain(|id| s.selected_policies() && s.keenetic_policy_ids.contains(id));
    } else if s.selected_policies() {
        ids.extend(
            s.keenetic_policy_ids
                .iter()
                .filter(|id| !catalog.iter().any(|p| &p.id == *id))
                .cloned(),
        );
    }
    if ids != prev {
        crate::crypto_gen::write_bytes_with_mode_if_changed(
            disabled_path(),
            &serde_json::to_vec(&ids)?,
            0o600,
        )?;
    }
    Ok(ids)
}

fn resolve(
    s: &GlobalSettings,
    catalog: &[Policy],
    removed: &BTreeSet<String>,
    denied: &BTreeSet<String>,
) -> Scope {
    let mut scope = Scope {
        denied: denied.clone(),
        ..Default::default()
    };
    for p in catalog {
        if !s.keenetic_policy_ids.contains(&p.id) || removed.contains(&p.id) {
            continue;
        }
        if p.mark == 0 {
            scope.inactive.insert(p.id.clone());
        } else {
            scope.bindings.insert(p.id.clone(), p.mark);
        }
    }
    scope
}

fn is_excluded(s: &GlobalSettings, h: &KeeneticHostEntry) -> bool {
    let mac = crate::store::normalize_lladdr(&h.mac);
    s.excluded_ips.iter().any(|e| {
        (!h.ip.is_empty() && (e == &h.ip || crate::store::ip_in_cidr(&h.ip, e)))
            || (mac.is_some() && crate::store::normalize_lladdr(e) == mac)
    })
}

impl Discovery {
    async fn refresh(&mut self, s: &GlobalSettings, manual: bool) -> Result<(), RciError> {
        let catalog = rci::policies(manual).await?;
        let hosts = rci::policy_hosts().await?;
        self.conflicts = hosts
            .iter()
            .filter(|h| !h.policy.is_empty() && is_excluded(s, h))
            .map(|h| h.policy.clone())
            .collect();
        self.denied = hosts
            .into_iter()
            .filter(|h| h.denied)
            .map(|h| h.mac)
            .collect();
        self.catalog = catalog;
        self.ready = true;
        Ok(())
    }
}

pub async fn diagnostics(s: &GlobalSettings, manual: bool) -> Value {
    if !platform::is_keenetic() {
        return json!({"status":"unsupported","policies":[]});
    }
    let mut d = DISCOVERY.lock().await;
    d.error = d.refresh(s, manual).await.err();
    let removed = if d.error.is_none() {
        remember_removed(s, &d.catalog, false)
    } else {
        removed()
    };
    let status = if removed.is_err() {
        json!("state_error")
    } else if let Some(err) = d.error {
        json!(err)
    } else {
        json!("ok")
    };
    json!({"status":status,"policies":d.catalog,"stale":d.error.is_some() && d.ready,
        "removed":removed.unwrap_or_default(),"excluded":d.conflicts,
        "selected":s.keenetic_policy_ids,"applied":d.applied.as_ref().map(|a|&a.bindings),"apply_failed":d.last_failure})
}

pub async fn preflight(store: &RouterStoreData) -> Result<Scope> {
    validate(store)?;
    let s = &store.settings;
    if !s.selected_policies() {
        return Ok(Scope::default());
    }
    let mut d = DISCOVERY.lock().await;
    d.error = d.refresh(s, false).await.err();
    if let Some(err) = d.error {
        return Err(s.rci_error(err));
    }
    let scope = resolve(s, &d.catalog, &removed()?, &d.denied);
    ensure!(
        scope.bindings.len() == s.keenetic_policy_ids.len(),
        s.policy_text("Политика отсутствует, удалена или не имеет метки. Обновите список и сохраните настройки без неё.",
        "Unknown, removed or inactive Keenetic policy. Refresh the list and save without it.")
    );
    drop(d);
    crate::net_stack_iptables::validate_policy_kernel(store).await?;
    Ok(scope)
}

pub async fn plan(
    store: &RouterStoreData,
    report: &mut crate::transaction::ConfigPlanReport,
) -> Option<Scope> {
    if !store.settings.selected_policies() || !report.valid {
        return None;
    }
    match preflight(store).await {
        Ok(scope) => {
            report.summary["keenetic_policy_marks"] = json!(scope.bindings);
            Some(scope)
        }
        Err(e) => {
            report.valid = false;
            report.errors.push(e.to_string());
            None
        }
    }
}

// A new selection cannot be inferred from a partial, previously applied one.
fn cached_scope(s: &GlobalSettings, scope: &Scope, disabled: &BTreeSet<String>) -> Option<Scope> {
    let mut scope = scope.clone();
    let keep = |id: &String| s.keenetic_policy_ids.contains(id) && !disabled.contains(id);
    scope.bindings.retain(|id, _| keep(id));
    scope.inactive.retain(keep);
    s.keenetic_policy_ids
        .iter()
        .all(|id| {
            disabled.contains(id) || scope.bindings.contains_key(id) || scope.inactive.contains(id)
        })
        .then_some(scope)
}

// Guard placement must not depend on the very kernel check that failed.
// Only an unresolved cold start can require the bridge-wide fallback.
fn known_guard_scope(
    s: &GlobalSettings,
    d: &Discovery,
    disabled: &BTreeSet<String>,
) -> Option<Scope> {
    // A previous diagnostic read may predate a new selection. Missing IDs
    // only count as known after a successful refresh recorded their removal.
    let catalog_covers_selection = d.ready
        && s.keenetic_policy_ids
            .iter()
            .all(|id| disabled.contains(id) || d.catalog.iter().any(|p| &p.id == id));
    if catalog_covers_selection && d.error.is_none() {
        return Some(resolve(s, &d.catalog, disabled, &d.denied));
    }
    s.keenetic_scope
        .as_ref()
        .or(d.applied.as_ref())
        .and_then(|scope| cached_scope(s, scope, disabled))
        .filter(|scope| !d.ready || scope.matches_catalog(&d.catalog))
        .or_else(|| catalog_covers_selection.then(|| resolve(s, &d.catalog, disabled, &d.denied)))
}

pub async fn guard_scope(s: &GlobalSettings) -> Option<Scope> {
    let d = DISCOVERY.lock().await;
    known_guard_scope(s, &d, &removed().unwrap_or_default())
}

// Never restore a removed ID or an old assignment of a recycled mark. A
// rollback cannot undo a new firmware access restriction either.
pub async fn rollback_scope() -> Option<Scope> {
    let d = DISCOVERY.lock().await;
    let prev = d.applied.as_ref()?;
    let disabled = removed().ok()?;
    if d.error.is_some()
        || !prev.matches_catalog(&d.catalog)
        || prev
            .bindings
            .keys()
            .chain(&prev.inactive)
            .any(|id| disabled.contains(id))
    {
        return None;
    }
    Some(Scope {
        denied: d.denied.clone(),
        ..prev.clone()
    })
}

// Recovery differs from saving: a deleted ID disables only that binding. An
// unreadable API may reuse *applied* marks, subject to a fresh kernel check.
pub async fn runtime(s: &GlobalSettings) -> Result<(Scope, bool)> {
    let mut d = DISCOVERY.lock().await;
    d.error = d.refresh(s, false).await.err();
    if let Some(err) = d.error {
        let mut scope = cached_scope(
            s,
            d.applied.as_ref().ok_or_else(|| s.rci_error(err))?,
            &removed()?,
        )
        .filter(|scope| scope.matches_catalog(&d.catalog))
        .ok_or_else(|| s.rci_error(err))?;
        scope.denied.clone_from(&d.denied);
        return Ok((scope, true));
    }
    let disabled = remember_removed(s, &d.catalog, false)?;
    Ok((resolve(s, &d.catalog, &disabled, &d.denied), false))
}

pub async fn applied(s: &GlobalSettings, rules: Option<VerifiedRules>) -> Result<()> {
    let mut d = DISCOVERY.lock().await;
    if s.selected_policies() {
        remember_removed(s, &[], true)?;
        d.applied = s.keenetic_scope.clone();
    } else {
        d.applied = None;
        // A damaged deletion record must not prevent recovery via "all".
        if let Err(e) = std::fs::remove_file(disabled_path())
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("[tachyon] Cannot clear removed Keenetic policies: {e}");
        }
    }
    d.applied_rules = rules;
    d.last_failure = false;
    Ok(())
}

pub async fn applied_ipv6() -> Option<bool> {
    DISCOVERY.lock().await.applied_rules.map(|r| r.ipv6_active)
}

pub async fn apply_failed() {
    // Keep the last verified IPv6 mode for diagnostics, but force a fresh apply.
    DISCOVERY.lock().await.last_failure = true;
}

pub async fn applied_rules(scope: &Scope) -> Option<VerifiedRules> {
    let d = DISCOVERY.lock().await;
    if !d.last_failure && d.applied.as_ref() == Some(scope) {
        d.applied_rules
    } else {
        None
    }
}

pub async fn current() -> Option<Scope> {
    DISCOVERY.lock().await.applied.clone()
}

// =====================================================================
// `source_policies`: per-section Keenetic policy → MAC membership scope.
// Complements the global mark-based interception gate above (these two
// features address different layers and are independent).
// =====================================================================

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PolicyCacheEntry {
    pub id: String,
    pub description: String,
    pub macs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PolicySnapshot {
    pub version: u32,
    pub updated_at: i64,
    pub policies: Vec<PolicyCacheEntry>,
}

impl Default for PolicySnapshot {
    fn default() -> Self {
        Self {
            version: 1,
            updated_at: 0,
            policies: Vec::new(),
        }
    }
}

impl PolicySnapshot {
    pub fn from_rci(policies: &[rci::Policy], hosts: &[rci::KeeneticHostEntry]) -> Self {
        let mut buckets: BTreeMap<String, PolicyCacheEntry> = BTreeMap::new();
        for policy in policies {
            buckets
                .entry(policy.id.clone())
                .or_insert_with(|| PolicyCacheEntry {
                    id: policy.id.clone(),
                    description: policy.description.clone(),
                    macs: Vec::new(),
                });
        }
        for host in hosts {
            let policy_id = host.policy.trim();
            if policy_id.is_empty() || host.denied {
                continue;
            }
            let Some(mac) = crate::store::normalize_lladdr(&host.mac) else {
                continue;
            };
            if let Some(entry) = buckets.get_mut(policy_id)
                && !entry.macs.contains(&mac)
            {
                entry.macs.push(mac);
            }
        }
        let mut policies: Vec<PolicyCacheEntry> = buckets.into_values().collect();
        for entry in &mut policies {
            entry.macs.sort();
        }
        policies.sort_by(|a, b| a.id.cmp(&b.id));
        Self {
            version: 1,
            updated_at: crate::store::unix_now_secs(),
            policies,
        }
    }

    pub fn find(&self, token: &str) -> Option<&PolicyCacheEntry> {
        let token = token.trim();
        if token.is_empty() {
            return None;
        }
        let by_id = token
            .get(..6)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("policy"));
        self.policies.iter().find(|policy| {
            if by_id {
                policy.id.eq_ignore_ascii_case(token)
            } else {
                policy.description.eq_ignore_ascii_case(token)
            }
        })
    }

    pub fn fingerprint(&self) -> String {
        let mut entries: Vec<&PolicyCacheEntry> = self.policies.iter().collect();
        entries.sort_by(|a, b| a.id.cmp(&b.id));
        let mut parts = Vec::with_capacity(entries.len());
        for entry in entries {
            let mut macs: Vec<&str> = entry.macs.iter().map(String::as_str).collect();
            macs.sort_unstable();
            parts.push(format!("{}:{}", entry.id, macs.join(",")));
        }
        parts.join("|")
    }
}

pub fn cache_path_for_store_path(store_path: &std::path::Path) -> std::path::PathBuf {
    match store_path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join("keenetic-policy-macs.json"),
        _ => crate::platform::paths()
            .data_dir
            .join("keenetic-policy-macs.json"),
    }
}

pub fn load_cache(path: &std::path::Path) -> PolicySnapshot {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return PolicySnapshot::default();
    };
    let mut snapshot: PolicySnapshot = serde_json::from_str(&raw).unwrap_or_default();
    if snapshot.version == 0 {
        snapshot.version = 1;
    }
    snapshot
}

pub fn save_cache(path: &std::path::Path, snapshot: &mut PolicySnapshot) -> anyhow::Result<bool> {
    if snapshot.version == 0 {
        snapshot.version = 1;
    }
    crate::crypto_gen::write_json_if_changed(path, snapshot)
}

pub struct PolicyResolution {
    pub macs: Vec<String>,
    pub unresolved: Vec<String>,
}

pub fn resolve_tokens(tokens: &[String], snapshot: &PolicySnapshot) -> PolicyResolution {
    let mut macs: Vec<String> = Vec::new();
    let mut unresolved: Vec<String> = Vec::new();
    for raw in tokens {
        let token = raw.trim();
        if token.is_empty() {
            continue;
        }
        match snapshot.find(token) {
            Some(entry) => {
                for mac in &entry.macs {
                    if !macs.contains(mac) {
                        macs.push(mac.clone());
                    }
                }
            }
            None => {
                if !unresolved.iter().any(|u| u == token) {
                    unresolved.push(token.to_string());
                }
            }
        }
    }
    PolicyResolution { macs, unresolved }
}

pub fn apply_snapshot(store: &mut RouterStoreData, snapshot: &PolicySnapshot) {
    for section in &mut store.sections {
        let resolution = resolve_tokens(&section.source_policies, snapshot);
        section.resolved_policy_macs = resolution.macs;
        section.unresolved_source_policies = resolution.unresolved;
    }
    for condition in &mut store.conditions {
        let resolution = resolve_tokens(&condition.source_policies, snapshot);
        condition.resolved_policy_macs = resolution.macs;
        condition.unresolved_source_policies = resolution.unresolved;
    }
}

pub fn apply_cached(store: &mut RouterStoreData, store_path: &std::path::Path) {
    let snapshot = load_cache(&cache_path_for_store_path(store_path));
    apply_snapshot(store, &snapshot);
}

pub async fn refresh_from_rci() -> Result<PolicySnapshot, rci::RciError> {
    let policies = rci::policies(false).await?;
    let hosts = rci::policy_hosts().await?;
    Ok(PolicySnapshot::from_rci(&policies, &hosts))
}

pub fn snapshot_to_payload(
    snapshot: &PolicySnapshot,
    token_ok: bool,
    cached: bool,
    error: Option<&str>,
) -> Value {
    let policies: Vec<Value> = snapshot
        .policies
        .iter()
        .map(|policy| {
            json!({
                "id": policy.id,
                "description": policy.description,
                "macs": policy.macs,
                "host_count": policy.macs.len(),
            })
        })
        .collect();
    json!({
        "ok": token_ok,
        "token_ok": token_ok,
        "error": error,
        "cached": cached,
        "updated_at": snapshot.updated_at,
        "policies": policies,
    })
}

pub async fn build_keenetic_policies_payload(cache_path: &std::path::Path) -> Value {
    if !crate::platform::is_keenetic() {
        return snapshot_to_payload(
            &PolicySnapshot::default(),
            false,
            true,
            Some("not_keenetic"),
        );
    }
    match refresh_from_rci().await {
        Ok(snapshot) => {
            let mut cache = snapshot.clone();
            if load_cache(cache_path).fingerprint() != snapshot.fingerprint() {
                let _ = save_cache(cache_path, &mut cache);
            }
            snapshot_to_payload(&snapshot, true, false, None)
        }
        Err(error) => {
            let cached = load_cache(cache_path);
            snapshot_to_payload(&cached, false, true, Some(error.as_code()))
        }
    }
}

fn join_sorted(values: &[String]) -> String {
    let mut sorted: Vec<&str> = values.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    sorted.join(",")
}

fn store_policy_fingerprint(store: &RouterStoreData) -> String {
    let mut parts: Vec<String> = Vec::new();
    for section in &store.sections {
        parts.push(format!(
            "s:{}:{}|{}|{}",
            section.id,
            join_sorted(&section.source_policies),
            join_sorted(&section.resolved_policy_macs),
            join_sorted(&section.unresolved_source_policies),
        ));
    }
    for condition in &store.conditions {
        parts.push(format!(
            "c:{}:{}|{}|{}",
            condition.id,
            join_sorted(&condition.source_policies),
            join_sorted(&condition.resolved_policy_macs),
            join_sorted(&condition.unresolved_source_policies),
        ));
    }
    parts.join("||")
}

pub async fn refresh_and_apply(state: &crate::store::AppState) -> anyhow::Result<bool> {
    let snapshot = refresh_from_rci().await?;
    let cache_path = cache_path_for_store_path(&state.path);
    if load_cache(&cache_path).fingerprint() != snapshot.fingerprint() {
        let mut cache = snapshot.clone();
        save_cache(&cache_path, &mut cache)?;
    }
    let mut data = state.data.write().await;
    let before = store_policy_fingerprint(&data);
    apply_snapshot(&mut data, &snapshot);
    let after = store_policy_fingerprint(&data);
    Ok(before != after)
}

/// Soft warnings when `source_policies` are configured but MAC scope cannot be
/// applied because `proxy_mode` is not `tproxy`.
pub(crate) fn source_policies_scope_warnings(store: &RouterStoreData) -> Vec<String> {
    if store
        .settings
        .proxy_mode
        .trim()
        .eq_ignore_ascii_case("tproxy")
    {
        return Vec::new();
    }
    let ru = store.settings.keenetic_ru();
    let mode = store.settings.proxy_mode.trim();
    let mut warnings = Vec::new();
    for sec in store
        .sections
        .iter()
        .filter(|s| s.enabled && !s.source_policies.is_empty())
    {
        warnings.push(if ru {
            format!("Секция '{}': для политик Keenetic требуется proxy_mode=tproxy (сейчас: {}). Фильтрация устройств отключена.", sec.id, mode)
        } else {
            format!("Section '{}': Keenetic policies require proxy_mode=tproxy (current: {}). Device filtering is disabled.", sec.id, mode)
        });
    }
    for cond in store
        .conditions
        .iter()
        .filter(|c| c.enabled && !c.source_policies.is_empty())
    {
        warnings.push(if ru {
            format!("Условие '{}': для политик Keenetic требуется proxy_mode=tproxy (сейчас: {}). Фильтрация устройств отключена.", cond.id, mode)
        } else {
            format!("Condition '{}': Keenetic policies require proxy_mode=tproxy (current: {}). Device filtering is disabled.", cond.id, mode)
        });
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;
    fn candidate() -> RouterStoreData {
        let mut d = RouterStoreData::factory_defaults();
        d.settings.keenetic_policy_mode = "selected".into();
        d.settings.proxy_mode = "tproxy".into();
        d.settings.source_network_interfaces = vec!["br0".into()];
        d.settings.keenetic_policy_ids = vec!["Policy2".into()];
        d
    }
    #[test]
    fn old_yaml_defaults_to_all_and_roundtrips_ids_without_runtime_data() {
        let mut d = candidate();
        let mut old = json!(d.settings);
        for k in ["keenetic_policy_ids", "keenetic_policy_mode"] {
            old.as_object_mut().unwrap().remove(k);
        }
        let settings: GlobalSettings = serde_json::from_value(old).unwrap();
        assert_eq!(settings.keenetic_policy_mode, "all");
        assert!(settings.keenetic_policy_ids.is_empty());
        d.settings.keenetic_scope = Some(Scope {
            bindings: BTreeMap::from([("Policy2".into(), 0xffffaaa)]),
            ..Default::default()
        });
        let yaml = crate::yaml_codec::to_yaml_string(&Value::Object(
            crate::store::build_unified_tachyon_yaml_map(&d),
        ));
        assert!(!yaml.contains("keenetic_scope"));
        assert!(!yaml.contains("268434090"));
        let doc = crate::yaml_codec::parse_yaml(&yaml).unwrap();
        let s: GlobalSettings = serde_json::from_value(doc["router"]["settings"].clone()).unwrap();
        assert!(s.selected_policies() && s.keenetic_scope.is_none());
        assert_eq!(s.keenetic_policy_ids, ["Policy2"]);
        let map = d.to_json_sections(None);
        let mut copy = RouterStoreData::factory_defaults();
        copy.import_from_json_sections(map.as_object().unwrap());
        assert!(copy.settings.selected_policies());
        assert_eq!(copy.settings.keenetic_policy_ids, ["Policy2"]);
    }
    #[test]
    fn selected_requires_keenetic_iptables_explicit_lan_valid_ids_and_free_port_53() {
        let mut d = candidate();
        let valid = |store: &RouterStoreData| {
            validate_for(store, PlatformKind::KeeneticEntware, FirewallKind::Iptables).is_ok()
        };
        assert!(valid(&d));
        assert!(validate_for(&d, PlatformKind::OpenWrt, FirewallKind::Iptables).is_err());
        assert!(validate_for(&d, PlatformKind::KeeneticEntware, FirewallKind::Nftables).is_err());
        for v in ["tun", "ebpf", "socks"] {
            d.settings.proxy_mode = v.into();
            assert!(!valid(&d));
        }
        d.settings.proxy_mode = "tproxy".into();
        d.settings.entware_dns_mode = "override".into();
        assert!(!valid(&d));
        d.settings.entware_dns_mode = "redirect".into();
        d.settings.entware_dns_port = 53;
        assert!(!valid(&d));
        d.settings.dont_touch_dhcp = true;
        assert!(!valid(&d));
        d.settings.entware_dns_port = 1053;
        assert!(valid(&d));
        for ids in [
            vec![],
            vec!["Policy2", "Policy2"],
            vec!["Policy1 -j RETURN"],
        ] {
            d.settings.keenetic_policy_ids = ids.into_iter().map(String::from).collect();
            assert!(!valid(&d));
        }
        d.settings.keenetic_policy_ids = vec!["Policy1".into(), "Policy2".into()];
        assert!(valid(&d));
        d.settings.source_network_interfaces.clear();
        assert!(!valid(&d));
        d.settings.keenetic_policy_mode = "all".into();
        assert!(validate(&d).is_ok());
    }
    #[test]
    fn dns_redirect_port_must_be_free_only_when_bound() {
        let mut s = candidate().settings;
        s.listen_port = 1680;
        for port in [1602, 1603, 1604, 1680, 9090, 1153] {
            s.entware_dns_port = port;
            let dns = json!({"tag":"dns-in","listen":"0.0.0.0","listen_port":port});
            let cfg = json!({
                "inbounds":[
                    {"tag":"tproxy-in","listen":"::","listen_port":1602},
                    dns,
                    {"tag":"source-dns-in","listen":"0.0.0.0","listen_port":1603},
                    {"tag":"excluded-dns-in","listen":"0.0.0.0","listen_port":1604}
                ],
                "experimental":{"clash_api":{"external_controller":"127.0.0.1:9090"}}
            });
            assert_eq!(validate_listeners(&s, &cfg, false).is_ok(), port == 1153);
            let single = json!({"inbounds":[dns]});
            assert_eq!(validate_listeners(&s, &single, false).is_ok(), port != 1680);
        }
        s.dont_touch_dhcp = true;
        s.entware_dns_port = 1680;
        assert!(validate_listeners(&s, &json!({"listeners":[]}), false).is_ok());
        let dual = json!({"listeners":[{"id":"dns-in","listen":"[::]:1680"}]});
        assert!(validate_listeners(&s, &dual, true).is_err());
        let v4 = json!({"listeners":[{"id":"dns-in","listen":"0.0.0.0:1680"}]});
        s.listen_addr = "[::1]".into();
        assert!(validate_listeners(&s, &v4, false).is_ok());
        assert!(validate_listeners(&s, &dual, true).is_err());
        let clash = json!({"listeners":v4["listeners"],"api":{"listen":"127.0.0.1:1680"}});
        assert!(validate_listeners(&s, &clash, false).is_err());
    }

    #[test]
    fn global_redirect_checks_actual_overlay_endpoints_and_dns_duplicates() {
        let mut s = candidate().settings;
        s.keenetic_policy_mode = "all".into();
        s.listen_port = 1680;
        let a = json!({"id":"dns-in","listen":"127.0.0.1:1602"});
        let app = json!({"id":"tproxy-in","listen":"0.0.0.0:1602"});
        for mode in ["", "redirect", " Redirect "] {
            s.entware_dns_mode = mode.into();
            let valid = |listeners| {
                validate_keenetic_listeners(&s, &json!({"listeners":listeners}), false).is_ok()
            };
            assert!(!valid(json!([a, app])));
            assert!(!valid(json!([a, a])));
            assert!(!valid(json!([{"id":"dns-in","listen":"[::]:1680"}])));
            assert!(valid(json!([a, {"id":"extra","listen":"127.0.0.2:1602"}])));
            assert!(valid(json!([{"id":"dns-in","listen":"0.0.0.0:1153"}, app])));
        }
        s.entware_dns_mode = "override".into();
        assert!(
            validate_keenetic_listeners(
                &s,
                &json!({"listeners":[{"id":"dns-in","listen":"0.0.0.0:53"}]}),
                false
            )
            .is_ok()
        );
    }

    #[test]
    fn effective_dns_listeners_include_overlay_changes() {
        let mut s = candidate().settings;
        s.entware_dns_port = 1053;
        let cfg = json!({"inbounds":[{"tag":"dns-in","listen":"0.0.0.0","listen_port":1053}]});
        assert!(validate_listeners(&s, &cfg, false).is_ok());
        assert!(validate_listeners(&s, &cfg, true).is_err());
        let dual = json!({"inbounds":[{"tag":"dns-in","listen":"::","listen_port":1053}]});
        assert!(validate_listeners(&s, &dual, true).is_ok());
        assert!(validate_listeners(&s, &dual, false).is_err());
        let v1 = json!({"listeners":[{"id":"dns-in","listen":"[::]:1053"}]});
        assert!(validate_listeners(&s, &v1, true).is_ok());
        assert!(validate_listeners(&s, &v1, false).is_err());
        let path = std::env::temp_dir().join(format!(
            "tachyon-policy-overlay-{}.json",
            std::process::id()
        ));
        s.core_overlay_path = path.to_string_lossy().to_string();
        for overlay in [
            json!({"inbounds":[{"tag":"dns-in","listen_port":53}]}),
            json!({"listeners":[{"id":"dns-in","listen":"127.0.0.1:1053"}]}),
            json!({"listeners":[{"id":"extra","listen":"[::]:53"}]}),
            json!({"listeners":[{"id":"extra","listen":"127.0.0.1:1053"}]}),
        ] {
            std::fs::write(&path, overlay.to_string()).unwrap();
            assert!(validate_listeners(&s, &cfg, false).is_err());
            assert!(validate_listeners(&s, &dual, true).is_err());
        }
        std::fs::write(&path, "{}").unwrap();
        assert!(validate_listeners(&s, &cfg, false).is_ok());
        assert!(validate_listeners(&s, &dual, true).is_ok());

        s.keenetic_policy_mode = "all".into();
        s.listen_addr = "0.0.0.0".into();
        s.listen_port = 1680;
        std::fs::write(
            &path,
            r#"{"listeners":[{"id":"dns-in","listen":"[::1]:1680"}]}"#,
        )
        .unwrap();
        assert_eq!(
            validate_keenetic_listeners(&s, &cfg, false).is_err(),
            crate::api::panel_prefers_dual_stack(&s.listen_addr)
        );
        s.listen_addr = "127.0.0.1".into();
        assert!(validate_keenetic_listeners(&s, &cfg, false).is_ok());
        std::fs::remove_file(path).unwrap();
    }
    #[test]
    fn guard_survives_kernel_failure_and_absent_clients() {
        let s = candidate().settings;
        let mut d = Discovery::default();
        let disabled = BTreeSet::new();
        assert_eq!(known_guard_scope(&s, &d, &disabled), None);
        d.ready = true;
        d.catalog = rci::parse_policies(r#"{"Policy1":{"mark":"ffffaab"}}"#).unwrap();
        assert_eq!(known_guard_scope(&s, &d, &disabled), None);
        d.catalog = rci::parse_policies(r#"{"Policy2":{"mark":""}}"#).unwrap();
        let inactive = known_guard_scope(&s, &d, &disabled).unwrap();
        assert!(inactive.bindings.is_empty());
        assert_eq!(inactive.inactive, ["Policy2".to_owned()].into());
        d.catalog = rci::parse_policies(r#"{"Policy2":{"mark":"ffffaaa"}}"#).unwrap();
        let known = known_guard_scope(&s, &d, &disabled).unwrap();
        assert_eq!(known.bindings["Policy2"], 0xffffaaa);
        d.applied = Some(known.clone());
        d.error = Some(RciError::Unavailable);
        assert_eq!(known_guard_scope(&s, &d, &disabled), Some(known));
        d.error = None;
        d.catalog[0].mark = 0xffffaab;
        assert_eq!(
            known_guard_scope(&s, &d, &disabled).unwrap().bindings["Policy2"],
            0xffffaab
        );
        d.catalog.clear();
        let disabled = ["Policy2".to_owned()].into();
        assert!(
            known_guard_scope(&s, &d, &disabled)
                .unwrap()
                .bindings
                .is_empty()
        );
    }

    #[test]
    fn cached_selection_keeps_only_previously_applied_inactive_ids() {
        let mut s = candidate().settings;
        let catalog =
            rci::parse_policies(r#"{"Policy1":{"mark":"0"},"Policy2":{"mark":"ffffaaa"}}"#)
                .unwrap();
        let empty = BTreeSet::new();
        let one = resolve(&s, &catalog, &empty, &empty);
        s.keenetic_policy_ids.push("Policy1".into());
        let both = resolve(&s, &catalog, &empty, &empty);
        assert_eq!(cached_scope(&s, &one, &empty), None);
        let cached = cached_scope(&s, &both, &empty).expect("known inactive policy");
        assert_eq!(cached.bindings, one.bindings);
        assert!(cached.matches_catalog(&catalog));
        let mut changed = catalog.clone();
        changed[0].mark = 0xffffaab;
        assert!(!cached.matches_catalog(&changed));
        assert!(!cached.matches_catalog(&catalog[1..]));
        s.keenetic_policy_ids.remove(0);
        let inactive = cached_scope(&s, &both, &empty).unwrap();
        assert!(inactive.bindings.is_empty());
        s.keenetic_policy_ids.push("Policy3".into());
        assert_eq!(cached_scope(&s, &both, &empty), None);
    }

    #[test]
    fn stale_bindings_cannot_be_extended_or_resurrected() {
        let mut s = candidate().settings;
        let scope = Scope {
            bindings: [("Policy2".to_string(), 0xffffaaa)].into(),
            ..Default::default()
        };
        let empty = BTreeSet::new();
        assert_eq!(cached_scope(&s, &scope, &empty), Some(scope.clone()));
        s.keenetic_policy_ids.push("Policy3".into());
        assert_eq!(cached_scope(&s, &scope, &empty), None);
        assert_eq!(
            cached_scope(&s, &scope, &["Policy3".into()].into()),
            Some(scope.clone())
        );
        s.keenetic_policy_ids.pop();
        assert!(
            cached_scope(&s, &scope, &["Policy2".into()].into())
                .unwrap()
                .bindings
                .is_empty()
        );
    }
    #[test]
    fn ui_errors_follow_settings_language_and_cli_errors_are_readable() {
        let mut d = candidate();
        d.settings.keenetic_policy_ids.clear();
        let error = |d: &RouterStoreData| {
            validate_for(d, PlatformKind::KeeneticEntware, FirewallKind::Iptables)
                .unwrap_err()
                .to_string()
        };
        d.settings.lang = "ru-RU".into();
        assert!(error(&d).contains("Выберите"));
        assert!(
            d.settings
                .rci_error(RciError::TokenRequired)
                .to_string()
                .contains("токен")
        );
        d.settings.lang = "en".into();
        assert!(error(&d).contains("Select"));
        assert!(
            RciError::TokenRequired
                .to_string()
                .contains("tachyon keenetic-token")
        );
    }

    #[test]
    fn custom_ids_and_inactive_policies_never_bind_mark_zero() {
        let mut s = candidate().settings;
        s.keenetic_policy_ids = ["VPN", "Policy2", "empty", "no-mark", "office.lan", "off"]
            .map(String::from)
            .to_vec();
        let catalog = rci::parse_policies(r#"{"VPN":{"mark":"0X10"},"Policy2":{"mark":"0"},"empty":{"mark":null},"no-mark":{},"office.lan":{"mark":"20"},"off":{"mark":0}}"#).unwrap();
        assert_eq!(catalog.len(), 6);
        let scope = resolve(&s, &catalog, &BTreeSet::new(), &BTreeSet::new());
        assert_eq!(
            scope.bindings,
            [("VPN".into(), 16), ("office.lan".into(), 32)].into()
        );
    }

    #[test]
    fn exclusion_diagnostics_normalize_macs_on_both_sides() {
        let mut s = candidate().settings;
        s.excluded_ips = vec!["AA-BB-CC-DD-EE-FF".into(), "192.0.2.0/24".into()];
        let mut h = KeeneticHostEntry {
            mac: "aa:bb:cc:dd:ee:ff".into(),
            ..Default::default()
        };
        assert!(is_excluded(&s, &h));
        h.mac.clear();
        assert!(!is_excluded(&s, &h));
        h.ip = "192.0.2.3".into();
        assert!(is_excluded(&s, &h));
    }

    #[test]
    fn rename_follows_id_and_reused_id_requires_explicit_reselection() {
        let mut s = candidate().settings;
        let mut list =
            rci::parse_policies(r#"{"Policy1":{"mark":"ffffaab"},"Policy2":{"mark":"ffffaaa"}}"#)
                .unwrap();
        let empty = BTreeSet::new();
        let old = resolve(&s, &list, &empty, &empty);
        assert_eq!(old.bindings.len(), 1);
        list[1].description = "New name".into();
        assert_eq!(resolve(&s, &list, &empty, &empty), old);
        list[1].mark = 0x1234;
        assert_eq!(
            resolve(&s, &list, &empty, &empty).bindings["Policy2"],
            0x1234
        );
        let removed = BTreeSet::from(["Policy2".into()]);
        assert!(resolve(&s, &list, &removed, &empty).bindings.is_empty());
        s.keenetic_policy_ids.push("Policy1".into());
        assert_eq!(
            resolve(&s, &list, &removed, &empty).bindings,
            BTreeMap::from([("Policy1".into(), 0xffffaab)])
        );
    }
}
