//! Native Smart Detect 2.0 background detector and target-section resolver.
//!
//! Consumes structured telemetry directly from `tachyon-core` (`/tachyon/anomalies` and
//! `/tachyon/flight?only_failed=true`), probes direct vs selected proxy sections through
//! `POST /tachyon/delay-batch`, enforces strict non-tunnel section exclusions (`block`,
//! `direct`, `bypass`, `dns`, `desync`), and persists confirmed domains to the chosen
//! target section's `user_domains` via transactional config updates + hot-reload.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::RwLock;

use crate::config_gen;
use crate::core_mgr::CoreManager;
use crate::crypto_gen;
use crate::store::{AppState, OutboundSource, RouterStoreData, RoutingSection, unix_now_secs};
use crate::transaction;

const MAX_STREAKS: usize = 256;
const MAX_COOLDOWNS: usize = 512;
const MAX_ZONE_UNREACH_HITS: usize = 128;
const MAX_TRS_MATCH_CACHE: usize = 512;
const MAX_RECENT_EVENTS: usize = 40;
const MAX_AUTO_ADDS_PER_10M: usize = 15;
const MAX_AUTO_ADDS_PER_24H: usize = 60;
const AUTO_ADD_SHORT_WINDOW_SECS: i64 = 600;
const AUTO_ADD_DAILY_WINDOW_SECS: i64 = 86_400;
const MAX_SECTION_USER_DOMAINS: usize = 500;
const DIRECT_CANARY_TIMEOUT_MS: u64 = 2500;
const DIRECT_CANARY_TARGETS: &[&str] = &[
    "connectivitycheck.gstatic.com",
    "captive.apple.com",
    "detectportal.firefox.com",
];
const COOLDOWN_SECS: i64 = 300;
const TRANSIENT_RETRY_SECS: i64 = 60;
const EXCLUDED_RULE_COOLDOWN_SECS: i64 = 1800;
const NEGATIVE_DIRECT_BACKOFF_SECS: &[i64] = &[300, 600, 1200, 1800];
const NEGATIVE_UNREACH_BACKOFF_SECS: &[i64] = &[300, 900, 1800, 3600];
const NEGATIVE_BACKOFF_DECAY_SECS: i64 = 3600;
const ZONE_UNREACH_WINDOW_SECS: i64 = 900;
const DEFAULT_CONFIRM_WINDOW_SECS: i64 = 60;
const PLUS_REPEAT_CONFIRM_WINDOW_SECS: i64 = 30;
const DEFAULT_MIN_FAILURES: u32 = 2;
const PLUS_REPEAT_MIN_FAILURES: u32 = 2;
const LOOP_INTERVAL_SECS: u64 = 30;
const MAX_PROBES_PER_TICK: usize = 3;
const PLUS_SHORT_COMPLETED_MIN_HITS: usize = 2;
const PLUS_SHORT_COMPLETED_MAX_TX_BYTES: u64 = 8192;
const PLUS_SHORT_COMPLETED_MAX_RX_BYTES: u64 = 8192;
const PLUS_SHORT_COMPLETED_MAX_CANDIDATES: usize = 8;
const PLUS_FLIGHT_FETCH_LIMIT: usize = 256;
const TMPFS_COOLDOWN_PATH: &str = "/tmp/tachyon/smart_detect_seen.json";

/// Multi-label public suffixes that must never become the registered root domain.
const MULTI_LABEL_PUBLIC_SUFFIXES: &[&str] = &[
    "co.uk",
    "org.uk",
    "ac.uk",
    "gov.uk",
    "com.ru",
    "org.ru",
    "net.ru",
    "spb.ru",
    "msk.ru",
    "com.ua",
    "org.ua",
    "net.ua",
    "com.au",
    "net.au",
    "org.au",
    "co.jp",
    "ne.jp",
    "or.jp",
    "com.br",
    "net.br",
    "org.br",
    "com.tr",
    "com.cn",
    "net.cn",
    "org.cn",
    "co.in",
    "com.hk",
    "co.kr",
    "co.nz",
    "co.il",
    "co.za",
    "com.mx",
    "com.ar",
    "com.sg",
    "com.tw",
    "github.io",
    "gitlab.io",
    "pages.dev",
    "workers.dev",
    "vercel.app",
    "netlify.app",
    "herokuapp.com",
    "appspot.com",
    "googleapis.com",
    "amazonaws.com",
    "s3.amazonaws.com",
    "cloudfront.net",
    "azurewebsites.net",
    "fastly.net",
    "akamaiedge.net",
    "edgekey.net",
    "firebaseapp.com",
    "web.app",
    "fly.dev",
    "onrender.com",
    "r2.dev",
    "blogspot.com",
    "wordpress.com",
    "myshopify.com",
    "substack.com",
    "duckdns.org",
    "ddns.net",
    "no-ip.org",
    "azureedge.net",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CandidateStreak {
    first_fail_unix: i64,
    last_seen_unix: i64,
    failures: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmartDetectEvent {
    pub timestamp: i64,
    pub domain: String,
    pub saved_rule: String,
    pub section_id: String,
    pub action: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SmartDetectSkipRecord {
    pub timestamp: i64,
    pub target: String,
    pub port: u16,
    pub reason: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TcpPortCandidate {
    pub host: Option<String>,
    pub ip: Option<IpAddr>,
    pub port: u16,
    pub shared_ip_domains: usize,
}

pub(crate) use crate::store::normalize_smart_detect_tcp_ports;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum CooldownKind {
    Positive,
    DirectReachable,
    UnreachableEverywhere,
    ExcludedByRule,
    TransientRetry,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
struct CooldownEntry {
    expires_at: i64,
    #[serde(default)]
    decay_at: i64,
    #[serde(default)]
    neg_step: u8,
    kind: CooldownKind,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedCooldownCache {
    v: u8,
    entries: HashMap<String, CooldownEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TrsMatchCacheEntry {
    mtime_secs: u64,
    mtime_nanos: u32,
    file_len: u64,
    matched: bool,
    last_used_seq: u64,
}

#[derive(Debug, Default)]
struct SmartDetectRuntimeState {
    last_tick_unix: i64,
    paused_reason: String,
    streaks: HashMap<String, CandidateStreak>,
    cooldowns: HashMap<String, CooldownEntry>,
    zone_unreach_hits: HashMap<String, (u8, i64)>,
    trs_match_cache: HashMap<(String, PathBuf), TrsMatchCacheEntry>,
    trs_cache_seq: u64,
    auto_apply_timestamps: VecDeque<i64>,
    storm_guard_trips: u64,
    canary_blocked_batches: u64,
    section_cap_blocks: u64,
    adaptive_suppressed_probes: u64,
    network_epoch_resets: u64,
    last_core_running: Option<bool>,
    last_wan_healthy: Option<bool>,
    last_dns_healthy: Option<bool>,
    last_targets_healthy: Option<bool>,
    last_config_fingerprint: Option<u64>,
    last_outbound_fingerprint: Option<u64>,
    last_wan_failover_switch_ts: Option<i64>,
    cooldowns_loaded: bool,
    recent_events: Vec<SmartDetectEvent>,
    recent_skips: Vec<SmartDetectSkipRecord>,
    tcp_port_streaks: HashMap<(String, u16), CandidateStreak>,
}

static RUNTIME_STATE: OnceLock<RwLock<SmartDetectRuntimeState>> = OnceLock::new();

fn runtime_state() -> &'static RwLock<SmartDetectRuntimeState> {
    RUNTIME_STATE.get_or_init(|| RwLock::new(SmartDetectRuntimeState::default()))
}

/// Returns `true` strictly for active tunnel/proxy sections eligible as Smart Detect targets.
/// Non-tunnel actions (`block`, `reject`, `direct`, `bypass`, `dns`, `desync`, `hosts`) and
/// modular `Core Desync`-only sections are unconditionally excluded.
pub fn is_section_eligible(sec: &RoutingSection, sources: &[OutboundSource]) -> bool {
    if !sec.enabled {
        return false;
    }
    let act = sec.action.trim().to_ascii_lowercase();
    if matches!(
        act.as_str(),
        "block"
            | "reject"
            | "direct"
            | "bypass"
            | "dns"
            | "desync"
            | "hosts"
            | "zapret"
            | "zapret2"
            | "byedpi"
    ) {
        return false;
    }
    let conn = sec.connection_type.trim().to_ascii_lowercase();
    if matches!(
        conn.as_str(),
        "block" | "reject" | "direct" | "bypass" | "dns" | "desync" | "hosts"
    ) {
        return false;
    }

    // Modular sections with `action = "connection"` can still point exclusively to `desync` sources.
    let has_other_tunnel_refs = !sec.outbound_group_refs.is_empty()
        || !sec.outbound_group_ref.trim().is_empty()
        || !sec.section_refs.is_empty()
        || !sec.balancer_refs.is_empty()
        || !sec.interfaces.is_empty()
        || !sec.output_interface.trim().is_empty();

    if !sec.outbound_source_refs.is_empty() && !has_other_tunnel_refs {
        let mut found_any = false;
        let mut has_tunnel_source = false;
        for sref in &sec.outbound_source_refs {
            if let Some(src) = sources.iter().find(|s| s.id == *sref && s.enabled) {
                found_any = true;
                let st = src.source_type.trim().to_ascii_lowercase();
                if !matches!(
                    st.as_str(),
                    "desync" | "direct" | "block" | "reject" | "zapret" | "zapret2" | "byedpi"
                ) {
                    has_tunnel_source = true;
                    break;
                }
            }
        }
        if found_any && !has_tunnel_source {
            return false;
        }
    }

    true
}

/// Resolve ordered eligible target section IDs for Smart Detect:
/// 1. Explicit single target `settings.smart_detect_section` (if set and eligible);
/// 2. Otherwise ordered `settings.smart_detect_sections` filtered by eligibility;
/// 3. Otherwise the first eligible tunnel section in `data.sections` (never `block`/`direct`/`desync`).
pub fn resolve_target_sections(data: &RouterStoreData) -> Vec<String> {
    let explicit = data.settings.smart_detect_section.trim();
    if !explicit.is_empty()
        && let Some(sec) = data.sections.iter().find(|s| s.id == explicit)
        && is_section_eligible(sec, &data.outbound_sources)
    {
        return vec![sec.id.clone()];
    }

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for id in &data.settings.smart_detect_sections {
        let trimmed = id.trim();
        if trimmed.is_empty() || !seen.insert(trimmed.to_string()) {
            continue;
        }
        if let Some(sec) = data.sections.iter().find(|s| s.id == trimmed)
            && is_section_eligible(sec, &data.outbound_sources)
        {
            out.push(sec.id.clone());
        }
    }
    if !out.is_empty() {
        return out;
    }

    for sec in &data.sections {
        if is_section_eligible(sec, &data.outbound_sources) {
            out.push(sec.id.clone());
            break;
        }
    }
    out
}

/// List all active tunnel sections eligible as Smart Detect targets.
pub fn list_eligible_sections(data: &RouterStoreData) -> Vec<Value> {
    data.sections
        .iter()
        .filter(|s| is_section_eligible(s, &data.outbound_sources))
        .map(|s| {
            json!({
                "id": s.id,
                "label": if s.label.trim().is_empty() { &s.id } else { &s.label },
                "action": s.action,
                "connection_type": s.connection_type,
            })
        })
        .collect()
}

/// Normalize and validate a candidate hostname (rejects IPs, local domains, invalid syntax).
pub fn normalize_candidate_host(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_end_matches('.');
    if trimmed.is_empty() || trimmed.len() > 253 {
        return None;
    }
    let no_scheme = trimmed
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(trimmed);
    let authority = no_scheme.split(['/', '?', '#']).next().unwrap_or(no_scheme);
    let host = if authority.starts_with('[') {
        return None;
    } else {
        authority.split(':').next().unwrap_or(authority)
    }
    .trim()
    .trim_end_matches('.')
    .to_ascii_lowercase();

    if host.is_empty() || !host.contains('.') || host.contains("..") {
        return None;
    }
    if host.parse::<IpAddr>().is_ok() {
        return None;
    }
    if !host
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
    {
        return None;
    }
    if host
        .split('.')
        .any(|lbl| lbl.is_empty() || lbl.len() > 63 || lbl.starts_with('-') || lbl.ends_with('-'))
    {
        return None;
    }
    if matches!(
        host.as_str(),
        "localhost"
            | "localhost.localdomain"
            | "router.local"
            | "openwrt.lan"
            | "invalid"
            | "test"
            | "example"
    ) || host.ends_with(".local")
        || host.ends_with(".lan")
        || host.ends_with(".home")
        || host.ends_with(".arpa")
        || host.ends_with(".internal")
        || host.ends_with(".localhost")
        || host.ends_with(".invalid")
        || host.ends_with(".test")
        || host.ends_with(".example")
    {
        return None;
    }
    Some(host)
}

enum ParsedDomainRule {
    Exact(String),
    Suffix(String),
    Keyword(String),
    Regex(String),
}

fn parse_domain_rule_tokens(raw_rule: &str) -> Vec<ParsedDomainRule> {
    let before_comment = raw_rule.split('#').next().unwrap_or("").trim();
    if before_comment.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for tok in before_comment.split([',', ' ', '\t']) {
        let trimmed = tok.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.is_empty() {
            continue;
        }
        if let Some(rest) = lower.strip_prefix("full:") {
            let clean = rest.trim_start_matches('.').trim_end_matches('.');
            if !clean.is_empty() {
                out.push(ParsedDomainRule::Exact(clean.to_string()));
            }
        } else if let Some(rest) = lower
            .strip_prefix("domain:")
            .or_else(|| lower.strip_prefix("domain_suffix:"))
        {
            let clean = rest
                .trim_start_matches("*.")
                .trim_start_matches('.')
                .trim_end_matches('.');
            if !clean.is_empty() {
                out.push(ParsedDomainRule::Suffix(clean.to_string()));
            }
        } else if let Some(rest) = lower
            .strip_prefix("keyword:")
            .or_else(|| lower.strip_prefix("domain_keyword:"))
        {
            let clean = rest.trim();
            if !clean.is_empty() {
                out.push(ParsedDomainRule::Keyword(clean.to_string()));
            }
        } else if let Some(prefix_len) = lower
            .starts_with("domain_regex:")
            .then_some("domain_regex:".len())
            .or_else(|| lower.starts_with("regex:").then_some("regex:".len()))
        {
            let pat = trimmed[prefix_len..].trim();
            if !pat.is_empty() {
                out.push(ParsedDomainRule::Regex(pat.to_string()));
            }
        } else {
            let clean = lower
                .trim_start_matches("*.")
                .trim_start_matches('.')
                .trim_end_matches('.');
            if !clean.is_empty() {
                out.push(ParsedDomainRule::Suffix(clean.to_string()));
            }
        }
    }
    out
}

fn host_matches_domain_rule(host: &str, raw_rule: &str) -> bool {
    parse_domain_rule_tokens(raw_rule)
        .into_iter()
        .any(|rule| match rule {
            ParsedDomainRule::Exact(clean) => host == clean,
            ParsedDomainRule::Suffix(clean) => {
                host == clean || host.ends_with(&format!(".{clean}"))
            }
            ParsedDomainRule::Keyword(kw) => host.contains(&kw),
            ParsedDomainRule::Regex(pat) => crate::simple_regex::regex_is_match(&pat, host),
        })
}

/// Expand a detected subdomain to its registrable root domain when `expand_to_root` is true,
/// preserving multi-label public suffixes and refusing expansion if it would swallow an exclusion.
pub fn expand_to_registrable_domain(
    host: &str,
    expand_to_root: bool,
    excludes: &[String],
) -> String {
    if !expand_to_root {
        return host.to_string();
    }
    let labels: Vec<&str> = host.split('.').collect();
    if labels.len() <= 2 {
        return host.to_string();
    }

    let tail2 = format!("{}.{}", labels[labels.len() - 2], labels[labels.len() - 1]);
    let tail3 = if labels.len() >= 3 {
        Some(format!(
            "{}.{}.{}",
            labels[labels.len() - 3],
            labels[labels.len() - 2],
            labels[labels.len() - 1]
        ))
    } else {
        None
    };

    let candidate = if let Some(ref t3) = tail3
        && MULTI_LABEL_PUBLIC_SUFFIXES.contains(&t3.as_str())
    {
        if labels.len() <= 3 {
            return host.to_string();
        }
        format!("{}.{}", labels[labels.len() - 4], t3)
    } else if MULTI_LABEL_PUBLIC_SUFFIXES.contains(&tail2.as_str()) {
        if labels.len() <= 2 {
            return host.to_string();
        }
        format!("{}.{}", labels[labels.len() - 3], tail2)
    } else {
        tail2
    };

    // Never expand to a parent domain if an explicit exclusion sits underneath it.
    let candidate_suffix = format!(".{candidate}");
    let would_swallow_exclude = excludes.iter().any(|ex| {
        parse_domain_rule_tokens(ex)
            .into_iter()
            .any(|rule| match rule {
                ParsedDomainRule::Exact(clean) | ParsedDomainRule::Suffix(clean) => {
                    clean == candidate || clean.ends_with(&candidate_suffix)
                }
                ParsedDomainRule::Keyword(kw) => candidate.contains(&kw) && !host.contains(&kw),
                ParsedDomainRule::Regex(pat) => {
                    crate::simple_regex::regex_is_match(&pat, &candidate)
                        && !crate::simple_regex::regex_is_match(&pat, host)
                }
            })
    });
    if would_swallow_exclude {
        host.to_string()
    } else {
        candidate
    }
}

fn collect_expansion_exclusion_rules(data: &RouterStoreData, targets: &[String]) -> Vec<String> {
    let mut out = data.settings.smart_detect_exclude.clone();
    for sec in data.sections.iter().filter(|s| s.enabled) {
        let act = sec.action.trim().to_ascii_lowercase();
        let ct = sec.connection_type.trim().to_ascii_lowercase();
        let is_non_tunnel = matches!(act.as_str(), "block" | "reject" | "bypass" | "direct")
            || matches!(ct.as_str(), "block" | "reject" | "bypass" | "direct");
        if targets.iter().any(|id| id == &sec.id) || is_non_tunnel {
            out.extend(sec.exclude_domains.iter().cloned());
            if is_non_tunnel {
                out.extend(sec.domains.iter().cloned());
                out.extend(sec.user_domains.iter().cloned());
            }
            for cref in &sec.condition_refs {
                if let Some(cond) = data.conditions.iter().find(|c| c.id == *cref) {
                    out.extend(cond.exclude_domains.iter().cloned());
                    if is_non_tunnel {
                        out.extend(cond.domains.iter().cloned());
                        out.extend(cond.user_domains.iter().cloned());
                    }
                }
            }
        }
    }
    out
}

/// Extract normalized `.trs` list tokens configured for `smart_detect_exclude_lists`
/// as well as `community_lists` on active `block` / `direct` sections so domains in those
/// lists are never pulled into a proxy section.
fn collect_exclusion_trs_tokens(data: &RouterStoreData) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_tok = |raw: &str| {
        let clean = raw
            .trim()
            .trim_start_matches("trs-")
            .trim_end_matches(".trs")
            .trim_end_matches(".srs")
            .trim()
            .to_string();
        if !clean.is_empty() && !out.contains(&clean) {
            out.push(clean);
        }
    };
    for raw in &data.settings.smart_detect_exclude_lists {
        push_tok(raw);
    }
    for sec in data.sections.iter().filter(|s| s.enabled) {
        let act = sec.action.trim().to_ascii_lowercase();
        let ct = sec.connection_type.trim().to_ascii_lowercase();
        if matches!(act.as_str(), "block" | "reject" | "bypass" | "direct")
            || matches!(ct.as_str(), "block" | "reject" | "bypass" | "direct")
        {
            for l in &sec.community_lists {
                push_tok(l);
            }
            for cref in &sec.condition_refs {
                if let Some(cond) = data.conditions.iter().find(|c| c.id == *cref) {
                    for l in &cond.community_lists {
                        push_tok(l);
                    }
                }
            }
        }
    }
    out
}

fn find_trs_list_paths(data: &RouterStoreData, token: &str) -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();
    if !data.settings.rulesets_dir.trim().is_empty() {
        dirs.push(Path::new(data.settings.rulesets_dir.trim()).to_path_buf());
    }
    dirs.push(Path::new("/etc/tachyon/rulesets").to_path_buf());
    dirs.push(Path::new("/tmp/tachyon-rulesets").to_path_buf());

    let mut paths = Vec::new();
    for dir in dirs {
        for name in [
            format!("trs-{token}.trs"),
            format!("{token}.trs"),
            format!("community-{token}.trs"),
        ] {
            let p = dir.join(name);
            if p.is_file() && !paths.contains(&p) {
                paths.push(p);
            }
        }
    }
    paths
}

fn trs_file_fingerprint(path: &Path) -> Option<(u64, u32, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    let dur = modified
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or(Duration::ZERO);
    Some((dur.as_secs(), dur.subsec_nanos(), meta.len()))
}

fn lookup_trs_match_cache(
    st: &mut SmartDetectRuntimeState,
    host: &str,
    path: &Path,
    fp: (u64, u32, u64),
) -> Option<bool> {
    let key = (host.to_string(), path.to_path_buf());
    if let Some(entry) = st.trs_match_cache.get_mut(&key) {
        if (entry.mtime_secs, entry.mtime_nanos, entry.file_len) == fp {
            st.trs_cache_seq = st.trs_cache_seq.saturating_add(1);
            entry.last_used_seq = st.trs_cache_seq;
            return Some(entry.matched);
        }
        st.trs_match_cache.remove(&key);
    }
    None
}

fn insert_trs_match_cache_bounded(
    st: &mut SmartDetectRuntimeState,
    host: &str,
    path: &Path,
    fp: (u64, u32, u64),
    matched: bool,
) {
    let key = (host.to_string(), path.to_path_buf());
    if !st.trs_match_cache.contains_key(&key)
        && st.trs_match_cache.len() >= MAX_TRS_MATCH_CACHE
        && let Some(victim) = st
            .trs_match_cache
            .iter()
            .min_by_key(|(_, entry)| entry.last_used_seq)
            .map(|(k, _)| k.clone())
    {
        st.trs_match_cache.remove(&victim);
    }
    st.trs_cache_seq = st.trs_cache_seq.saturating_add(1);
    st.trs_match_cache.insert(
        key,
        TrsMatchCacheEntry {
            mtime_secs: fp.0,
            mtime_nanos: fp.1,
            file_len: fp.2,
            matched,
            last_used_seq: st.trs_cache_seq,
        },
    );
}

async fn explain_exclusion_trs_match_with_rt(
    core: &CoreManager,
    host: &str,
    data: &RouterStoreData,
    rt_lock: &RwLock<SmartDetectRuntimeState>,
) -> Option<String> {
    let tokens = collect_exclusion_trs_tokens(data);
    if tokens.is_empty() {
        return None;
    }
    let mut resolved_bin: Option<String> = None;
    for token in tokens {
        for path in find_trs_list_paths(data, &token) {
            let fp = trs_file_fingerprint(&path);
            if let Some(fp_val) = fp {
                let cached = {
                    let mut rt = rt_lock.write().await;
                    lookup_trs_match_cache(&mut rt, host, &path, fp_val)
                };
                match cached {
                    Some(true) => return Some(format!("excluded_trs:{token}")),
                    Some(false) => continue,
                    None => {}
                }
            }

            let bin_path = match resolved_bin.as_deref() {
                Some(b) => b,
                None => {
                    let b = Box::pin(core.resolve_bin_path()).await;
                    if b.trim().is_empty() || !Path::new(&b).exists() {
                        return None;
                    }
                    resolved_bin = Some(b);
                    resolved_bin.as_deref().unwrap_or("")
                }
            };

            let mut cmd = tokio::process::Command::new(bin_path);
            cmd.args(["rule-set", "match", "--domain", host])
                .arg(&path)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .kill_on_drop(true);
            if let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(2), cmd.output()).await
                && out.status.success()
            {
                let text = String::from_utf8_lossy(&out.stdout);
                let matched = text.lines().any(|l| l.trim().starts_with("[0] match"));
                if let Some(fp_val) = fp {
                    let mut rt = rt_lock.write().await;
                    insert_trs_match_cache_bounded(&mut rt, host, &path, fp_val, matched);
                }
                if matched {
                    return Some(format!("excluded_trs:{token}"));
                }
            }
        }
    }
    None
}

async fn domain_matches_exclusion_trs_lists_with_rt(
    core: &CoreManager,
    host: &str,
    data: &RouterStoreData,
    rt_lock: &RwLock<SmartDetectRuntimeState>,
) -> bool {
    Box::pin(explain_exclusion_trs_match_with_rt(
        core, host, data, rt_lock,
    ))
    .await
    .is_some()
}

pub fn explain_domain_exclusion(host: &str, data: &RouterStoreData) -> Option<String> {
    if let Some(rule) = data
        .settings
        .smart_detect_exclude
        .iter()
        .find(|ex| host_matches_domain_rule(host, ex))
    {
        return Some(format!("smart_detect_exclude:{}", rule.trim()));
    }

    for sec in data.sections.iter().filter(|s| s.enabled) {
        if sec
            .exclude_domains
            .iter()
            .any(|d| host_matches_domain_rule(host, d))
        {
            continue;
        }
        if sec
            .domains
            .iter()
            .chain(sec.user_domains.iter())
            .any(|d| host_matches_domain_rule(host, d))
        {
            return Some(format!("section:{}", sec.id));
        }
        for cref in &sec.condition_refs {
            if let Some(cond) = data.conditions.iter().find(|c| c.id == *cref)
                && !cond
                    .exclude_domains
                    .iter()
                    .any(|d| host_matches_domain_rule(host, d))
                && cond
                    .domains
                    .iter()
                    .chain(cond.user_domains.iter())
                    .any(|d| host_matches_domain_rule(host, d))
            {
                return Some(format!("condition:{}", cond.id));
            }
        }
    }

    None
}

pub fn explain_ip_cidr_exclusion(ips: &[String], data: &RouterStoreData) -> Option<String> {
    for ip in ips {
        let ip = ip.trim();
        if ip.is_empty() {
            continue;
        }
        if let Some(cidr) = data
            .settings
            .smart_detect_exclude_ips
            .iter()
            .find(|c| crate::store::ip_in_cidr(ip, c))
        {
            return Some(format!("smart_detect_exclude_ip:{}", cidr.trim()));
        }
        for sec in data.sections.iter().filter(|s| s.enabled) {
            if let Some(cidr) = sec
                .user_subnets
                .iter()
                .find(|c| crate::store::ip_in_cidr(ip, c))
            {
                return Some(format!("section_cidr:{}:{}", sec.id, cidr.trim()));
            }
            for cref in &sec.condition_refs {
                if let Some(cond) = data.conditions.iter().find(|c| c.id == *cref)
                    && let Some(cidr) = cond
                        .user_subnets
                        .iter()
                        .find(|c| crate::store::ip_in_cidr(ip, c))
                {
                    return Some(format!("condition_cidr:{}:{}", cond.id, cidr.trim()));
                }
            }
        }
    }
    None
}

fn evaluate_route_check_ip_exclusion(engine_res: &Value, data: &RouterStoreData) -> Option<String> {
    let mut resolved_ips: Vec<String> = Vec::new();
    for key in ["resolved_ips", "ips"] {
        if let Some(arr) = engine_res.get(key).and_then(Value::as_array) {
            for v in arr.iter().filter_map(Value::as_str) {
                resolved_ips.push(v.to_string());
            }
        }
    }
    for key in ["resolved_ip", "ip", "dest_ip"] {
        if let Some(s) = engine_res.get(key).and_then(Value::as_str) {
            resolved_ips.push(s.to_string());
        }
    }
    if let Some(reason) = explain_ip_cidr_exclusion(&resolved_ips, data) {
        return Some(reason);
    }
    let outbound = engine_res
        .get("outbound")
        .or_else(|| engine_res.get("action"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if outbound.is_empty() || is_direct_outbound_tag(outbound) {
        return None;
    }
    let rule_hint = engine_res
        .get("matched_rule")
        .or_else(|| engine_res.get("rule"))
        .and_then(|v| {
            v.as_str()
                .map(str::to_string)
                .or_else(|| serde_json::to_string(v).ok())
        })
        .unwrap_or_default();
    let rule_lc = rule_hint.to_ascii_lowercase();
    if rule_lc.contains("ip_cidr")
        || rule_lc.contains("geoip")
        || rule_lc.contains("subnet")
        || rule_lc.contains("rule_set")
    {
        return Some(format!("route_check_ip:{outbound}"));
    }
    None
}

async fn explain_route_check_ip_exclusion(
    core: &CoreManager,
    host: &str,
    data: &RouterStoreData,
) -> Option<String> {
    let req_body = json!({
        "target": host,
        "port": 443u16,
        "network": "tcp",
        "probe": false,
        "timeout": 2000
    })
    .to_string();
    let engine_res = tokio::time::timeout(
        Duration::from_secs(2),
        core.clash_request("POST", "/tachyon/route-check", Some(&req_body)),
    )
    .await
    .ok()?
    .ok()?;
    evaluate_route_check_ip_exclusion(&engine_res, data)
}

/// Check if a domain is excluded by `smart_detect_exclude` or already matched by any active section
/// (including `block`, `direct`, `bypass`, or already-learned `user_domains`).
pub fn is_domain_excluded_or_routed(host: &str, data: &RouterStoreData) -> bool {
    explain_domain_exclusion(host, data).is_some()
}

fn is_direct_outbound_tag(tag: &str) -> bool {
    matches!(
        tag.trim().to_ascii_lowercase().as_str(),
        "direct" | "direct-out" | "bypass" | "direct-bypass"
    )
}

fn is_transparent_inbound_tag(tag: &str) -> bool {
    let lc = tag.trim().to_ascii_lowercase();
    lc.starts_with("tproxy") || lc.starts_with("ebpf") || lc.starts_with("tun")
}

fn is_non_failure_err_class(err_class: &str) -> bool {
    matches!(
        err_class.trim().to_ascii_lowercase().as_str(),
        "ok" | "none" | "success" | "blocked" | "rejected"
    )
}

fn flight_tx_bytes(entry: &Value) -> Option<u64> {
    entry
        .get("tx_bytes")
        .or_else(|| entry.get("upload"))
        .and_then(Value::as_u64)
}

fn flight_rx_bytes(entry: &Value) -> Option<u64> {
    entry
        .get("rx_bytes")
        .or_else(|| entry.get("download"))
        .and_then(Value::as_u64)
}

fn parse_destination_port(dest: &str) -> Option<u64> {
    let trimmed = dest.trim();
    if trimmed.is_empty() {
        return None;
    }
    let port_part = if let Some(rest) = trimmed.strip_prefix('[') {
        rest.rsplit_once("]:")?.1
    } else {
        let (_, right) = trimmed.rsplit_once(':')?;
        if trimmed.matches(':').count() > 1 {
            return None;
        }
        right
    };
    port_part.trim().parse::<u64>().ok().filter(|&p| p > 0)
}

fn is_web_tcp_candidate_endpoint(entry: &Value) -> bool {
    if let Some(net) = entry
        .get("network")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && !net.eq_ignore_ascii_case("tcp")
    {
        return false;
    }
    let port = entry
        .get("port")
        .and_then(Value::as_u64)
        .filter(|&p| p > 0)
        .or_else(|| {
            entry
                .get("dst_port")
                .and_then(Value::as_u64)
                .filter(|&p| p > 0)
        })
        .or_else(|| {
            entry
                .get("destination")
                .and_then(Value::as_str)
                .and_then(parse_destination_port)
        });
    match port {
        Some(p) => p == 80 || p == 443,
        None => true,
    }
}

/// Extract candidate hostnames that failed over the direct/unproxied path from
/// `tachyon-core` `/tachyon/anomalies` and `/tachyon/flight`.
///
/// In `plus` mode, repeated short `completed` direct transparent (`tproxy*`, `ebpf*`, `tun*`)
/// sessions without an explicit `error_kind` (typical for client-side TLS certificate verification
/// failures or silent connection drops) are also collected as bounded candidates for rate-limited
/// active HTTPS probing.
pub fn extract_direct_failure_candidates(
    anomalies: Option<&Value>,
    flight_failures: Option<&Value>,
    mode: &str,
) -> Vec<String> {
    let is_plus = mode.eq_ignore_ascii_case("plus");
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut short_completed_counts: HashMap<String, usize> = HashMap::new();
    let mut short_completed_order: Vec<String> = Vec::new();

    if let Some(entries) = flight_failures
        .and_then(|v| v.get("records").or_else(|| v.get("entries")))
        .and_then(Value::as_array)
    {
        for e in entries {
            let outbound = e.get("outbound").and_then(Value::as_str).unwrap_or("");
            if !is_direct_outbound_tag(outbound) {
                continue;
            }
            if !is_web_tcp_candidate_endpoint(e) {
                continue;
            }
            let status = e.get("status").and_then(Value::as_str).unwrap_or("");
            let err_kind = e.get("error_kind").and_then(Value::as_str).unwrap_or("");
            let raw_host = e
                .get("host")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .or_else(|| e.get("destination").and_then(Value::as_str))
                .unwrap_or("");
            let Some(host) = normalize_candidate_host(raw_host) else {
                continue;
            };

            let is_explicit_failure = !err_kind.trim().is_empty()
                || matches!(
                    status.trim().to_ascii_lowercase().as_str(),
                    "error" | "failed" | "timeout"
                );
            if is_explicit_failure {
                if seen.insert(host.clone()) {
                    out.push(host);
                }
                continue;
            }

            if is_plus
                && status.trim().eq_ignore_ascii_case("completed")
                && err_kind.trim().is_empty()
                && e.get("inbound")
                    .and_then(Value::as_str)
                    .is_some_and(is_transparent_inbound_tag)
                && let (Some(tx), Some(rx)) = (flight_tx_bytes(e), flight_rx_bytes(e))
                && tx > 0
                && tx <= PLUS_SHORT_COMPLETED_MAX_TX_BYTES
                && rx <= PLUS_SHORT_COMPLETED_MAX_RX_BYTES
            {
                let count = short_completed_counts.entry(host.clone()).or_insert(0);
                if *count == 0 {
                    short_completed_order.push(host);
                }
                *count = count.saturating_add(1);
            }
        }
    }

    let min_anom_fails = if is_plus { 1 } else { 2 };
    if let Some(hosts) = anomalies
        .and_then(|v| v.get("hosts"))
        .and_then(Value::as_array)
    {
        for h in hosts {
            let fails = h
                .get("fail_count")
                .or_else(|| h.get("failures"))
                .or_else(|| h.get("count"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if fails < min_anom_fails {
                continue;
            }
            if !is_web_tcp_candidate_endpoint(h) {
                continue;
            }
            let outbound = h
                .get("last_outbound")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .or_else(|| h.get("outbound").and_then(Value::as_str))
                .unwrap_or("");
            if !is_direct_outbound_tag(outbound) {
                continue;
            }
            let err_class = h
                .get("last_err_class")
                .or_else(|| h.get("err_class"))
                .or_else(|| h.get("error_kind"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if is_non_failure_err_class(err_class) {
                continue;
            }
            let raw_host = h.get("host").and_then(Value::as_str).unwrap_or("");
            if let Some(host) = normalize_candidate_host(raw_host)
                && seen.insert(host.clone())
            {
                out.push(host);
            }
        }
    }

    if is_plus {
        let mut added_short = 0usize;
        for host in short_completed_order {
            if added_short >= PLUS_SHORT_COMPLETED_MAX_CANDIDATES {
                break;
            }
            let hits = short_completed_counts.get(&host).copied().unwrap_or(0);
            if hits >= PLUS_SHORT_COMPLETED_MIN_HITS && seen.insert(host.clone()) {
                out.push(host);
                added_short += 1;
            }
        }
    }

    out
}

/// Extract hostnames that completed substantial direct data transfers cleanly in `/tachyon/flight`
/// so stale negative-backoff entries can reset when a domain recovers directly.
fn extract_direct_healthy_hosts(flight_records: Option<&Value>) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    if let Some(entries) = flight_records
        .and_then(|v| v.get("records").or_else(|| v.get("entries")))
        .and_then(Value::as_array)
    {
        for e in entries {
            let outbound = e.get("outbound").and_then(Value::as_str).unwrap_or("");
            if !is_direct_outbound_tag(outbound) {
                continue;
            }
            if !is_web_tcp_candidate_endpoint(e) {
                continue;
            }
            let status = e.get("status").and_then(Value::as_str).unwrap_or("");
            let err_kind = e.get("error_kind").and_then(Value::as_str).unwrap_or("");
            if !status.trim().eq_ignore_ascii_case("completed") || !err_kind.trim().is_empty() {
                continue;
            }
            let rx = flight_rx_bytes(e).unwrap_or(0);
            if rx <= PLUS_SHORT_COMPLETED_MAX_RX_BYTES {
                continue;
            }
            let raw_host = e
                .get("host")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .or_else(|| e.get("destination").and_then(Value::as_str))
                .unwrap_or("");
            if let Some(host) = normalize_candidate_host(raw_host)
                && seen.insert(host.clone())
            {
                out.push(host);
            }
        }
    }
    out
}

#[derive(Debug, Clone, Serialize)]
pub struct SmartDetectProbeOutcome {
    pub domain: String,
    pub saved_rule: String,
    pub direct_ok: bool,
    pub direct_ms: Option<u64>,
    pub matched_section: Option<String>,
    pub matched_outbound: Option<String>,
    pub proxy_ms: Option<u64>,
    pub tested_sections: Vec<Value>,
    pub verdict: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclude_reason: Option<String>,
    pub applied: bool,
}

fn resolve_leaf_outbound_from_proxies_json(proxies_json: &Value, tag: &str) -> Option<String> {
    let proxies = proxies_json.get("proxies").and_then(Value::as_object)?;
    let mut cur = tag.trim();
    if cur.is_empty() {
        return None;
    }
    let mut visited = HashSet::new();
    for _ in 0..8 {
        if !visited.insert(cur.to_string()) {
            return None;
        }
        let entry = proxies.get(cur)?;
        let kind = entry
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let is_group = matches!(
            kind.as_str(),
            "selector" | "urltest" | "fallback" | "loadbalance" | "load-balance"
        );
        if !is_group {
            return Some(cur.to_string());
        }
        let next = entry.get("now").and_then(Value::as_str)?.trim();
        if next.is_empty() {
            return None;
        }
        cur = next;
    }
    None
}

async fn resolve_live_leaf_outbounds(
    core: &Arc<CoreManager>,
    tags: &[String],
) -> HashMap<String, String> {
    let mut resolved = HashMap::new();
    let Ok(proxies_json) = Box::pin(core.clash_request("GET", "/proxies", None)).await else {
        return resolved;
    };
    for tag in tags {
        if let Some(leaf) = resolve_leaf_outbound_from_proxies_json(&proxies_json, tag) {
            resolved.insert(tag.clone(), leaf);
        }
    }
    resolved
}

fn build_delay_batch_probe_payload(
    domain: &str,
    outbound_tags: &[String],
    timeout_ms: u64,
) -> Value {
    let url = format!("https://{domain}/");
    json!({
        "names": outbound_tags,
        "url": url,
        "timeout": timeout_ms,
        "record_health": false,
    })
}

async fn run_delay_batch_probe(
    core: &Arc<CoreManager>,
    domain: &str,
    outbound_tags: &[String],
    timeout_ms: u64,
) -> anyhow::Result<Value> {
    let body = build_delay_batch_probe_payload(domain, outbound_tags, timeout_ms).to_string();
    Box::pin(core.clash_request("POST", "/tachyon/delay-batch", Some(&body))).await
}

fn is_restricted_probe_http_status(code: u64) -> bool {
    matches!(code, 403 | 451 | 503)
}

fn delay_from_batch(resp: &Value, tag: &str) -> Option<u64> {
    let entry = resp.get("results")?.get(tag)?;
    if entry
        .get("http_status")
        .and_then(Value::as_u64)
        .is_some_and(is_restricted_probe_http_status)
    {
        return None;
    }
    entry
        .get("delay")
        .and_then(Value::as_u64)
        .filter(|&ms| ms > 0)
}

type DomainInsertOutcome = (Vec<String>, Option<String>, Option<Vec<String>>);

/// Insert a confirmed domain rule into `sec.user_domains` and, when safe, mirror it onto a
/// single standalone atomic linked condition.
///
/// Composite conditions (`cond.is_composite()`), inverted conditions (`cond.invert`), disabled
/// conditions, and multi-condition AND/expression bindings are intentionally never mutated:
/// `config_gen` compiles `sec.user_domains` independently as an inline route rule (and DNS/AAAA
/// rule) alongside `sec.condition_refs`, whereas mutating composite/inverted/AND parent criteria
/// would intersect or invert the condition's match logic.
fn insert_domain_into_section_and_linked_condition(
    candidate: &mut RouterStoreData,
    section_id: &str,
    domain_rule: &str,
) -> anyhow::Result<Option<DomainInsertOutcome>> {
    let Some(sec) = candidate.sections.iter_mut().find(|s| s.id == section_id) else {
        anyhow::bail!("Целевая секция '{section_id}' не найдена");
    };
    if !is_section_eligible(sec, &candidate.outbound_sources) {
        anyhow::bail!("Секция '{section_id}' не может использоваться как цель Smart Detect");
    }

    let mut changed = false;
    if !sec
        .domains
        .iter()
        .chain(sec.user_domains.iter())
        .any(|d| d.eq_ignore_ascii_case(domain_rule))
    {
        sec.user_domains.push(domain_rule.to_string());
        changed = true;
    }
    let updated_sec_domains = sec.user_domains.clone();
    let linked_cond_id = sec.condition_refs.first().cloned();
    let allow_cond_mirror = sec.condition_expression.trim().is_empty()
        && !(sec.condition_operator.trim().eq_ignore_ascii_case("and")
            && sec.condition_refs.len() >= 2);
    let mut updated_cond_domains: Option<Vec<String>> = None;
    let mut sync_cond_id: Option<String> = None;

    if allow_cond_mirror
        && let Some(ref cid) = linked_cond_id
        && let Some(cond) = candidate.conditions.iter_mut().find(|c| c.id == *cid)
        && cond.enabled
        && !cond.is_composite()
        && !cond.invert
    {
        if !cond
            .domains
            .iter()
            .chain(cond.user_domains.iter())
            .any(|d| d.eq_ignore_ascii_case(domain_rule))
        {
            cond.user_domains.push(domain_rule.to_string());
            changed = true;
        }
        sync_cond_id = Some(cid.clone());
        updated_cond_domains = Some(cond.user_domains.clone());
    }

    if !changed {
        return Ok(None);
    }

    Ok(Some((
        updated_sec_domains,
        sync_cond_id,
        updated_cond_domains,
    )))
}

type BatchInsertDetailed = (Vec<(String, DomainInsertOutcome)>, Vec<(String, String)>);

fn stage_detected_domains_batch_detailed(
    candidate: &mut RouterStoreData,
    items: &[(String, String)],
) -> anyhow::Result<BatchInsertDetailed> {
    let mut touched_order: Vec<String> = Vec::new();
    let mut outcomes: HashMap<String, DomainInsertOutcome> = HashMap::new();
    let mut added_entries: Vec<(String, String)> = Vec::new();

    for (section_id, domain_rule) in items {
        if let Some(res) =
            insert_domain_into_section_and_linked_condition(candidate, section_id, domain_rule)?
        {
            added_entries.push((section_id.clone(), domain_rule.clone()));
            if !outcomes.contains_key(section_id) {
                touched_order.push(section_id.clone());
            }
            outcomes.insert(section_id.clone(), res);
        }
    }

    if added_entries.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    Ok((
        touched_order
            .into_iter()
            .filter_map(|id| outcomes.remove(&id).map(|o| (id, o)))
            .collect(),
        added_entries,
    ))
}

#[cfg(test)]
fn stage_detected_domains_batch_counted(
    candidate: &mut RouterStoreData,
    items: &[(String, String)],
) -> anyhow::Result<(Vec<(String, DomainInsertOutcome)>, usize)> {
    let (sync_list, added_entries) = stage_detected_domains_batch_detailed(candidate, items)?;
    Ok((sync_list, added_entries.len()))
}

#[cfg(test)]
fn stage_detected_domains_batch(
    candidate: &mut RouterStoreData,
    items: &[(String, String)],
) -> anyhow::Result<Vec<(String, DomainInsertOutcome)>> {
    stage_detected_domains_batch_counted(candidate, items).map(|(list, _)| list)
}

#[inline(never)]
fn clone_store_boxed(data: &RouterStoreData) -> Box<RouterStoreData> {
    Box::new(data.clone())
}

async fn commit_boxed_candidate(
    state: &Arc<AppState>,
    candidate: Box<RouterStoreData>,
) -> anyhow::Result<()> {
    Box::pin(transaction::commit_transaction_with_source(
        state,
        *candidate,
        "smart_detect",
    ))
    .await
    .map(|_| ())
}

fn format_smart_detect_added_event_message(
    sections: &[RoutingSection],
    added_entries: &[(String, String)],
) -> String {
    let mut unique_domains: Vec<String> = Vec::new();
    let mut unique_sections: Vec<String> = Vec::new();
    for (sec_id, dom) in added_entries {
        if !unique_domains.iter().any(|x| x.eq_ignore_ascii_case(dom)) {
            unique_domains.push(dom.clone());
        }
        let sec_label = sections
            .iter()
            .find(|s| s.id == *sec_id)
            .map(|s| {
                let lbl = s.label.trim();
                if lbl.is_empty() { s.id.as_str() } else { lbl }
            })
            .unwrap_or(sec_id.as_str());
        if !unique_sections.iter().any(|x| x == sec_label) {
            unique_sections.push(sec_label.to_string());
        }
    }
    let preview: String = unique_domains
        .iter()
        .take(10)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    let extra = unique_domains
        .len()
        .checked_sub(10)
        .filter(|&n| n > 0)
        .map(|n| format!(" (+{n})"))
        .unwrap_or_default();
    let sec_part = unique_sections.join(", ");
    format!(
        "добавлено доменов: {} ({preview}{extra}) — секция {sec_part}",
        added_entries.len()
    )
}

async fn apply_detected_domains_batch_with_count(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    items: &[(String, String)],
) -> anyhow::Result<(usize, usize)> {
    if items.is_empty() {
        return Ok((0, 0));
    }
    let mut candidate = {
        let guard = state.data.read().await;
        clone_store_boxed(&guard)
    };
    let (sync_list, added_entries) = stage_detected_domains_batch_detailed(&mut candidate, items)?;
    let added_domains = added_entries.len();
    if sync_list.is_empty() {
        return Ok((0, 0));
    }
    let event_msg = (added_domains > 0)
        .then(|| format_smart_detect_added_event_message(&candidate.sections, &added_entries));

    Box::pin(commit_boxed_candidate(state, candidate)).await?;
    if let Some(ref msg) = event_msg {
        state
            .live
            .write()
            .await
            .push_event("info", "smart_detect", msg);
    }
    if let Err(err) = Box::pin(core.apply_or_reload()).await {
        eprintln!("[tachyon] smart_detect apply_or_reload failed: {err:#}");
        state.live.write().await.push_event(
            "warn",
            "smart_detect",
            &format!("Перезагрузка ядра после smart_detect не выполнена: {err:#}"),
        );
    }
    Ok((sync_list.len(), added_domains))
}

pub(crate) async fn apply_detected_domains_batch(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    items: &[(String, String)],
) -> anyhow::Result<usize> {
    Box::pin(apply_detected_domains_batch_with_count(state, core, items))
        .await
        .map(|(sections, _)| sections)
}

async fn apply_detected_domain_to_section(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    section_id: &str,
    domain_rule: &str,
) -> anyhow::Result<bool> {
    apply_detected_domains_batch(
        state,
        core,
        &[(section_id.to_string(), domain_rule.to_string())],
    )
    .await
    .map(|n| n > 0)
}

fn registrable_zone_for(host: &str) -> String {
    expand_to_registrable_domain(host, true, &[])
}

fn next_backoff_secs(ladder: &[i64], step: u8) -> i64 {
    let idx = usize::from(step).min(ladder.len() - 1);
    ladder[idx]
}

fn parse_persisted_cooldowns(raw: &str, now_ts: i64) -> HashMap<String, CooldownEntry> {
    if let Ok(cache) = crate::store::from_json_str_via_value::<PersistedCooldownCache>(raw)
        && cache.v == 2
    {
        return cache
            .entries
            .into_iter()
            .filter(|(_, entry)| now_ts < entry.expires_at || now_ts < entry.decay_at)
            .take(MAX_COOLDOWNS)
            .collect();
    }
    if let Ok(legacy_map) = crate::store::from_json_str_via_value::<HashMap<String, i64>>(raw) {
        return legacy_map
            .into_iter()
            .filter_map(|(k, ts)| {
                let (expires_at, decay_at, neg_step) = if ts <= now_ts {
                    let exp = ts.saturating_add(COOLDOWN_SECS);
                    (exp, exp, 0)
                } else {
                    let exp = ts.min(now_ts.saturating_add(3600));
                    (exp, exp.saturating_add(NEGATIVE_BACKOFF_DECAY_SECS), 1)
                };
                (now_ts < expires_at).then_some((
                    k,
                    CooldownEntry {
                        expires_at,
                        decay_at,
                        neg_step,
                        kind: CooldownKind::DirectReachable,
                    },
                ))
            })
            .take(MAX_COOLDOWNS)
            .collect();
    }
    HashMap::new()
}

async fn load_cooldowns_once(
    st: &mut SmartDetectRuntimeState,
    cooldown_path: Option<&Path>,
    now: i64,
) {
    if st.cooldowns_loaded {
        return;
    }
    st.cooldowns_loaded = true;
    let Some(path) = cooldown_path else {
        return;
    };
    if let Ok(raw) = tokio::fs::read_to_string(path).await {
        st.cooldowns = parse_persisted_cooldowns(&raw, now);
    }
}

fn persist_cooldowns_tmpfs(entries: &HashMap<String, CooldownEntry>, cooldown_path: Option<&Path>) {
    if cfg!(windows) {
        return;
    }
    let Some(path) = cooldown_path else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let payload = PersistedCooldownCache {
        v: 2,
        entries: entries.clone(),
    };
    if let Ok(raw) = serde_json::to_string(&payload) {
        let _ = crypto_gen::write_file_if_changed(path, raw.as_bytes());
    }
}

fn trim_cooldowns_bounded(st: &mut SmartDetectRuntimeState, now_ts: i64) {
    if st.cooldowns.len() <= MAX_COOLDOWNS {
        return;
    }
    st.cooldowns
        .retain(|_, entry| now_ts < entry.expires_at || now_ts < entry.decay_at);
    while st.cooldowns.len() > MAX_COOLDOWNS {
        // Evict already-expired (false < true) then soonest-expiring entries first.
        let Some(victim) = st
            .cooldowns
            .iter()
            .min_by_key(|(_, entry)| (now_ts < entry.expires_at, entry.expires_at, entry.decay_at))
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        st.cooldowns.remove(&victim);
    }
}

fn trim_zone_unreach_bounded(st: &mut SmartDetectRuntimeState) {
    while st.zone_unreach_hits.len() > MAX_ZONE_UNREACH_HITS {
        let Some(oldest) = st
            .zone_unreach_hits
            .iter()
            .min_by_key(|(_, (_, ts))| *ts)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        st.zone_unreach_hits.remove(&oldest);
    }
}

fn insert_streak_bounded<'a>(
    streaks: &'a mut HashMap<String, CandidateStreak>,
    host: &str,
    now: i64,
) -> &'a mut CandidateStreak {
    if !streaks.contains_key(host)
        && streaks.len() >= MAX_STREAKS
        && let Some(victim) = streaks
            .iter()
            .min_by_key(|(_, s)| (s.failures, s.last_seen_unix))
            .map(|(k, _)| k.clone())
    {
        streaks.remove(&victim);
    }
    streaks.entry(host.to_string()).or_insert(CandidateStreak {
        first_fail_unix: now,
        last_seen_unix: now,
        failures: 0,
    })
}

#[derive(Debug, Clone, Copy)]
enum ProbeFeedback {
    Positive,
    DirectReachable,
    UnreachableEverywhere { targets_healthy: bool },
    ExcludedByRule,
    TransientError,
}

fn record_probe_feedback(
    st: &mut SmartDetectRuntimeState,
    host: &str,
    feedback: ProbeFeedback,
    now_ts: i64,
) {
    st.streaks.remove(host);
    let prev_active = st
        .cooldowns
        .get(host)
        .copied()
        .filter(|c| now_ts < c.decay_at);

    let entry = match feedback {
        ProbeFeedback::Positive => CooldownEntry {
            expires_at: now_ts.saturating_add(COOLDOWN_SECS),
            decay_at: now_ts.saturating_add(COOLDOWN_SECS),
            neg_step: 0,
            kind: CooldownKind::Positive,
        },
        ProbeFeedback::ExcludedByRule => CooldownEntry {
            expires_at: now_ts.saturating_add(EXCLUDED_RULE_COOLDOWN_SECS),
            decay_at: now_ts.saturating_add(EXCLUDED_RULE_COOLDOWN_SECS),
            neg_step: 0,
            kind: CooldownKind::ExcludedByRule,
        },
        ProbeFeedback::TransientError
        | ProbeFeedback::UnreachableEverywhere {
            targets_healthy: false,
        } => {
            let prev_step = prev_active.map(|c| c.neg_step).unwrap_or(0);
            let exp = now_ts.saturating_add(TRANSIENT_RETRY_SECS);
            CooldownEntry {
                expires_at: exp,
                decay_at: exp.saturating_add(NEGATIVE_BACKOFF_DECAY_SECS),
                neg_step: prev_step,
                kind: CooldownKind::TransientRetry,
            }
        }
        ProbeFeedback::DirectReachable => {
            let step = prev_active
                .filter(|c| c.kind != CooldownKind::Positive)
                .map(|c| c.neg_step)
                .unwrap_or(0);
            let cd = next_backoff_secs(NEGATIVE_DIRECT_BACKOFF_SECS, step);
            let next_step = step
                .saturating_add(1)
                .min((NEGATIVE_DIRECT_BACKOFF_SECS.len() - 1) as u8);
            let exp = now_ts.saturating_add(cd);
            CooldownEntry {
                expires_at: exp,
                decay_at: exp.saturating_add(NEGATIVE_BACKOFF_DECAY_SECS),
                neg_step: next_step,
                kind: CooldownKind::DirectReachable,
            }
        }
        ProbeFeedback::UnreachableEverywhere {
            targets_healthy: true,
        } => {
            let step = prev_active
                .filter(|c| c.kind != CooldownKind::Positive)
                .map(|c| c.neg_step)
                .unwrap_or(0);
            let cd = next_backoff_secs(NEGATIVE_UNREACH_BACKOFF_SECS, step);
            let next_step = step
                .saturating_add(1)
                .min((NEGATIVE_UNREACH_BACKOFF_SECS.len() - 1) as u8);
            let exp = now_ts.saturating_add(cd);

            let zone = registrable_zone_for(host);
            if !zone.is_empty() {
                let prev = st
                    .zone_unreach_hits
                    .get(&zone)
                    .copied()
                    .unwrap_or((0, now_ts));
                let hits = if now_ts.saturating_sub(prev.1) >= ZONE_UNREACH_WINDOW_SECS {
                    1
                } else {
                    prev.0.saturating_add(1)
                };
                st.zone_unreach_hits.insert(zone, (hits, now_ts));
                trim_zone_unreach_bounded(st);
            }

            CooldownEntry {
                expires_at: exp,
                decay_at: exp.saturating_add(NEGATIVE_BACKOFF_DECAY_SECS),
                neg_step: next_step,
                kind: CooldownKind::UnreachableEverywhere,
            }
        }
    };

    st.cooldowns.insert(host.to_string(), entry);
    trim_cooldowns_bounded(st, now_ts);
}

fn clear_negative_backoff_for_healthy_hosts(
    st: &mut SmartDetectRuntimeState,
    healthy_hosts: &[String],
    failing_hosts: &HashSet<String>,
) {
    for host in healthy_hosts {
        if failing_hosts.contains(host) {
            continue;
        }
        if let Some(entry) = st.cooldowns.get(host)
            && matches!(
                entry.kind,
                CooldownKind::DirectReachable
                    | CooldownKind::UnreachableEverywhere
                    | CooldownKind::TransientRetry
            )
        {
            st.cooldowns.remove(host);
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct SmartDetectTickContext {
    core_running: bool,
    wan_healthy: bool,
    dns_healthy: bool,
    targets_healthy: bool,
    config_fingerprint: u64,
    outbound_fingerprint: u64,
    wan_failover_switch_ts: i64,
}

fn observe_runtime_context(
    st: &mut SmartDetectRuntimeState,
    ctx: SmartDetectTickContext,
    now: i64,
) {
    let wan_recovered = st.last_wan_healthy == Some(false) && ctx.wan_healthy;
    let dns_recovered = st.last_dns_healthy == Some(false) && ctx.dns_healthy;
    let core_recovered = st.last_core_running == Some(false) && ctx.core_running;
    let targets_recovered = st.last_targets_healthy == Some(false) && ctx.targets_healthy;
    let wan_switched = st
        .last_wan_failover_switch_ts
        .is_some_and(|prev| prev != ctx.wan_failover_switch_ts);
    let config_changed = st
        .last_config_fingerprint
        .is_some_and(|prev| prev != ctx.config_fingerprint);
    let outbound_changed = st
        .last_outbound_fingerprint
        .is_some_and(|prev| prev != ctx.outbound_fingerprint);

    st.last_core_running = Some(ctx.core_running);
    st.last_wan_healthy = Some(ctx.wan_healthy);
    st.last_dns_healthy = Some(ctx.dns_healthy);
    st.last_targets_healthy = Some(ctx.targets_healthy);
    st.last_config_fingerprint = Some(ctx.config_fingerprint);
    st.last_outbound_fingerprint = Some(ctx.outbound_fingerprint);
    st.last_wan_failover_switch_ts = Some(ctx.wan_failover_switch_ts);

    if config_changed {
        st.cooldowns
            .retain(|_, entry| entry.kind == CooldownKind::Positive);
        st.zone_unreach_hits.clear();
        st.trs_match_cache.clear();
        st.network_epoch_resets = st.network_epoch_resets.saturating_add(1);
        return;
    }

    if wan_recovered || dns_recovered || core_recovered || wan_switched {
        // Expire negative cooldowns immediately while retaining `kind` for 1-cycle priority ordering
        // so fresh/direct-flaky hosts are probed ahead of persistently unreachable hosts.
        for entry in st.cooldowns.values_mut() {
            if matches!(
                entry.kind,
                CooldownKind::DirectReachable
                    | CooldownKind::UnreachableEverywhere
                    | CooldownKind::TransientRetry
            ) {
                entry.expires_at = now;
                entry.neg_step = 0;
            }
        }
        st.zone_unreach_hits.clear();
        st.network_epoch_resets = st.network_epoch_resets.saturating_add(1);
        return;
    }

    if targets_recovered || outbound_changed {
        for entry in st.cooldowns.values_mut() {
            if matches!(
                entry.kind,
                CooldownKind::UnreachableEverywhere | CooldownKind::TransientRetry
            ) {
                entry.expires_at = now;
                entry.neg_step = 0;
            }
        }
        st.zone_unreach_hits.clear();
        st.network_epoch_resets = st.network_epoch_resets.saturating_add(1);
    }
}

fn compute_smart_detect_config_fingerprint(data: &RouterStoreData) -> u64 {
    let mut h = DefaultHasher::new();
    data.settings.smart_detect_mode.hash(&mut h);
    data.settings.smart_detect_expand_to_root.hash(&mut h);
    data.settings.smart_detect_section.hash(&mut h);
    data.settings.smart_detect_sections.hash(&mut h);
    data.settings.smart_detect_exclude.hash(&mut h);
    data.settings.smart_detect_exclude_lists.hash(&mut h);
    data.settings.smart_detect_exclude_clients.hash(&mut h);
    data.settings.smart_detect_exclude_ips.hash(&mut h);
    data.settings.smart_detect_tcp_ports_enabled.hash(&mut h);
    data.settings.smart_detect_tcp_ports.hash(&mut h);
    data.settings.smart_detect_ip_port_rules.hash(&mut h);
    data.settings.rulesets_dir.hash(&mut h);
    for sec in &data.sections {
        sec.id.hash(&mut h);
        sec.enabled.hash(&mut h);
        sec.action.hash(&mut h);
        sec.connection_type.hash(&mut h);
        sec.condition_refs.hash(&mut h);
        sec.outbound_source_refs.hash(&mut h);
        sec.outbound_group_ref.hash(&mut h);
        sec.outbound_group_refs.hash(&mut h);
        sec.section_refs.hash(&mut h);
        sec.balancer_refs.hash(&mut h);
        sec.interfaces.hash(&mut h);
        sec.output_interface.hash(&mut h);
        sec.community_lists.hash(&mut h);
        sec.domains.hash(&mut h);
        sec.exclude_domains.hash(&mut h);
        // Deliberately omit `user_domains` so Smart Detect's own rule additions do not wipe backoff.
    }
    for cond in &data.conditions {
        cond.id.hash(&mut h);
        cond.enabled.hash(&mut h);
        cond.invert.hash(&mut h);
        cond.community_lists.hash(&mut h);
        cond.domains.hash(&mut h);
        cond.exclude_domains.hash(&mut h);
    }
    for src in &data.outbound_sources {
        src.id.hash(&mut h);
        src.enabled.hash(&mut h);
        src.source_type.hash(&mut h);
        src.cached_nodes.len().hash(&mut h);
    }
    for grp in &data.outbound_groups {
        grp.id.hash(&mut h);
        grp.enabled.hash(&mut h);
        grp.primary_refs.hash(&mut h);
        grp.backup_refs.hash(&mut h);
        grp.source_refs.hash(&mut h);
    }
    for bal in &data.balancers {
        bal.id.hash(&mut h);
        bal.enabled.hash(&mut h);
        bal.balancer_type.hash(&mut h);
        bal.mode.hash(&mut h);
    }
    h.finish()
}

fn is_outbound_entry_healthy(e: &crate::store::OutboundHealthEntry) -> bool {
    e.wg_up != Some(false)
        && !(e.dial_fail > e.dial_ok && (!e.last_err_class.trim().is_empty() || e.dial_fail >= 3))
}

fn is_probe_pair_outbound_degraded(
    sec_tag: &str,
    probe_tag: &str,
    outbound_health: &[crate::store::OutboundHealthEntry],
) -> bool {
    outbound_health
        .iter()
        .any(|e| (e.tag == probe_tag || e.tag == sec_tag) && !is_outbound_entry_healthy(e))
}

struct ProbeCandidateResult<'a> {
    section_id: &'a str,
    outbound_tag: &'a str,
    delay_ms: Option<u64>,
    degraded: bool,
}

/// Prefer the first working non-degraded section when multiple targets are configured,
/// falling back to the first working section if all working targets are degraded.
fn select_preferred_probe_match<'a>(
    results: &[ProbeCandidateResult<'a>],
    allow_degraded_avoidance: bool,
) -> Option<(&'a str, &'a str, u64)> {
    let mut first_working: Option<(&'a str, &'a str, u64)> = None;
    for item in results {
        let Some(d_ms) = item.delay_ms else {
            continue;
        };
        if first_working.is_none() {
            first_working = Some((item.section_id, item.outbound_tag, d_ms));
        }
        if !allow_degraded_avoidance || !item.degraded {
            return Some((item.section_id, item.outbound_tag, d_ms));
        }
    }
    first_working
}

fn summarize_outbound_health(entries: &[crate::store::OutboundHealthEntry]) -> (bool, u64) {
    let mut h = DefaultHasher::new();
    let mut proxy_count = 0usize;
    let mut healthy_proxy_count = 0usize;
    for e in entries {
        let tag_low = e.tag.trim().to_ascii_lowercase();
        let kind_low = e.kind.trim().to_ascii_lowercase();
        if is_direct_outbound_tag(&tag_low)
            || matches!(tag_low.as_str(), "block" | "reject" | "dns" | "dns-out")
            || matches!(
                kind_low.as_str(),
                "direct" | "block" | "reject" | "dns" | "desync"
            )
        {
            continue;
        }
        proxy_count += 1;
        e.tag.hash(&mut h);
        e.selected.hash(&mut h);
        if is_outbound_entry_healthy(e) {
            healthy_proxy_count += 1;
        }
    }
    let targets_healthy = proxy_count == 0 || healthy_proxy_count > 0;
    (targets_healthy, h.finish())
}

fn read_wan_failover_switch_ts(enabled: bool) -> i64 {
    if !enabled {
        return 0;
    }
    let path = crate::store::runtime_state_dir().join("wan_failover_state.json");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|val| val.get("last_switch_ts").and_then(Value::as_i64))
        .unwrap_or(0)
}

fn record_event(st: &mut SmartDetectRuntimeState, ev: SmartDetectEvent) {
    st.recent_events.push(ev);
    if st.recent_events.len() > MAX_RECENT_EVENTS {
        let drop_n = st.recent_events.len() - MAX_RECENT_EVENTS;
        st.recent_events.drain(0..drop_n);
    }
}

/// Probe a single domain against `direct` and the resolved Smart Detect target sections.
/// When `apply` is `true` and the domain fails directly while succeeding via a target section,
/// adds the normalized rule to that target section and reloads `tachyon-core`.
pub async fn probe_single_domain(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    raw_domain: &str,
    apply: bool,
) -> anyhow::Result<SmartDetectProbeOutcome> {
    Box::pin(probe_single_domain_inner(
        state,
        core,
        raw_domain,
        apply,
        runtime_state(),
    ))
    .await
}

async fn probe_single_domain_inner(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    raw_domain: &str,
    apply: bool,
    rt_lock: &RwLock<SmartDetectRuntimeState>,
) -> anyhow::Result<SmartDetectProbeOutcome> {
    let Some(domain) = normalize_candidate_host(raw_domain) else {
        anyhow::bail!("Некорректное или локальное доменное имя: '{raw_domain}'");
    };
    let data = {
        let guard = state.data.read().await;
        clone_store_boxed(&guard)
    };
    let targets = resolve_target_sections(&data);
    if targets.is_empty() {
        anyhow::bail!("Нет активных прокси-секций для проверки Smart Detect");
    }

    let tag_map = config_gen::resolve_section_outbound_tags(&data);
    let mut raw_pairs: Vec<(String, String)> = Vec::new();
    let mut raw_tags: Vec<String> = Vec::new();
    for sec_id in &targets {
        if let Some(tag) = tag_map.get(sec_id)
            && !tag.is_empty()
            && !is_direct_outbound_tag(tag)
            && !tag.eq_ignore_ascii_case("block")
        {
            raw_pairs.push((sec_id.clone(), tag.clone()));
            if !raw_tags.contains(tag) {
                raw_tags.push(tag.clone());
            }
        }
    }
    if raw_pairs.is_empty() {
        anyhow::bail!("Выбранные целевые секции не имеют активного outbound в tachyon-core");
    }

    let leaf_map = Box::pin(resolve_live_leaf_outbounds(core, &raw_tags)).await;
    let mut probe_pairs: Vec<(String, String, String)> = Vec::new();
    let mut names = vec!["direct".to_string()];
    for (sec_id, sec_tag) in raw_pairs {
        let probe_tag = leaf_map
            .get(&sec_tag)
            .cloned()
            .unwrap_or_else(|| sec_tag.clone());
        if probe_tag.trim().is_empty()
            || is_direct_outbound_tag(&probe_tag)
            || probe_tag.eq_ignore_ascii_case("block")
        {
            continue;
        }
        probe_pairs.push((sec_id, sec_tag, probe_tag.clone()));
        if !names.contains(&probe_tag) {
            names.push(probe_tag);
        }
    }
    if probe_pairs.is_empty() {
        anyhow::bail!("Выбранные целевые секции не имеют активного outbound в tachyon-core");
    }

    let allow_degraded_avoidance =
        probe_pairs.len() > 1 && data.settings.smart_detect_section.trim().is_empty();
    let outbound_health = if allow_degraded_avoidance {
        state.live.read().await.outbound_health.clone()
    } else {
        Vec::new()
    };

    let batch = Box::pin(run_delay_batch_probe(core, &domain, &names, 5000)).await?;
    let mut direct_ms = delay_from_batch(&batch, "direct");

    // Always confirm an apparent direct failure with a second short probe so transient
    // handshake/packet jitter on reachable sites cannot poison routing lists.
    if direct_ms.is_none() {
        tokio::time::sleep(Duration::from_millis(1200)).await;
        if let Ok(recheck) = Box::pin(run_delay_batch_probe(
            core,
            &domain,
            &["direct".to_string()],
            4000,
        ))
        .await
        {
            direct_ms = delay_from_batch(&recheck, "direct");
        }
    }

    let mut tested_sections = Vec::new();
    let mut candidate_results = Vec::with_capacity(probe_pairs.len());
    for (sec_id, sec_tag, probe_tag) in &probe_pairs {
        let ms = delay_from_batch(&batch, probe_tag);
        let degraded = allow_degraded_avoidance
            && is_probe_pair_outbound_degraded(sec_tag, probe_tag, &outbound_health);
        tested_sections.push(json!({
            "section_id": sec_id,
            "outbound_tag": sec_tag,
            "resolved_outbound": probe_tag,
            "ok": ms.is_some(),
            "delay_ms": ms,
            "degraded": degraded,
        }));
        candidate_results.push(ProbeCandidateResult {
            section_id: sec_id.as_str(),
            outbound_tag: probe_tag.as_str(),
            delay_ms: ms,
            degraded,
        });
    }
    let winner = select_preferred_probe_match(&candidate_results, allow_degraded_avoidance);
    let matched_section = winner.map(|(sec_id, _, _)| sec_id.to_string());
    let matched_outbound = winner.map(|(_, ob, _)| ob.to_string());
    let proxy_ms = winner.map(|(_, _, ms)| ms);

    let expansion_guards = collect_expansion_exclusion_rules(&data, &targets);
    let mut saved_rule = expand_to_registrable_domain(
        &domain,
        data.settings.smart_detect_expand_to_root,
        &expansion_guards,
    );

    if direct_ms.is_none() && matched_section.is_some() && saved_rule != domain {
        // Never expand a failing subdomain (e.g. a dead tracker host) onto a root domain
        // that is either directly reachable itself or covered by an exclusion list.
        let expanded_excluded = is_domain_excluded_or_routed(&saved_rule, &data)
            || Box::pin(domain_matches_exclusion_trs_lists_with_rt(
                core,
                &saved_rule,
                &data,
                rt_lock,
            ))
            .await;
        if expanded_excluded {
            saved_rule = domain.clone();
        } else if let Ok(root_probe) = Box::pin(run_delay_batch_probe(
            core,
            &saved_rule,
            &["direct".to_string()],
            4000,
        ))
        .await
            && delay_from_batch(&root_probe, "direct").is_some()
        {
            saved_rule = domain.clone();
        }
    }

    let mut exclude_reason = if let Some(reason) = explain_domain_exclusion(&domain, &data) {
        Some(reason)
    } else if let Some(reason) = explain_domain_exclusion(&saved_rule, &data) {
        Some(reason)
    } else if let Some(reason) = Box::pin(explain_exclusion_trs_match_with_rt(
        core, &domain, &data, rt_lock,
    ))
    .await
    {
        Some(reason)
    } else if saved_rule != domain {
        Box::pin(explain_exclusion_trs_match_with_rt(
            core,
            &saved_rule,
            &data,
            rt_lock,
        ))
        .await
    } else {
        None
    };

    if exclude_reason.is_none() && direct_ms.is_none() && matched_section.is_some() {
        exclude_reason = Box::pin(explain_route_check_ip_exclusion(core, &domain, &data)).await;
    }

    let (verdict, applied) = if direct_ms.is_some() {
        ("direct_reachable".to_string(), false)
    } else if exclude_reason.is_some() {
        ("excluded_by_rule".to_string(), false)
    } else if let Some(ref sec_id) = matched_section {
        if apply {
            let added = Box::pin(apply_detected_domain_to_section(
                state,
                core,
                sec_id,
                &saved_rule,
            ))
            .await?;
            let mut rt = rt_lock.write().await;
            record_event(
                &mut rt,
                SmartDetectEvent {
                    timestamp: unix_now_secs(),
                    domain: domain.clone(),
                    saved_rule: saved_rule.clone(),
                    section_id: sec_id.clone(),
                    action: if added {
                        "added".to_string()
                    } else {
                        "already_present".to_string()
                    },
                    detail: format!(
                        "Прямой доступ не прошёл; подтверждено через '{sec_id}' ({} мс)",
                        proxy_ms.unwrap_or(0)
                    ),
                },
            );
            (
                if added {
                    "added".to_string()
                } else {
                    "already_present".to_string()
                },
                added,
            )
        } else {
            ("proxy_confirmed".to_string(), false)
        }
    } else {
        ("unreachable_everywhere".to_string(), false)
    };

    Ok(SmartDetectProbeOutcome {
        domain,
        saved_rule,
        direct_ok: direct_ms.is_some(),
        direct_ms,
        matched_section,
        matched_outbound,
        proxy_ms,
        tested_sections,
        verdict,
        exclude_reason,
        applied,
    })
}

async fn record_removed_domain_cooldown(
    rt_lock: &RwLock<SmartDetectRuntimeState>,
    domain: &str,
    now: i64,
    cooldown_path: Option<&Path>,
) {
    let snap = {
        let mut rt = rt_lock.write().await;
        load_cooldowns_once(&mut rt, cooldown_path, now).await;
        record_probe_feedback(&mut rt, domain, ProbeFeedback::DirectReachable, now);
        rt.cooldowns.clone()
    };
    persist_cooldowns_tmpfs(&snap, cooldown_path);
}

/// Remove an auto-detected domain from a section (and optionally add it to `smart_detect_exclude`).
pub async fn remove_detected_domain(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    section_id: &str,
    raw_domain: &str,
    add_to_exclude: bool,
) -> anyhow::Result<Value> {
    let target_dom = raw_domain.trim().to_ascii_lowercase();
    if target_dom.is_empty() {
        anyhow::bail!("Домен не указан");
    }

    let mut candidate = {
        let guard = state.data.read().await;
        clone_store_boxed(&guard)
    };
    let mut removed = false;
    let mut updated_sec_domains: Option<Vec<String>> = None;
    let mut linked_cond_ids: Vec<String> = Vec::new();
    let mut updated_cond_domains: Vec<(String, Vec<String>)> = Vec::new();

    if let Some(sec) = candidate.sections.iter_mut().find(|s| s.id == section_id) {
        let before = sec.user_domains.len();
        sec.user_domains
            .retain(|d| !d.trim().eq_ignore_ascii_case(&target_dom));
        if sec.user_domains.len() != before {
            removed = true;
        }
        updated_sec_domains = Some(sec.user_domains.clone());
        linked_cond_ids = sec.condition_refs.clone();
    }

    for cid in &linked_cond_ids {
        if let Some(cond) = candidate.conditions.iter_mut().find(|c| c.id == *cid) {
            let before = cond.user_domains.len();
            cond.user_domains
                .retain(|d| !d.trim().eq_ignore_ascii_case(&target_dom));
            if cond.user_domains.len() != before {
                removed = true;
                updated_cond_domains.push((cid.clone(), cond.user_domains.clone()));
            }
        }
    }

    let mut excluded_added = false;
    let mut updated_excludes: Option<Vec<String>> = None;
    if add_to_exclude {
        let rule = expand_to_registrable_domain(
            &target_dom,
            candidate.settings.smart_detect_expand_to_root,
            &candidate.settings.smart_detect_exclude,
        );
        if !candidate
            .settings
            .smart_detect_exclude
            .iter()
            .any(|e| e.trim().eq_ignore_ascii_case(&rule))
        {
            candidate.settings.smart_detect_exclude.push(rule);
            excluded_added = true;
        }
        updated_excludes = Some(candidate.settings.smart_detect_exclude.clone());
    }

    if removed || excluded_added {
        Box::pin(commit_boxed_candidate(state, candidate)).await?;
        let _ = (updated_sec_domains, updated_cond_domains, updated_excludes);
        if let Err(err) = Box::pin(core.apply_or_reload()).await {
            eprintln!("[tachyon] smart_detect apply_or_reload failed: {err:#}");
            state.live.write().await.push_event(
                "warn",
                "smart_detect",
                &format!("Перезагрузка ядра после smart_detect не выполнена: {err:#}"),
            );
        }
    }

    if removed && !add_to_exclude {
        record_removed_domain_cooldown(
            runtime_state(),
            &target_dom,
            unix_now_secs(),
            Some(Path::new(TMPFS_COOLDOWN_PATH)),
        )
        .await;
    }

    Ok(json!({
        "ok": true,
        "section_id": section_id,
        "domain": target_dom,
        "removed": removed,
        "excluded": excluded_added,
    }))
}

fn record_skip(rt: &mut SmartDetectRuntimeState, item: SmartDetectSkipRecord) {
    if let Some(existing) = rt
        .recent_skips
        .iter_mut()
        .find(|s| s.target == item.target && s.port == item.port && s.reason == item.reason)
    {
        existing.timestamp = item.timestamp;
        existing.detail = item.detail;
        return;
    }
    rt.recent_skips.push(item);
    if rt.recent_skips.len() > MAX_RECENT_EVENTS {
        let drop_n = rt.recent_skips.len() - MAX_RECENT_EVENTS;
        rt.recent_skips.drain(0..drop_n);
    }
}

pub fn is_lan_or_non_routable_ip(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || (o[0] == 100 && (o[1] & 0xc0) == 64)
                || (o[0] == 198 && (o[1] & 0xfe) == 18)
                || (o[0] == 192 && o[1] == 0 && o[2] == 2)
                || (o[0] == 198 && o[1] == 51 && o[2] == 100)
                || (o[0] == 203 && o[1] == 0 && o[2] == 113)
        }
        IpAddr::V6(v6) => {
            let s = v6.segments();
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (s[0] & 0xffc0) == 0xfe80
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] == 0x2001 && s[1] == 0x0db8)
        }
    }
}

fn ip_matches_exclude_entry(ip: IpAddr, raw: &str) -> bool {
    let tok = raw.trim();
    if tok.is_empty() {
        return false;
    }
    let ip = ip.to_canonical();
    if let Some((net_s, prefix_s)) = tok.split_once('/') {
        let Ok(net) = net_s.trim().parse::<IpAddr>() else {
            return false;
        };
        let Ok(prefix) = prefix_s.trim().parse::<u8>() else {
            return false;
        };
        match (ip, net.to_canonical()) {
            (IpAddr::V4(a), IpAddr::V4(b)) if prefix <= 32 => {
                let mask = if prefix == 0 {
                    0
                } else {
                    u32::MAX << (32 - prefix)
                };
                (u32::from(a) & mask) == (u32::from(b) & mask)
            }
            (IpAddr::V6(a), IpAddr::V6(b)) if prefix <= 128 => {
                let mask = if prefix == 0 {
                    0
                } else {
                    u128::MAX << (128 - prefix)
                };
                (u128::from(a) & mask) == (u128::from(b) & mask)
            }
            _ => false,
        }
    } else {
        tok.parse::<IpAddr>()
            .is_ok_and(|parsed| parsed.to_canonical() == ip)
    }
}

fn parse_destination_ip(entry: &Value) -> Option<IpAddr> {
    if let Some(s) = entry.get("dst_ip").and_then(Value::as_str)
        && let Ok(ip) = s.trim().parse::<IpAddr>()
    {
        return Some(ip.to_canonical());
    }
    let dest = entry.get("destination").and_then(Value::as_str)?.trim();
    let host = if let Some(rest) = dest.strip_prefix('[') {
        rest.split_once(']')?.0
    } else if dest.matches(':').count() == 1 {
        dest.rsplit_once(':')?.0
    } else {
        dest
    };
    host.trim()
        .parse::<IpAddr>()
        .ok()
        .map(|ip| ip.to_canonical())
}

pub fn extract_direct_tcp_port_candidates(
    anomalies: Option<&Value>,
    flight: Option<&Value>,
    allowed_ports: &[u16],
) -> Vec<TcpPortCandidate> {
    let allowed: HashSet<u16> = allowed_ports.iter().copied().collect();
    if allowed.is_empty() {
        return Vec::new();
    }
    let mut ip_domains: HashMap<IpAddr, HashSet<String>> = HashMap::new();
    let entries = flight
        .and_then(|v| v.get("records").or_else(|| v.get("entries")))
        .and_then(Value::as_array);
    if let Some(records) = entries {
        for e in records {
            if let (Some(ip), Some(host)) = (
                parse_destination_ip(e),
                e.get("host")
                    .and_then(Value::as_str)
                    .and_then(normalize_candidate_host),
            ) {
                ip_domains.entry(ip).or_default().insert(host);
            }
        }
    }
    let mut out = Vec::new();
    let mut seen: HashSet<(String, u16)> = HashSet::new();
    if let Some(records) = entries {
        for e in records {
            let outbound = e.get("outbound").and_then(Value::as_str).unwrap_or("");
            if !is_direct_outbound_tag(outbound) {
                continue;
            }
            if let Some(net) = e
                .get("network")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                && !net.eq_ignore_ascii_case("tcp")
            {
                continue;
            }
            let status = e.get("status").and_then(Value::as_str).unwrap_or("");
            let err_kind = e.get("error_kind").and_then(Value::as_str).unwrap_or("");
            let is_failure = !err_kind.trim().is_empty()
                || matches!(
                    status.trim().to_ascii_lowercase().as_str(),
                    "error" | "failed" | "timeout"
                );
            if !is_failure {
                continue;
            }
            let Some(port_u64) = e
                .get("port")
                .and_then(Value::as_u64)
                .filter(|&p| p > 0)
                .or_else(|| e.get("dst_port").and_then(Value::as_u64).filter(|&p| p > 0))
                .or_else(|| {
                    e.get("destination")
                        .and_then(Value::as_str)
                        .and_then(parse_destination_port)
                })
            else {
                continue;
            };
            let Ok(port) = u16::try_from(port_u64) else {
                continue;
            };
            if !allowed.contains(&port) {
                continue;
            }
            let host = e
                .get("host")
                .and_then(Value::as_str)
                .and_then(normalize_candidate_host);
            let ip = parse_destination_ip(e);
            let Some(key_target) = host.clone().or_else(|| ip.map(|a| a.to_string())) else {
                continue;
            };
            if !seen.insert((key_target, port)) {
                continue;
            }
            let shared_ip_domains = ip.and_then(|a| ip_domains.get(&a)).map_or(0, HashSet::len);
            out.push(TcpPortCandidate {
                host,
                ip,
                port,
                shared_ip_domains,
            });
        }
    }
    if let Some(hosts) = anomalies
        .and_then(|v| v.get("hosts"))
        .and_then(Value::as_array)
    {
        for item in hosts {
            let Some(port_u64) = item.get("port").and_then(Value::as_u64) else {
                continue;
            };
            let Ok(port) = u16::try_from(port_u64) else {
                continue;
            };
            if !allowed.contains(&port) {
                continue;
            }
            let raw_h = item.get("host").and_then(Value::as_str).unwrap_or("");
            let host = normalize_candidate_host(raw_h);
            let ip = raw_h
                .trim()
                .parse::<IpAddr>()
                .ok()
                .map(|a| a.to_canonical());
            let Some(key_target) = host.clone().or_else(|| ip.map(|a| a.to_string())) else {
                continue;
            };
            if !seen.insert((key_target, port)) {
                continue;
            }
            let shared_ip_domains = ip.and_then(|a| ip_domains.get(&a)).map_or(0, HashSet::len);
            out.push(TcpPortCandidate {
                host,
                ip,
                port,
                shared_ip_domains,
            });
        }
    }
    out
}

pub fn classify_tcp_port_candidate_skip(
    cand: &TcpPortCandidate,
    allow_ip_port_rules: bool,
    excluded_ips: &[String],
) -> Option<(&'static str, String)> {
    if let Some(ip) = cand.ip {
        if is_lan_or_non_routable_ip(ip) {
            return Some((
                "lan_or_non_routable",
                format!("Локальный или немаршрутизируемый IP {ip}"),
            ));
        }
        if excluded_ips
            .iter()
            .any(|ex| ip_matches_exclude_entry(ip, ex))
        {
            return Some((
                "excluded_ip",
                format!("IP {ip} входит в исключения Smart Detect Plus"),
            ));
        }
    }
    if cand.host.is_none() {
        if !allow_ip_port_rules {
            return Some((
                "ip_port_rules_disabled",
                "Правила IP:порт отключены в настройках".to_string(),
            ));
        }
        if cand.shared_ip_domains > 1 {
            return Some((
                "shared_ip_guard",
                format!(
                    "Общий IP используется {} доменами; правило IP:порт пропущено",
                    cand.shared_ip_domains
                ),
            ));
        }
    }
    None
}

async fn probe_tcp_port_direct(target_host_or_ip: &str, port: u16, timeout: Duration) -> bool {
    use tokio::io::AsyncReadExt;
    let deadline = tokio::time::Instant::now() + timeout;
    let target_addr = if target_host_or_ip.contains(':') && !target_host_or_ip.starts_with('[') {
        format!("[{target_host_or_ip}]:{port}")
    } else {
        format!("{target_host_or_ip}:{port}")
    };
    let conn = tokio::time::timeout_at(
        deadline,
        crate::net_stack::connect_tcp_bypass_host(&target_addr),
    )
    .await;
    let Ok(Ok(mut stream)) = conn else {
        return false;
    };
    if port != 22 {
        return true;
    }
    let mut buf = [0u8; 16];
    matches!(
        tokio::time::timeout_at(deadline, stream.read(&mut buf)).await,
        Ok(Ok(n)) if n >= 4 && buf[..n].starts_with(b"SSH-")
    )
}

async fn probe_tcp_port_via_http_connect(
    proxy_port: u16,
    target_host_or_ip: &str,
    port: u16,
    timeout: Duration,
) -> bool {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let deadline = tokio::time::Instant::now() + timeout;
    let conn = tokio::time::timeout_at(
        deadline,
        tokio::net::TcpStream::connect(("127.0.0.1", proxy_port)),
    )
    .await;
    let Ok(Ok(mut stream)) = conn else {
        return false;
    };
    let host_hdr = if target_host_or_ip.contains(':') && !target_host_or_ip.starts_with('[') {
        format!("[{target_host_or_ip}]")
    } else {
        target_host_or_ip.to_string()
    };
    let req = format!("CONNECT {host_hdr}:{port} HTTP/1.1\r\nHost: {host_hdr}:{port}\r\n\r\n");
    if tokio::time::timeout_at(deadline, stream.write_all(req.as_bytes()))
        .await
        .is_err()
    {
        return false;
    }
    let mut resp = Vec::with_capacity(256);
    let mut chunk = [0u8; 256];
    let mut header_end = None;
    while resp.len() < 2048 {
        match tokio::time::timeout_at(deadline, stream.read(&mut chunk)).await {
            Ok(Ok(0)) | Ok(Err(_)) | Err(_) => return false,
            Ok(Ok(n)) => {
                resp.extend_from_slice(&chunk[..n]);
                if let Some(pos) = resp.windows(4).position(|w| w == b"\r\n\r\n") {
                    header_end = Some(pos + 4);
                    break;
                }
            }
        }
    }
    let Some(end_idx) = header_end else {
        return false;
    };
    let head = String::from_utf8_lossy(&resp[..end_idx]);
    let status_line = head.lines().next().unwrap_or("");
    if !status_line.contains(" 200") {
        return false;
    }
    if port != 22 {
        return true;
    }
    let mut banner = resp[end_idx..].to_vec();
    while banner.len() < 4 {
        match tokio::time::timeout_at(deadline, stream.read(&mut chunk)).await {
            Ok(Ok(0)) | Ok(Err(_)) | Err(_) => return false,
            Ok(Ok(n)) => banner.extend_from_slice(&chunk[..n]),
        }
    }
    banner.starts_with(b"SSH-")
}

async fn apply_detected_port_rules_batch(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    items: &[(String, String)],
) -> anyhow::Result<usize> {
    if items.is_empty() {
        return Ok(0);
    }
    let mut candidate = {
        let guard = state.data.read().await;
        clone_store_boxed(&guard)
    };
    let mut added = 0usize;
    for (sec_id, rule) in items {
        if let Some(sec) = candidate.sections.iter_mut().find(|s| s.id == *sec_id)
            && !sec.user_port_rules.iter().any(|r| r == rule)
            && sec.user_port_rules.len() < MAX_SECTION_USER_DOMAINS
        {
            sec.user_port_rules.push(rule.clone());
            added += 1;
        }
    }
    if added == 0 {
        return Ok(0);
    }
    Box::pin(commit_boxed_candidate(state, candidate)).await?;
    let _ = Box::pin(core.apply_or_reload()).await;
    Ok(added)
}

/// Snapshot of Smart Detect 2.0 configuration, resolved target sections, learned domains, and runtime status.
pub async fn get_status(state: &Arc<AppState>) -> Value {
    let data = Box::new(state.data.read().await.clone());
    let rt = runtime_state().read().await;
    let resolved_targets = resolve_target_sections(&data);
    let eligible_sections = list_eligible_sections(&data);

    let mut detected_domains = Vec::new();
    for sec in &data.sections {
        for d in &sec.user_domains {
            let trimmed = d.trim();
            if !trimmed.is_empty() {
                detected_domains.push(json!({
                    "domain": trimmed,
                    "section_id": sec.id,
                    "section_label": if sec.label.trim().is_empty() { &sec.id } else { &sec.label },
                }));
            }
        }
    }

    let now = unix_now_secs();
    let active_cooldowns = rt
        .cooldowns
        .values()
        .filter(|entry| now < entry.expires_at)
        .count();
    let (auto_adds_10m, auto_adds_24h) = auto_apply_counts(&rt, now);

    json!({
        "ok": true,
        "enabled": data.settings.smart_detect,
        "mode": data.settings.smart_detect_mode,
        "target_section": data.settings.smart_detect_section,
        "configured_sections": data.settings.smart_detect_sections,
        "resolved_targets": resolved_targets,
        "eligible_sections": eligible_sections,
        "expand_to_root": data.settings.smart_detect_expand_to_root,
        "exclude": data.settings.smart_detect_exclude,
        "exclude_lists": data.settings.smart_detect_exclude_lists,
        "tcp_ports_enabled": data.settings.smart_detect_tcp_ports_enabled,
        "tcp_ports": normalize_smart_detect_tcp_ports(&data.settings.smart_detect_tcp_ports),
        "ip_port_rules": data.settings.smart_detect_ip_port_rules,
        "persistent": data.settings.ai_persistent_smart_detect,
        "last_tick_unix": rt.last_tick_unix,
        "paused_reason": rt.paused_reason,
        "tracked_candidates": rt.streaks.len(),
        "cooldown_entries": active_cooldowns,
        "backoff_entries": rt.cooldowns.len(),
        "dead_zone_entries": rt.zone_unreach_hits.len(),
        "trs_cache_entries": rt.trs_match_cache.len(),
        "auto_adds_10m": auto_adds_10m,
        "auto_adds_24h": auto_adds_24h,
        "auto_adds_10m_limit": MAX_AUTO_ADDS_PER_10M,
        "auto_adds_24h_limit": MAX_AUTO_ADDS_PER_24H,
        "section_user_domains_limit": MAX_SECTION_USER_DOMAINS,
        "storm_guard_trips": rt.storm_guard_trips,
        "canary_blocked_batches": rt.canary_blocked_batches,
        "section_cap_blocks": rt.section_cap_blocks,
        "adaptive_suppressed_probes": rt.adaptive_suppressed_probes,
        "network_epoch_resets": rt.network_epoch_resets,
        "recent_events": rt.recent_events,
        "recent_skips": rt.recent_skips,
        "detected_domains": detected_domains,
    })
}

/// Build the read-only store subset used by the 30-second Smart Detect worker.
/// Omit cached nodes and all unrelated config collections.
#[inline(never)]
fn snapshot_smart_detect_tick_store(data: &RouterStoreData) -> Box<RouterStoreData> {
    let mut snap = Box::new(RouterStoreData::default());
    snap.settings.rulesets_dir = data.settings.rulesets_dir.clone();
    snap.settings.smart_detect_expand_to_root = data.settings.smart_detect_expand_to_root;
    snap.settings.smart_detect_section = data.settings.smart_detect_section.clone();
    snap.settings.smart_detect_sections = data.settings.smart_detect_sections.clone();
    snap.settings.smart_detect_exclude = data.settings.smart_detect_exclude.clone();
    snap.settings.smart_detect_exclude_lists = data.settings.smart_detect_exclude_lists.clone();
    snap.settings.smart_detect_exclude_clients = data.settings.smart_detect_exclude_clients.clone();
    snap.settings.smart_detect_exclude_ips = data.settings.smart_detect_exclude_ips.clone();
    snap.settings.smart_detect_tcp_ports_enabled = data.settings.smart_detect_tcp_ports_enabled;
    snap.settings.smart_detect_tcp_ports = data.settings.smart_detect_tcp_ports.clone();
    snap.settings.smart_detect_ip_port_rules = data.settings.smart_detect_ip_port_rules;
    snap.sections = data
        .sections
        .iter()
        .map(|sec| RoutingSection {
            id: sec.id.clone(),
            enabled: sec.enabled,
            action: sec.action.clone(),
            connection_type: sec.connection_type.clone(),
            condition_refs: sec.condition_refs.clone(),
            outbound_source_refs: sec.outbound_source_refs.clone(),
            section_refs: sec.section_refs.clone(),
            balancer_refs: sec.balancer_refs.clone(),
            outbound_group_ref: sec.outbound_group_ref.clone(),
            outbound_group_refs: sec.outbound_group_refs.clone(),
            interfaces: sec.interfaces.clone(),
            output_interface: sec.output_interface.clone(),
            community_lists: sec.community_lists.clone(),
            domains: sec.domains.clone(),
            user_domains: sec.user_domains.clone(),
            user_port_rules: sec.user_port_rules.clone(),
            exclude_domains: sec.exclude_domains.clone(),
            ..Default::default()
        })
        .collect();
    snap.conditions = data
        .conditions
        .iter()
        .map(|cond| crate::store::TrafficCondition {
            id: cond.id.clone(),
            community_lists: cond.community_lists.clone(),
            domains: cond.domains.clone(),
            user_domains: cond.user_domains.clone(),
            exclude_domains: cond.exclude_domains.clone(),
            ..Default::default()
        })
        .collect();
    snap.outbound_sources = data
        .outbound_sources
        .iter()
        .map(|src| OutboundSource {
            id: src.id.clone(),
            enabled: src.enabled,
            source_type: src.source_type.clone(),
            ..Default::default()
        })
        .collect();
    snap
}

fn select_candidates_for_probe(
    rt: &mut SmartDetectRuntimeState,
    candidates: Vec<String>,
    data_snap: &RouterStoreData,
    is_plus: bool,
    now: i64,
) -> Vec<String> {
    rt.last_tick_unix = now;
    rt.paused_reason.clear();
    rt.cooldowns
        .retain(|_, entry| now < entry.expires_at || now < entry.decay_at);
    rt.zone_unreach_hits
        .retain(|_, (_, ts)| now.saturating_sub(*ts) < ZONE_UNREACH_WINDOW_SECS);
    rt.streaks
        .retain(|_, s| now.saturating_sub(s.last_seen_unix) < COOLDOWN_SECS);

    let mut seen_hosts_this_tick: HashSet<String> = HashSet::new();
    let mut tier_fresh: Vec<(String, String)> = Vec::new();
    let mut tier_prior_direct: Vec<(String, String)> = Vec::new();
    let mut tier_prior_unreach: Vec<(String, String)> = Vec::new();
    let mut tier_dead_zone: Vec<(String, String)> = Vec::new();

    for host in candidates {
        if !seen_hosts_this_tick.insert(host.clone()) {
            continue;
        }
        if let Some(cd) = rt.cooldowns.get(&host)
            && now < cd.expires_at
        {
            rt.adaptive_suppressed_probes = rt.adaptive_suppressed_probes.saturating_add(1);
            continue;
        }
        if is_domain_excluded_or_routed(&host, data_snap) {
            continue;
        }

        let entry = insert_streak_bounded(&mut rt.streaks, &host, now);
        entry.failures = entry.failures.saturating_add(1);
        entry.last_seen_unix = now;
        let streak_failures = entry.failures;
        let streak_elapsed = now.saturating_sub(entry.first_fail_unix);

        let prior_entry = rt.cooldowns.get(&host).copied();
        let prior_neg_step = prior_entry
            .filter(|c| now < c.decay_at)
            .map(|c| c.neg_step)
            .unwrap_or(0);
        let prior_kind = prior_entry.map(|c| c.kind);

        let zone = registrable_zone_for(&host);
        let zone_unreach = if zone.is_empty() {
            0
        } else {
            rt.zone_unreach_hits
                .get(&zone)
                .map(|(hits, _)| *hits)
                .unwrap_or(0)
        };

        let confirmed = if !is_plus {
            streak_failures >= DEFAULT_MIN_FAILURES && streak_elapsed >= DEFAULT_CONFIRM_WINDOW_SECS
        } else if prior_neg_step >= 1 || zone_unreach >= 2 {
            // Known flaky hosts and siblings in repeatedly-unreachable zones require 2-tick
            // confirmation even in Plus mode, while fresh #692 candidates remain immediate.
            streak_failures >= PLUS_REPEAT_MIN_FAILURES
                && streak_elapsed >= PLUS_REPEAT_CONFIRM_WINDOW_SECS
        } else {
            streak_failures >= 1
        };

        if !confirmed {
            continue;
        }

        if zone_unreach >= 2 {
            tier_dead_zone.push((host, zone));
        } else if prior_kind == Some(CooldownKind::UnreachableEverywhere) {
            tier_prior_unreach.push((host, zone));
        } else if prior_kind == Some(CooldownKind::DirectReachable) {
            tier_prior_direct.push((host, zone));
        } else {
            tier_fresh.push((host, zone));
        }
    }

    let mut ready_to_probe: Vec<String> = Vec::new();
    let mut picked_hosts: HashSet<String> = HashSet::new();
    let mut seen_zones_pass1: HashSet<String> = HashSet::new();

    // Pass 1: maximize zone diversity across fresh -> direct-flaky -> prior-unreachable tiers.
    for (host, zone) in tier_fresh
        .iter()
        .chain(tier_prior_direct.iter())
        .chain(tier_prior_unreach.iter())
    {
        if ready_to_probe.len() >= MAX_PROBES_PER_TICK {
            break;
        }
        if !zone.is_empty() && !seen_zones_pass1.insert(zone.clone()) {
            continue;
        }
        if picked_hosts.insert(host.clone()) {
            ready_to_probe.push(host.clone());
        }
    }

    // Pass 2: use leftover probe capacity for remaining non-dead-zone candidates.
    if ready_to_probe.len() < MAX_PROBES_PER_TICK {
        for (host, _) in tier_fresh
            .iter()
            .chain(tier_prior_direct.iter())
            .chain(tier_prior_unreach.iter())
        {
            if ready_to_probe.len() >= MAX_PROBES_PER_TICK {
                break;
            }
            if picked_hosts.insert(host.clone()) {
                ready_to_probe.push(host.clone());
            }
        }
    }

    // Pass 3: deprioritized dead-zone siblings get at most 1 slot per zone per tick.
    if ready_to_probe.len() < MAX_PROBES_PER_TICK {
        let mut seen_dead_zones: HashSet<String> = HashSet::new();
        for (host, zone) in tier_dead_zone {
            if ready_to_probe.len() >= MAX_PROBES_PER_TICK {
                break;
            }
            if !zone.is_empty() && !seen_dead_zones.insert(zone) {
                rt.adaptive_suppressed_probes = rt.adaptive_suppressed_probes.saturating_add(1);
                continue;
            }
            if picked_hosts.insert(host.clone()) {
                ready_to_probe.push(host);
            }
        }
    }

    ready_to_probe
}

fn probe_outcome_confirmed_section(outcome: &SmartDetectProbeOutcome) -> Option<&str> {
    if !outcome.direct_ok
        && outcome.verdict == "proxy_confirmed"
        && outcome.exclude_reason.is_none()
    {
        outcome.matched_section.as_deref()
    } else {
        None
    }
}

fn prune_auto_apply_timestamps(st: &mut SmartDetectRuntimeState, now: i64) {
    while st
        .auto_apply_timestamps
        .front()
        .is_some_and(|&ts| now.saturating_sub(ts) >= AUTO_ADD_DAILY_WINDOW_SECS)
    {
        st.auto_apply_timestamps.pop_front();
    }
    while st.auto_apply_timestamps.len() > MAX_AUTO_ADDS_PER_24H {
        st.auto_apply_timestamps.pop_front();
    }
}

fn auto_apply_counts(st: &SmartDetectRuntimeState, now: i64) -> (usize, usize) {
    let adds_10m = st
        .auto_apply_timestamps
        .iter()
        .filter(|&&ts| now.saturating_sub(ts) < AUTO_ADD_SHORT_WINDOW_SECS)
        .count();
    let adds_24h = st
        .auto_apply_timestamps
        .iter()
        .filter(|&&ts| now.saturating_sub(ts) < AUTO_ADD_DAILY_WINDOW_SECS)
        .count();
    (adds_10m, adds_24h)
}

fn remaining_auto_apply_budget(
    st: &mut SmartDetectRuntimeState,
    now: i64,
) -> (usize, Option<&'static str>) {
    prune_auto_apply_timestamps(st, now);
    let (adds_10m, adds_24h) = auto_apply_counts(st, now);
    let rem_10m = MAX_AUTO_ADDS_PER_10M.saturating_sub(adds_10m);
    let rem_24h = MAX_AUTO_ADDS_PER_24H.saturating_sub(adds_24h);
    let rem = rem_10m.min(rem_24h);
    let reason = if rem_10m == 0 {
        Some("rate_limit_10m")
    } else if rem_24h == 0 {
        Some("rate_limit_24h")
    } else {
        None
    };
    (rem, reason)
}

fn record_auto_apply_timestamps(st: &mut SmartDetectRuntimeState, now: i64, count: usize) {
    prune_auto_apply_timestamps(st, now);
    for _ in 0..count {
        if st.auto_apply_timestamps.len() >= MAX_AUTO_ADDS_PER_24H {
            st.auto_apply_timestamps.pop_front();
        }
        st.auto_apply_timestamps.push_back(now);
    }
}

fn all_target_sections_at_cap(data: &RouterStoreData, targets: &[String]) -> bool {
    !targets.is_empty()
        && targets.iter().all(|id| {
            data.sections
                .iter()
                .find(|s| s.id == *id)
                .is_some_and(|s| s.user_domains.len() >= MAX_SECTION_USER_DOMAINS)
        })
}

fn snapshot_section_domain_caps(
    data: &RouterStoreData,
) -> HashMap<String, (usize, HashSet<String>)> {
    data.sections
        .iter()
        .map(|sec| {
            let existing: HashSet<String> = sec
                .domains
                .iter()
                .chain(sec.user_domains.iter())
                .map(|d| d.to_ascii_lowercase())
                .collect();
            (sec.id.clone(), (sec.user_domains.len(), existing))
        })
        .collect()
}

fn downgrade_unapplied_to_transient_retry(st: &mut SmartDetectRuntimeState, host: &str, now: i64) {
    record_probe_feedback(st, host, ProbeFeedback::TransientError, now);
}

async fn emit_paused_transition_live_event(
    state: &Arc<AppState>,
    prev_reason: &str,
    new_reason: &str,
    detail: &str,
) {
    if !new_reason.is_empty() && prev_reason != new_reason {
        state
            .live
            .write()
            .await
            .push_event("warn", "smart_detect", detail);
    }
}

async fn check_direct_canary_healthy(core: &Arc<CoreManager>, targets: &[&str]) -> bool {
    if targets.is_empty() {
        return true;
    }
    let names = vec!["direct".to_string()];
    for target in targets {
        if let Ok(resp) = Box::pin(run_delay_batch_probe(
            core,
            target,
            &names,
            DIRECT_CANARY_TIMEOUT_MS,
        ))
        .await
            && delay_from_batch(&resp, "direct").is_some()
        {
            return true;
        }
    }
    false
}

struct PendingDetect {
    domain: String,
    saved_rule: String,
    section_id: String,
    proxy_ms: Option<u64>,
}

enum StormBlockReason {
    RateLimit(&'static str),
    SectionCap,
}

fn partition_pending_batch_by_storm_guard(
    pending_batch: Vec<PendingDetect>,
    rt: &mut SmartDetectRuntimeState,
    section_caps: &mut HashMap<String, (usize, HashSet<String>)>,
    now: i64,
) -> (Vec<PendingDetect>, Vec<(PendingDetect, StormBlockReason)>) {
    prune_auto_apply_timestamps(rt, now);
    let (adds_10m, adds_24h) = auto_apply_counts(rt, now);
    let mut rem_10m = MAX_AUTO_ADDS_PER_10M.saturating_sub(adds_10m);
    let mut rem_24h = MAX_AUTO_ADDS_PER_24H.saturating_sub(adds_24h);
    let mut accepted = Vec::new();
    let mut blocked = Vec::new();

    for item in pending_batch {
        let lower_rule = item.saved_rule.to_ascii_lowercase();
        let (sec_len, sec_rules) = section_caps
            .entry(item.section_id.clone())
            .or_insert_with(|| (0, HashSet::new()));
        if sec_rules.contains(&lower_rule) {
            accepted.push(item);
            continue;
        }
        if *sec_len >= MAX_SECTION_USER_DOMAINS {
            blocked.push((item, StormBlockReason::SectionCap));
            continue;
        }
        if rem_10m == 0 {
            blocked.push((item, StormBlockReason::RateLimit("rate_limit_10m")));
            continue;
        }
        if rem_24h == 0 {
            blocked.push((item, StormBlockReason::RateLimit("rate_limit_24h")));
            continue;
        }
        rem_10m -= 1;
        rem_24h -= 1;
        *sec_len += 1;
        sec_rules.insert(lower_rule);
        accepted.push(item);
    }

    (accepted, blocked)
}

fn record_storm_blocked_items(
    rt: &mut SmartDetectRuntimeState,
    blocked_items: Vec<(PendingDetect, StormBlockReason)>,
    now: i64,
) -> Option<(String, String)> {
    if blocked_items.is_empty() {
        return None;
    }
    let mut tripped_storm = false;
    let mut tripped_cap = false;
    let mut final_reason: Option<&'static str> = None;
    let mut final_detail: Option<String> = None;
    for (item, reason) in blocked_items {
        downgrade_unapplied_to_transient_retry(rt, &item.domain, now);
        match reason {
            StormBlockReason::RateLimit(r_str) => {
                tripped_storm = true;
                final_reason = Some(r_str);
                let detail = if r_str == "rate_limit_10m" {
                    format!(
                        "Защита от всплеска: превышен лимит автодобавлений за 10 мин ({MAX_AUTO_ADDS_PER_10M})"
                    )
                } else {
                    format!(
                        "Защита от всплеска: превышен суточный лимит автодобавлений за 24 ч ({MAX_AUTO_ADDS_PER_24H})"
                    )
                };
                final_detail = Some(detail.clone());
                record_event(
                    rt,
                    SmartDetectEvent {
                        timestamp: now,
                        domain: item.domain,
                        saved_rule: item.saved_rule,
                        section_id: item.section_id,
                        action: "rate_limited".to_string(),
                        detail,
                    },
                );
            }
            StormBlockReason::SectionCap => {
                tripped_cap = true;
                if final_reason.is_none() {
                    final_reason = Some("section_user_domains_cap");
                }
                let detail = format!(
                    "Секция '{}' достигла лимита доменов Smart Detect ({MAX_SECTION_USER_DOMAINS})",
                    item.section_id
                );
                if final_detail.is_none() {
                    final_detail = Some(detail.clone());
                }
                record_event(
                    rt,
                    SmartDetectEvent {
                        timestamp: now,
                        domain: item.domain,
                        saved_rule: item.saved_rule,
                        section_id: item.section_id,
                        action: "section_cap_reached".to_string(),
                        detail,
                    },
                );
            }
        }
    }
    if tripped_storm {
        rt.storm_guard_trips = rt.storm_guard_trips.saturating_add(1);
    }
    if tripped_cap {
        rt.section_cap_blocks = rt.section_cap_blocks.saturating_add(1);
    }
    if let (Some(r), Some(d)) = (final_reason, final_detail) {
        rt.paused_reason = r.to_string();
        return Some((r.to_string(), d));
    }
    None
}

/// Execute one bounded Smart Detect poll cycle (called by the background loop).
pub async fn run_smart_detect_tick(state: &Arc<AppState>, core: &Arc<CoreManager>) {
    Box::pin(run_smart_detect_tick_inner(
        state,
        core,
        runtime_state(),
        unix_now_secs(),
        Some(Path::new(TMPFS_COOLDOWN_PATH)),
    ))
    .await;
}

async fn run_smart_detect_tick_inner(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    rt_lock: &RwLock<SmartDetectRuntimeState>,
    now: i64,
    cooldown_path: Option<&Path>,
) {
    Box::pin(run_smart_detect_tick_with_canary(
        state,
        core,
        rt_lock,
        now,
        cooldown_path,
        DIRECT_CANARY_TARGETS,
    ))
    .await;
}

async fn run_smart_detect_tick_with_canary(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    rt_lock: &RwLock<SmartDetectRuntimeState>,
    now: i64,
    cooldown_path: Option<&Path>,
    canary_targets: &[&str],
) {
    let (
        smart_detect_enabled,
        smart_detect_mode,
        ai_persistent_smart_detect,
        wan_failover_enabled,
        config_fingerprint,
        data_snap,
    ) = {
        let data = state.data.read().await;
        (
            data.settings.smart_detect,
            data.settings.smart_detect_mode.clone(),
            data.settings.ai_persistent_smart_detect,
            data.settings.wan_failover_enabled,
            compute_smart_detect_config_fingerprint(&data),
            snapshot_smart_detect_tick_store(&data),
        )
    };
    let (
        core_running,
        wan_healthy,
        dns_healthy,
        config_drift,
        targets_healthy,
        outbound_fingerprint,
    ) = {
        let live = state.live.read().await;
        let (th, oh_fp) = summarize_outbound_health(&live.outbound_health);
        (
            live.core_running,
            live.wan_healthy,
            live.dns_healthy,
            live.config_drift,
            th,
            oh_fp,
        )
    };
    let wan_failover_switch_ts = read_wan_failover_switch_ts(wan_failover_enabled);

    let prev_paused_reason = {
        let mut rt = rt_lock.write().await;
        let prev = rt.paused_reason.clone();
        load_cooldowns_once(&mut rt, cooldown_path, now).await;
        observe_runtime_context(
            &mut rt,
            SmartDetectTickContext {
                core_running,
                wan_healthy,
                dns_healthy,
                targets_healthy,
                config_fingerprint,
                outbound_fingerprint,
                wan_failover_switch_ts,
            },
            now,
        );

        if !smart_detect_enabled {
            rt.paused_reason = "disabled".to_string();
            return;
        }
        if !core_running {
            rt.last_tick_unix = now;
            rt.paused_reason = "core_stopped".to_string();
            return;
        }
        if !wan_healthy || !dns_healthy {
            rt.last_tick_unix = now;
            rt.paused_reason = "wan_or_dns_unhealthy".to_string();
            return;
        }
        if config_drift {
            rt.last_tick_unix = now;
            rt.paused_reason = "config_drift".to_string();
            return;
        }
        prev
    };

    let targets = resolve_target_sections(&data_snap);
    if targets.is_empty() {
        let mut rt = rt_lock.write().await;
        rt.last_tick_unix = now;
        rt.paused_reason = "no_eligible_target_sections".to_string();
        return;
    }

    if ai_persistent_smart_detect {
        let (should_pause, trip_info): (bool, Option<(&'static str, String)>) = {
            let mut rt = rt_lock.write().await;
            let (_, rate_reason) = remaining_auto_apply_budget(&mut rt, now);
            if let Some(reason) = rate_reason {
                rt.last_tick_unix = now;
                rt.paused_reason = reason.to_string();
                let info = if prev_paused_reason != reason {
                    rt.storm_guard_trips = rt.storm_guard_trips.saturating_add(1);
                    let detail = if reason == "rate_limit_10m" {
                        format!(
                            "Защита от всплеска: лимит автодобавлений за 10 мин ({MAX_AUTO_ADDS_PER_10M}) исчерпан"
                        )
                    } else {
                        format!(
                            "Защита от всплеска: суточный лимит автодобавлений за 24 ч ({MAX_AUTO_ADDS_PER_24H}) исчерпан"
                        )
                    };
                    record_event(
                        &mut rt,
                        SmartDetectEvent {
                            timestamp: now,
                            domain: String::new(),
                            saved_rule: String::new(),
                            section_id: targets.first().cloned().unwrap_or_default(),
                            action: "rate_limited".to_string(),
                            detail: detail.clone(),
                        },
                    );
                    Some((reason, detail))
                } else {
                    None
                };
                (true, info)
            } else if all_target_sections_at_cap(&data_snap, &targets) {
                let reason = "section_user_domains_cap";
                rt.last_tick_unix = now;
                rt.paused_reason = reason.to_string();
                let info = if prev_paused_reason != reason {
                    rt.section_cap_blocks = rt.section_cap_blocks.saturating_add(1);
                    let detail = format!(
                        "Достигнут лимит доменов Smart Detect ({MAX_SECTION_USER_DOMAINS}) в целевых секциях"
                    );
                    record_event(
                        &mut rt,
                        SmartDetectEvent {
                            timestamp: now,
                            domain: String::new(),
                            saved_rule: String::new(),
                            section_id: targets.first().cloned().unwrap_or_default(),
                            action: "section_cap_reached".to_string(),
                            detail: detail.clone(),
                        },
                    );
                    Some((reason, detail))
                } else {
                    None
                };
                (true, info)
            } else {
                (false, None)
            }
        };
        if let Some((reason, detail)) = trip_info {
            emit_paused_transition_live_event(state, &prev_paused_reason, reason, &detail).await;
        }
        if should_pause {
            return;
        }
    }

    let is_plus = smart_detect_mode.eq_ignore_ascii_case("plus");
    let extra_tcp_ports = if is_plus && data_snap.settings.smart_detect_tcp_ports_enabled {
        normalize_smart_detect_tcp_ports(&data_snap.settings.smart_detect_tcp_ports)
    } else {
        Vec::new()
    };
    let mut anomaly_ports: Vec<u16> = vec![80, 443];
    anomaly_ports.extend(extra_tcp_ports.iter().copied());
    let (anomalies_res, flight_res) = if is_plus {
        tokio::join!(
            Box::pin(core.get_core_anomalies_filtered(Some(1), &anomaly_ports, Some("tcp"))),
            Box::pin(core.get_core_flight_query_with_options(
                false,
                None,
                None,
                None,
                None,
                None,
                PLUS_FLIGHT_FETCH_LIMIT,
                Some(false),
                &["block", "reject"],
            )),
        )
    } else {
        tokio::join!(
            Box::pin(core.get_core_anomalies_filtered(None, &[80, 443], Some("tcp"))),
            Box::pin(core.get_core_flight_query_with_options(
                true,
                None,
                None,
                None,
                None,
                None,
                40,
                Some(false),
                &["block", "reject"],
            )),
        )
    };
    let anomalies_ok = anomalies_res.ok();
    let flight_ok = flight_res.ok();
    let candidates = extract_direct_failure_candidates(
        anomalies_ok.as_ref(),
        flight_ok.as_ref(),
        &smart_detect_mode,
    );
    let tcp_port_candidates = if !extra_tcp_ports.is_empty() {
        extract_direct_tcp_port_candidates(
            anomalies_ok.as_ref(),
            flight_ok.as_ref(),
            &extra_tcp_ports,
        )
    } else {
        Vec::new()
    };
    let healthy_hosts = if is_plus {
        extract_direct_healthy_hosts(flight_ok.as_ref())
    } else {
        Vec::new()
    };

    let ready_to_probe = {
        let mut rt = rt_lock.write().await;
        if !healthy_hosts.is_empty() {
            let failing_set: HashSet<String> = candidates.iter().cloned().collect();
            clear_negative_backoff_for_healthy_hosts(&mut rt, &healthy_hosts, &failing_set);
        }
        select_candidates_for_probe(&mut rt, candidates, &data_snap, is_plus, now)
    };

    let should_apply = ai_persistent_smart_detect;
    let mut pending_batch: Vec<PendingDetect> = Vec::new();
    let mut cooldowns_dirty = false;

    for host in ready_to_probe {
        // Skip siblings already covered by an earlier confirmed rule in this same tick.
        if data_snap.settings.smart_detect_expand_to_root
            && pending_batch
                .iter()
                .any(|p| host_matches_domain_rule(&host, &p.saved_rule))
        {
            let mut rt = rt_lock.write().await;
            rt.streaks.remove(&host);
            rt.adaptive_suppressed_probes = rt.adaptive_suppressed_probes.saturating_add(1);
            continue;
        }

        if Box::pin(domain_matches_exclusion_trs_lists_with_rt(
            core, &host, &data_snap, rt_lock,
        ))
        .await
        {
            let mut rt = rt_lock.write().await;
            record_probe_feedback(&mut rt, &host, ProbeFeedback::ExcludedByRule, now);
            cooldowns_dirty = true;
            continue;
        }

        match Box::pin(probe_single_domain_inner(
            state, core, &host, false, rt_lock,
        ))
        .await
        {
            Ok(outcome) => {
                let feedback = if let Some(sec_id) = probe_outcome_confirmed_section(&outcome) {
                    if should_apply {
                        pending_batch.push(PendingDetect {
                            domain: outcome.domain.clone(),
                            saved_rule: outcome.saved_rule.clone(),
                            section_id: sec_id.to_string(),
                            proxy_ms: outcome.proxy_ms,
                        });
                    } else {
                        let mut rt = rt_lock.write().await;
                        record_event(
                            &mut rt,
                            SmartDetectEvent {
                                timestamp: now,
                                domain: outcome.domain.clone(),
                                saved_rule: outcome.saved_rule.clone(),
                                section_id: sec_id.to_string(),
                                action: "detected_non_persistent".to_string(),
                                detail:
                                    "Домен подтверждён, но постоянная запись в конфиг отключена"
                                        .to_string(),
                            },
                        );
                    }
                    ProbeFeedback::Positive
                } else if outcome.direct_ok {
                    ProbeFeedback::DirectReachable
                } else if outcome.exclude_reason.is_some() {
                    ProbeFeedback::ExcludedByRule
                } else {
                    ProbeFeedback::UnreachableEverywhere { targets_healthy }
                };
                let mut rt = rt_lock.write().await;
                record_probe_feedback(&mut rt, &host, feedback, now);
                cooldowns_dirty = true;
            }
            Err(_) => {
                let mut rt = rt_lock.write().await;
                record_probe_feedback(&mut rt, &host, ProbeFeedback::TransientError, now);
                cooldowns_dirty = true;
            }
        }
    }

    if !pending_batch.is_empty() {
        if !Box::pin(check_direct_canary_healthy(core, canary_targets)).await {
            let reason = "direct_canary_failed";
            let detail =
                "Прямой канал не отвечает на проверочный canary-запрос; автодобавление отменено";
            let cd_snap = {
                let mut rt = rt_lock.write().await;
                rt.paused_reason = reason.to_string();
                rt.canary_blocked_batches = rt.canary_blocked_batches.saturating_add(1);
                for item in pending_batch {
                    downgrade_unapplied_to_transient_retry(&mut rt, &item.domain, now);
                    record_event(
                        &mut rt,
                        SmartDetectEvent {
                            timestamp: now,
                            domain: item.domain,
                            saved_rule: item.saved_rule,
                            section_id: item.section_id,
                            action: "canary_blocked".to_string(),
                            detail: detail.to_string(),
                        },
                    );
                }
                rt.cooldowns.clone()
            };
            persist_cooldowns_tmpfs(&cd_snap, cooldown_path);
            emit_paused_transition_live_event(state, &prev_paused_reason, reason, detail).await;
            return;
        }

        let mut section_caps = {
            let guard = state.data.read().await;
            snapshot_section_domain_caps(&guard)
        };
        let (accepted_items, blocked_items) = {
            let mut rt = rt_lock.write().await;
            partition_pending_batch_by_storm_guard(pending_batch, &mut rt, &mut section_caps, now)
        };

        let batch_res = if accepted_items.is_empty() {
            Ok((0, 0))
        } else {
            let pairs: Vec<(String, String)> = accepted_items
                .iter()
                .map(|p| (p.section_id.clone(), p.saved_rule.clone()))
                .collect();
            Box::pin(apply_detected_domains_batch_with_count(state, core, &pairs)).await
        };

        let mut live_notice: Option<(String, String)> = None;
        {
            let mut rt = rt_lock.write().await;
            match batch_res {
                Ok((applied_sections, added_domains)) => {
                    if added_domains > 0 {
                        record_auto_apply_timestamps(&mut rt, now, added_domains);
                    }
                    let action = if applied_sections > 0 {
                        "added"
                    } else {
                        "already_present"
                    };
                    for item in accepted_items {
                        record_event(
                            &mut rt,
                            SmartDetectEvent {
                                timestamp: now,
                                domain: item.domain,
                                saved_rule: item.saved_rule,
                                section_id: item.section_id,
                                action: action.to_string(),
                                detail: format!(
                                    "Прямой доступ не прошёл; подтверждено ({} мс)",
                                    item.proxy_ms.unwrap_or(0)
                                ),
                            },
                        );
                    }
                }
                Err(e) => {
                    for item in accepted_items {
                        record_event(
                            &mut rt,
                            SmartDetectEvent {
                                timestamp: now,
                                domain: item.domain,
                                saved_rule: item.saved_rule,
                                section_id: item.section_id,
                                action: "batch_error".to_string(),
                                detail: format!("Ошибка пакетного сохранения домена: {e}"),
                            },
                        );
                    }
                }
            }

            if !blocked_items.is_empty() {
                cooldowns_dirty = true;
                live_notice = record_storm_blocked_items(&mut rt, blocked_items, now);
            }
        }
        if let Some((reason, detail)) = live_notice {
            emit_paused_transition_live_event(state, &prev_paused_reason, &reason, &detail).await;
        }
    }

    if !tcp_port_candidates.is_empty()
        && let Some(target_sec_id) = resolve_target_sections(&data_snap).into_iter().next()
    {
        let proxy_port = {
            let eff_cfg = crate::core_mgr::CoreManager::effective_core_config_path_for(
                state,
                &state.data.read().await.settings,
            );
            let cfg_s = eff_cfg.to_string_lossy();
            crate::core_mgr::read_inbound_port_from_config(
                &cfg_s,
                &format!("section-mixed-{target_sec_id}"),
            )
            .or_else(|| crate::core_mgr::read_inbound_port_from_config(&cfg_s, "service-mixed-in"))
        };
        let mut ready_ports: Vec<(String, u16)> = Vec::new();
        {
            let mut rt = rt_lock.write().await;
            rt.tcp_port_streaks
                .retain(|_, s| now.saturating_sub(s.last_seen_unix) < 120);
            for cand in tcp_port_candidates {
                let target_str = cand
                    .host
                    .clone()
                    .or_else(|| cand.ip.map(|a| a.to_string()))
                    .unwrap_or_default();
                if target_str.is_empty() {
                    continue;
                }
                if let Some((reason, detail)) = classify_tcp_port_candidate_skip(
                    &cand,
                    data_snap.settings.smart_detect_ip_port_rules,
                    &data_snap.settings.smart_detect_exclude_ips,
                ) {
                    record_skip(
                        &mut rt,
                        SmartDetectSkipRecord {
                            timestamp: now,
                            target: target_str,
                            port: cand.port,
                            reason: reason.to_string(),
                            detail,
                        },
                    );
                    continue;
                }
                let rule_str = if target_str.contains(':') {
                    format!("[{target_str}]:{}", cand.port)
                } else {
                    format!("{target_str}:{}", cand.port)
                };
                if data_snap
                    .sections
                    .iter()
                    .any(|s| s.id == target_sec_id && s.user_port_rules.contains(&rule_str))
                {
                    continue;
                }
                let key = (target_str.clone(), cand.port);
                let streak = rt.tcp_port_streaks.entry(key).or_insert(CandidateStreak {
                    first_fail_unix: now,
                    last_seen_unix: now,
                    failures: 0,
                });
                if now.saturating_sub(streak.first_fail_unix) > 120 {
                    streak.first_fail_unix = now;
                    streak.failures = 0;
                }
                streak.last_seen_unix = now;
                streak.failures = streak.failures.saturating_add(1);
                if streak.failures >= 2 {
                    ready_ports.push((target_str, cand.port));
                }
            }
        }
        let mut confirmed_rules: Vec<(String, String)> = Vec::new();
        for (target_str, port) in ready_ports.into_iter().take(MAX_PROBES_PER_TICK) {
            let Some(px_port) = proxy_port else {
                break;
            };
            let direct_ok =
                probe_tcp_port_direct(&target_str, port, Duration::from_millis(2500)).await;
            if direct_ok {
                continue;
            }
            let proxy_ok = probe_tcp_port_via_http_connect(
                px_port,
                &target_str,
                port,
                Duration::from_millis(3500),
            )
            .await;
            if proxy_ok {
                let rule_str = if target_str.contains(':') {
                    format!("[{target_str}]:{port}")
                } else {
                    format!("{target_str}:{port}")
                };
                if should_apply {
                    confirmed_rules.push((target_sec_id.clone(), rule_str.clone()));
                }
                let mut rt = rt_lock.write().await;
                record_event(
                    &mut rt,
                    SmartDetectEvent {
                        timestamp: now,
                        domain: target_str,
                        saved_rule: rule_str,
                        section_id: target_sec_id.clone(),
                        action: if should_apply {
                            "port_rule_added".to_string()
                        } else {
                            "port_rule_detected".to_string()
                        },
                        detail: format!(
                            "TCP порт {port} недоступен напрямую и подтверждён через прокси"
                        ),
                    },
                );
            }
        }
        if !confirmed_rules.is_empty() {
            let _ = apply_detected_port_rules_batch(state, core, &confirmed_rules).await;
        }
    }

    if cooldowns_dirty {
        let snap = { rt_lock.read().await.cooldowns.clone() };
        persist_cooldowns_tmpfs(&snap, cooldown_path);
    }
}

/// Spawn the background Smart Detect 2.0 worker inside the `tachyon` daemon.
pub fn spawn_smart_detect_loop(state: Arc<AppState>, core: Arc<CoreManager>) {
    tokio::spawn(async move {
        // Allow initial daemon startup and first watchdog probe cycle to settle.
        tokio::time::sleep(Duration::from_secs(20)).await;
        let mut interval = tokio::time::interval(Duration::from_secs(LOOP_INTERVAL_SECS));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            interval.tick().await;
            Box::pin(run_smart_detect_tick(&state, &core)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_section(id: &str, action: &str, conn_type: &str, source_refs: &[&str]) -> RoutingSection {
        RoutingSection {
            id: id.to_string(),
            enabled: true,
            label: id.to_string(),
            action: action.to_string(),
            connection_type: conn_type.to_string(),
            outbound_source_refs: source_refs.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn smart_detect_tick_snapshot_preserves_target_and_exclusion_inputs() {
        let data = RouterStoreData {
            settings: crate::store::GlobalSettings {
                smart_detect_section: "main".to_string(),
                smart_detect_sections: vec!["main".to_string()],
                smart_detect_exclude: vec!["skip.example".to_string()],
                smart_detect_exclude_lists: vec!["hagezi_pro".to_string()],
                rulesets_dir: "/tmp/tachyon-rulesets".to_string(),
                ..Default::default()
            },
            sections: vec![
                RoutingSection {
                    id: "main".to_string(),
                    enabled: true,
                    action: "connection".to_string(),
                    connection_type: "proxy".to_string(),
                    outbound_source_refs: vec!["source-a".to_string()],
                    condition_refs: vec!["condition-a".to_string()],
                    domains: vec!["section.example".to_string()],
                    user_domains: vec!["learned.example".to_string()],
                    exclude_domains: vec!["section-excluded.example".to_string()],
                    ..Default::default()
                },
                RoutingSection {
                    id: "direct".to_string(),
                    enabled: true,
                    action: "direct".to_string(),
                    connection_type: "direct".to_string(),
                    community_lists: vec!["direct-list".to_string()],
                    condition_refs: vec!["condition-a".to_string()],
                    ..Default::default()
                },
            ],
            conditions: vec![crate::store::TrafficCondition {
                id: "condition-a".to_string(),
                community_lists: vec!["condition-list".to_string()],
                domains: vec!["condition.example".to_string()],
                user_domains: vec!["condition-user.example".to_string()],
                exclude_domains: vec!["condition-excluded.example".to_string()],
                ..Default::default()
            }],
            outbound_sources: vec![OutboundSource {
                id: "source-a".to_string(),
                enabled: true,
                source_type: "vless".to_string(),
                cached_nodes: vec![crate::store::ParsedProxyNode::default()],
                ..Default::default()
            }],
            ..Default::default()
        };

        let snapshot = snapshot_smart_detect_tick_store(&data);
        assert_eq!(
            resolve_target_sections(&snapshot),
            resolve_target_sections(&data)
        );
        for host in [
            "skip.example",
            "section.example",
            "learned.example",
            "section-excluded.example",
            "condition.example",
            "condition-user.example",
            "condition-excluded.example",
        ] {
            assert_eq!(
                explain_domain_exclusion(host, &snapshot),
                explain_domain_exclusion(host, &data),
                "domain exclusion mismatch for {host}"
            );
        }
        assert_eq!(
            collect_exclusion_trs_tokens(&snapshot),
            collect_exclusion_trs_tokens(&data)
        );
        assert_eq!(snapshot.settings.rulesets_dir, data.settings.rulesets_dir);
        assert_eq!(snapshot.outbound_sources.len(), 1);
        assert!(snapshot.outbound_sources[0].cached_nodes.is_empty());
    }

    #[test]
    fn target_resolution_never_picks_block_direct_or_desync_and_respects_explicit_target() {
        let mut data = RouterStoreData {
            outbound_sources: vec![
                OutboundSource {
                    id: "desync".to_string(),
                    enabled: true,
                    source_type: "desync".to_string(),
                    ..Default::default()
                },
                OutboundSource {
                    id: "sub_main".to_string(),
                    enabled: true,
                    source_type: "subscription".to_string(),
                    ..Default::default()
                },
                OutboundSource {
                    id: "sub_work".to_string(),
                    enabled: true,
                    source_type: "subscription".to_string(),
                    ..Default::default()
                },
            ],
            sections: vec![
                mk_section("block", "block", "block", &[]),
                mk_section("ByPass", "bypass", "direct", &[]),
                mk_section("Discord", "connection", "desync", &["desync"]),
                mk_section("YouTube", "connection", "connection", &["desync"]),
                mk_section("Main", "connection", "connection", &["sub_main"]),
                mk_section("WorkVPN", "connection", "connection", &["sub_work"]),
            ],
            ..Default::default()
        };

        // Even with block/bypass/desync listed first and no explicit selection, only Main is picked.
        data.settings.smart_detect_section.clear();
        data.settings.smart_detect_sections.clear();
        assert_eq!(resolve_target_sections(&data), vec!["Main".to_string()]);

        // If user explicitly configures Block as smart_detect_section, it is rejected and falls back.
        data.settings.smart_detect_section = "block".to_string();
        assert_eq!(resolve_target_sections(&data), vec!["Main".to_string()]);

        // Explicit valid target overrides the ordered list.
        data.settings.smart_detect_section = "WorkVPN".to_string();
        data.settings.smart_detect_sections = vec!["Main".to_string(), "WorkVPN".to_string()];
        assert_eq!(resolve_target_sections(&data), vec!["WorkVPN".to_string()]);

        // Without explicit target, ordered list is preserved while filtering out ineligible sections.
        data.settings.smart_detect_section.clear();
        data.settings.smart_detect_sections = vec![
            "block".to_string(),
            "Discord".to_string(),
            "WorkVPN".to_string(),
            "Main".to_string(),
        ];
        assert_eq!(
            resolve_target_sections(&data),
            vec!["WorkVPN".to_string(), "Main".to_string()]
        );
    }

    #[test]
    fn domain_normalization_expansion_and_exclusion_guards() {
        assert_eq!(
            normalize_candidate_host("Sub.Example.COM:443"),
            Some("sub.example.com".to_string())
        );
        assert_eq!(normalize_candidate_host("192.168.1.1"), None);
        assert_eq!(normalize_candidate_host("router.lan"), None);
        assert_eq!(normalize_candidate_host("localhost"), None);

        assert_eq!(
            expand_to_registrable_domain("cdn.media.example.com", true, &[]),
            "example.com"
        );
        assert_eq!(
            expand_to_registrable_domain("api.service.co.uk", true, &[]),
            "service.co.uk"
        );
        assert_eq!(
            expand_to_registrable_domain("my-app.github.io", true, &[]),
            "my-app.github.io"
        );
        // Do not expand when an exclusion lives under the parent domain.
        assert_eq!(
            expand_to_registrable_domain(
                "blocked.example.com",
                true,
                &["allowed.example.com".to_string()]
            ),
            "blocked.example.com"
        );
        assert_eq!(
            expand_to_registrable_domain("cdn.example.com", false, &[]),
            "cdn.example.com"
        );
    }

    #[test]
    fn extract_candidates_filters_only_direct_failures() {
        let flight = json!({
            "entries": [
                {"host": "direct-fail.example.org", "outbound": "direct", "status": "error", "error_kind": "timeout", "download": 0},
                {"host": "vk.com", "outbound": "direct", "status": "completed", "error_kind": "", "download": 0},
                {"host": "proxy-fail.example.org", "outbound": "bal-Main", "status": "error", "error_kind": "timeout", "download": 0},
                {"host": "direct-ok.example.org", "outbound": "direct", "status": "completed", "error_kind": "", "download": 1024},
                {"host": "1.2.3.4", "outbound": "direct", "status": "error", "error_kind": "timeout", "download": 0}
            ]
        });
        let anomalies = json!({
            "hosts": [
                {"host": "anom-host.example.net", "failures": 3, "outbound": "direct"},
                {"host": "single-hit.example.net", "failures": 1, "outbound": "direct"}
            ]
        });
        let default_cands =
            extract_direct_failure_candidates(Some(&anomalies), Some(&flight), "default");
        assert_eq!(
            default_cands,
            vec![
                "direct-fail.example.org".to_string(),
                "anom-host.example.net".to_string()
            ]
        );
        let plus_cands = extract_direct_failure_candidates(Some(&anomalies), Some(&flight), "plus");
        assert!(plus_cands.contains(&"single-hit.example.net".to_string()));
    }

    #[test]
    fn extract_candidates_parses_core_anomaly_schema_and_legacy_aliases() {
        let anomalies = json!({
            "hosts": [
                {
                    "host": "core-schema.example.org",
                    "fail_count": 3,
                    "last_outbound": "direct",
                    "last_err_class": "tls_handshake_fail"
                },
                {
                    "host": "core-plus-single.example.org",
                    "fail_count": 1,
                    "last_outbound": "direct-out",
                    "last_err_class": "connect_timeout"
                },
                {
                    "host": "legacy-failures.example.org",
                    "failures": 2,
                    "outbound": "direct"
                },
                {
                    "host": "legacy-count.example.org",
                    "count": 2,
                    "outbound": "bypass"
                },
                {
                    "host": "blocked-err.example.org",
                    "fail_count": 5,
                    "last_outbound": "direct",
                    "last_err_class": "blocked"
                }
            ]
        });

        let default_cands = extract_direct_failure_candidates(Some(&anomalies), None, "default");
        assert_eq!(
            default_cands,
            vec![
                "core-schema.example.org".to_string(),
                "legacy-failures.example.org".to_string(),
                "legacy-count.example.org".to_string(),
            ]
        );

        let plus_cands = extract_direct_failure_candidates(Some(&anomalies), None, "plus");
        assert_eq!(
            plus_cands,
            vec![
                "core-schema.example.org".to_string(),
                "core-plus-single.example.org".to_string(),
                "legacy-failures.example.org".to_string(),
                "legacy-count.example.org".to_string(),
            ]
        );
    }

    #[test]
    fn extract_candidates_fails_closed_on_missing_empty_or_non_direct_outbound() {
        let anomalies = json!({
            "hosts": [
                {"host": "missing-outbound.example.org", "fail_count": 4, "last_err_class": "timeout"},
                {"host": "empty-last-outbound.example.org", "fail_count": 4, "last_outbound": "", "last_err_class": "timeout"},
                {"host": "whitespace-outbound.example.org", "failures": 4, "outbound": "   "},
                {"host": "proxy-outbound.example.org", "fail_count": 4, "last_outbound": "bal-dynamic_vpn", "last_err_class": "timeout"},
                {"host": "block-outbound.example.org", "fail_count": 4, "last_outbound": "block", "last_err_class": "reset"},
                {"host": "direct-ok.example.org", "fail_count": 2, "last_outbound": "direct", "last_err_class": "timeout"}
            ]
        });
        let flight = json!({
            "records": [
                {"host": "flight-missing-ob.example.org", "status": "error", "error_kind": "timeout"},
                {"host": "flight-empty-ob.example.org", "outbound": "", "status": "error", "error_kind": "timeout"},
                {"host": "flight-proxy-ob.example.org", "outbound": "sel-vpn", "status": "error", "error_kind": "timeout"}
            ]
        });

        let default_cands =
            extract_direct_failure_candidates(Some(&anomalies), Some(&flight), "default");
        assert_eq!(default_cands, vec!["direct-ok.example.org".to_string()]);

        let plus_cands = extract_direct_failure_candidates(Some(&anomalies), Some(&flight), "plus");
        assert_eq!(plus_cands, vec!["direct-ok.example.org".to_string()]);
    }

    #[test]
    fn extract_candidates_plus_selects_repeated_short_completed_tproxy_direct_records() {
        // Mirrors real runtime telemetry from client-side TLS certificate failures
        // (status=completed, error_kind="", inbound=tproxy-in, outbound=direct, tx=464, rx=2171).
        let flight = json!({
            "records": [
                {"id": 4948, "inbound": "tproxy-in", "outbound": "direct", "host": "www.instagram.com", "status": "completed", "error_kind": "", "tx_bytes": 464, "rx_bytes": 2171},
                {"id": 4951, "inbound": "tproxy-in", "outbound": "direct", "host": "www.instagram.com", "status": "completed", "error_kind": "", "tx_bytes": 464, "rx_bytes": 2171},
                {"id": 4953, "inbound": "tproxy", "outbound": "direct", "host": "www.instagram.com", "status": "completed", "error_kind": "", "tx_bytes": 464, "rx_bytes": 2171},
                // Single short hit must NOT be selected
                {"id": 4954, "inbound": "tproxy-in", "outbound": "direct", "host": "single-short.example.org", "status": "completed", "error_kind": "", "tx_bytes": 464, "rx_bytes": 2171},
                // Large completed sessions must NOT be selected
                {"id": 4955, "inbound": "tproxy-in", "outbound": "direct", "host": "large-ok.example.org", "status": "completed", "error_kind": "", "tx_bytes": 512, "rx_bytes": 65536},
                {"id": 4956, "inbound": "tproxy-in", "outbound": "direct", "host": "large-ok.example.org", "status": "completed", "error_kind": "", "tx_bytes": 512, "rx_bytes": 32768},
                // Large upload with small response must NOT be selected
                {"id": 4957, "inbound": "tproxy-in", "outbound": "direct", "host": "large-upload.example.org", "status": "completed", "error_kind": "", "tx_bytes": 32768, "rx_bytes": 256},
                {"id": 4958, "inbound": "tproxy-in", "outbound": "direct", "host": "large-upload.example.org", "status": "completed", "error_kind": "", "tx_bytes": 32768, "rx_bytes": 256},
                // Zero tx_bytes must NOT be selected
                {"id": 4959, "inbound": "tproxy-in", "outbound": "direct", "host": "zero-tx.example.org", "status": "completed", "error_kind": "", "tx_bytes": 0, "rx_bytes": 128},
                {"id": 4960, "inbound": "tproxy-in", "outbound": "direct", "host": "zero-tx.example.org", "status": "completed", "error_kind": "", "tx_bytes": 0, "rx_bytes": 128},
                // Non-tproxy inbound must NOT be selected
                {"id": 4961, "inbound": "mixed-in", "outbound": "direct", "host": "socks-short.example.org", "status": "completed", "error_kind": "", "tx_bytes": 464, "rx_bytes": 2171},
                {"id": 4962, "inbound": "mixed-in", "outbound": "direct", "host": "socks-short.example.org", "status": "completed", "error_kind": "", "tx_bytes": 464, "rx_bytes": 2171},
                // Non-direct outbound must NOT be selected
                {"id": 4963, "inbound": "tproxy-in", "outbound": "bal-dynamic_vpn", "host": "vpn-short.example.org", "status": "completed", "error_kind": "", "tx_bytes": 464, "rx_bytes": 2171},
                {"id": 4964, "inbound": "tproxy-in", "outbound": "bal-dynamic_vpn", "host": "vpn-short.example.org", "status": "completed", "error_kind": "", "tx_bytes": 464, "rx_bytes": 2171},
                // Reserved .invalid domain must NOT be selected
                {"id": 4965, "inbound": "tproxy-in", "outbound": "direct", "host": "probe.invalid", "status": "completed", "error_kind": "", "tx_bytes": 464, "rx_bytes": 2171},
                {"id": 4966, "inbound": "tproxy-in", "outbound": "direct", "host": "probe.invalid", "status": "completed", "error_kind": "", "tx_bytes": 464, "rx_bytes": 2171}
            ]
        });

        let default_cands = extract_direct_failure_candidates(None, Some(&flight), "default");
        assert!(
            default_cands.is_empty(),
            "default mode must never select completed short flight records: {default_cands:?}"
        );

        let plus_cands = extract_direct_failure_candidates(None, Some(&flight), "plus");
        assert_eq!(plus_cands, vec!["www.instagram.com".to_string()]);
    }

    #[test]
    fn extract_candidates_plus_selects_short_completed_ebpf_and_tun_inbounds() {
        let flight = json!({
            "records": [
                {"id": 1, "inbound": "ebpf/ebpf-in", "outbound": "direct", "host": "ebpf-slash.example.org", "status": "completed", "error_kind": "", "tx_bytes": 469, "rx_bytes": 0},
                {"id": 2, "inbound": "ebpf/ebpf-in", "outbound": "direct", "host": "ebpf-slash.example.org", "status": "completed", "error_kind": "", "tx_bytes": 1573, "rx_bytes": 0},
                {"id": 3, "inbound": "ebpf-in", "outbound": "direct", "host": "ebpf-plain.example.org", "status": "completed", "error_kind": "", "tx_bytes": 469, "rx_bytes": 0},
                {"id": 4, "inbound": "ebpf-in", "outbound": "direct", "host": "ebpf-plain.example.org", "status": "completed", "error_kind": "", "tx_bytes": 469, "rx_bytes": 0},
                {"id": 5, "inbound": "tun/tun-in", "outbound": "direct", "host": "tun-slash.example.org", "status": "completed", "error_kind": "", "tx_bytes": 469, "rx_bytes": 0},
                {"id": 6, "inbound": "tun/tun-in", "outbound": "direct", "host": "tun-slash.example.org", "status": "completed", "error_kind": "", "tx_bytes": 469, "rx_bytes": 0},
                {"id": 7, "inbound": "mixed-in", "outbound": "direct", "host": "mixed.example.org", "status": "completed", "error_kind": "", "tx_bytes": 469, "rx_bytes": 0},
                {"id": 8, "inbound": "mixed-in", "outbound": "direct", "host": "mixed.example.org", "status": "completed", "error_kind": "", "tx_bytes": 469, "rx_bytes": 0},
                {"id": 9, "inbound": "socks/socks-in", "outbound": "direct", "host": "socks.example.org", "status": "completed", "error_kind": "", "tx_bytes": 469, "rx_bytes": 0},
                {"id": 10, "inbound": "socks/socks-in", "outbound": "direct", "host": "socks.example.org", "status": "completed", "error_kind": "", "tx_bytes": 469, "rx_bytes": 0}
            ]
        });

        let default_cands = extract_direct_failure_candidates(None, Some(&flight), "default");
        assert!(
            default_cands.is_empty(),
            "default mode must not select short completed ebpf/tun records: {default_cands:?}"
        );

        let plus_cands = extract_direct_failure_candidates(None, Some(&flight), "plus");
        assert_eq!(
            plus_cands,
            vec![
                "ebpf-slash.example.org".to_string(),
                "ebpf-plain.example.org".to_string(),
                "tun-slash.example.org".to_string(),
            ]
        );
    }

    #[test]
    fn select_candidates_enforces_exclusions_cooldown_rate_limits_and_probe_confirmation_gate() {
        let mut store = RouterStoreData::default();
        store.settings.smart_detect_exclude = vec!["excluded.example.org".to_string()];

        let mut rt = SmartDetectRuntimeState::default();
        let now = 1_800_000_000i64;
        record_probe_feedback(
            &mut rt,
            "cooled-down.example.org",
            ProbeFeedback::Positive,
            now - 60,
        );

        let candidates = vec![
            "excluded.example.org".to_string(),
            "cooled-down.example.org".to_string(),
            "one.example.org".to_string(),
            "two.example.org".to_string(),
            "three.example.org".to_string(),
            "four.example.org".to_string(),
        ];

        let ready = select_candidates_for_probe(&mut rt, candidates, &store, true, now);
        assert_eq!(
            ready,
            vec![
                "one.example.org".to_string(),
                "two.example.org".to_string(),
                "three.example.org".to_string(),
            ],
            "must skip excluded/cooldown hosts and cap probes per tick at MAX_PROBES_PER_TICK"
        );

        // Rule application requires active probe confirmation: direct_ok=false, verdict=proxy_confirmed, no exclude_reason.
        let mk_outcome =
            |direct_ok: bool,
             verdict: &str,
             matched_section: Option<&str>,
             exclude_reason: Option<&str>| SmartDetectProbeOutcome {
                domain: "www.instagram.com".to_string(),
                saved_rule: "www.instagram.com".to_string(),
                direct_ok,
                direct_ms: if direct_ok { Some(35) } else { None },
                matched_section: matched_section.map(str::to_string),
                matched_outbound: matched_section.map(|_| "node-1".to_string()),
                proxy_ms: Some(149),
                tested_sections: Vec::new(),
                verdict: verdict.to_string(),
                exclude_reason: exclude_reason.map(str::to_string),
                applied: false,
            };

        assert_eq!(
            probe_outcome_confirmed_section(&mk_outcome(
                true,
                "direct_reachable",
                Some("dynamic_vpn"),
                None
            )),
            None
        );
        assert_eq!(
            probe_outcome_confirmed_section(&mk_outcome(
                true,
                "proxy_confirmed",
                Some("dynamic_vpn"),
                None
            )),
            None
        );
        assert_eq!(
            probe_outcome_confirmed_section(&mk_outcome(
                false,
                "excluded_by_rule",
                Some("dynamic_vpn"),
                Some("smart_detect_exclude:instagram.com")
            )),
            None
        );
        assert_eq!(
            probe_outcome_confirmed_section(&mk_outcome(
                false,
                "unreachable_everywhere",
                None,
                None
            )),
            None
        );
        assert_eq!(
            probe_outcome_confirmed_section(&mk_outcome(
                false,
                "proxy_confirmed",
                Some("dynamic_vpn"),
                None
            )),
            Some("dynamic_vpn")
        );
    }

    #[test]
    fn exclusion_trs_tokens_collect_and_normalize() {
        let mut store = RouterStoreData::default();
        store.settings.smart_detect_exclude_lists =
            vec!["trs-russia_outside.trs".to_string(), "geo-ru".to_string()];
        store.sections.push(RoutingSection {
            id: "DirectExclude".to_string(),
            enabled: true,
            action: "direct".to_string(),
            ..Default::default()
        });
        store.conditions.push(crate::store::TrafficCondition {
            id: "cond_direct".to_string(),
            enabled: true,
            community_lists: vec![
                "ru-direct".to_string(),
                "trs-russia_outside.trs".to_string(),
            ],
            ..Default::default()
        });
        store
            .sections
            .last_mut()
            .unwrap()
            .condition_refs
            .push("cond_direct".to_string());

        let tokens = collect_exclusion_trs_tokens(&store);
        assert_eq!(
            tokens,
            vec![
                "russia_outside".to_string(),
                "geo-ru".to_string(),
                "ru-direct".to_string(),
            ]
        );
    }

    #[test]
    fn apply_detected_domain_skips_composite_condition() {
        let mut candidate = RouterStoreData::default();
        candidate.outbound_sources.clear();
        candidate.outbound_sources.push(OutboundSource {
            id: "src_vpn".to_string(),
            enabled: true,
            source_type: "urls".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@203.0.113.10:443#NL".to_string(),
            ],
            ..Default::default()
        });

        candidate.conditions.push(crate::store::TrafficCondition {
            id: "c_discord".to_string(),
            enabled: true,
            condition_type: "atomic".to_string(),
            user_domains: vec!["discord.com".to_string()],
            ..Default::default()
        });
        candidate.conditions.push(crate::store::TrafficCondition {
            id: "cond_vpn_policy".to_string(),
            enabled: true,
            condition_type: "all".to_string(),
            children: vec!["c_discord".to_string()],
            ..Default::default()
        });
        candidate.conditions.push(crate::store::TrafficCondition {
            id: "cond_atomic".to_string(),
            enabled: true,
            condition_type: "atomic".to_string(),
            ..Default::default()
        });

        candidate.sections.push(RoutingSection {
            id: "vpn".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            outbound_source_refs: vec!["src_vpn".to_string()],
            condition_refs: vec!["cond_vpn_policy".to_string()],
            ..Default::default()
        });
        candidate.sections.push(RoutingSection {
            id: "sec_atomic".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            outbound_source_refs: vec!["src_vpn".to_string()],
            condition_refs: vec!["cond_atomic".to_string()],
            ..Default::default()
        });

        // Composite condition must NOT receive the detected domain
        let outcome = insert_domain_into_section_and_linked_condition(
            &mut candidate,
            "vpn",
            "detected.example",
        )
        .expect("insert into composite-linked section")
        .expect("changed");
        assert!(outcome.1.is_none());
        assert!(outcome.2.is_none());
        assert_eq!(
            candidate
                .sections
                .iter()
                .find(|s| s.id == "vpn")
                .unwrap()
                .user_domains,
            vec!["detected.example".to_string()]
        );
        assert!(
            candidate
                .conditions
                .iter()
                .find(|c| c.id == "cond_vpn_policy")
                .unwrap()
                .user_domains
                .is_empty(),
            "composite condition must remain untouched"
        );

        // Plain atomic condition still mirrors the domain
        let atomic_outcome = insert_domain_into_section_and_linked_condition(
            &mut candidate,
            "sec_atomic",
            "atomic.example",
        )
        .expect("insert into atomic-linked section")
        .expect("changed");
        assert_eq!(atomic_outcome.1.as_deref(), Some("cond_atomic"));
        assert_eq!(
            candidate
                .conditions
                .iter()
                .find(|c| c.id == "cond_atomic")
                .unwrap()
                .user_domains,
            vec!["atomic.example".to_string()]
        );

        let batch = stage_detected_domains_batch(
            &mut candidate,
            &[
                ("vpn".to_string(), "one.example".to_string()),
                ("sec_atomic".to_string(), "two.example".to_string()),
                ("vpn".to_string(), "one.example".to_string()),
            ],
        )
        .expect("batch staging succeeds");
        assert_eq!(batch.len(), 2);
        assert!(
            candidate
                .sections
                .iter()
                .find(|s| s.id == "vpn")
                .unwrap()
                .user_domains
                .contains(&"one.example".to_string())
        );
        assert!(
            candidate
                .conditions
                .iter()
                .find(|c| c.id == "cond_atomic")
                .unwrap()
                .user_domains
                .contains(&"two.example".to_string())
        );
    }

    #[test]
    fn normalize_candidate_host_rejects_reserved_test_and_invalid_domains() {
        assert_eq!(normalize_candidate_host("nonexistent.invalid"), None);
        assert_eq!(normalize_candidate_host("probe.test"), None);
        assert_eq!(normalize_candidate_host("demo.example"), None);
        assert_eq!(normalize_candidate_host("router.home.arpa"), None);
        assert_eq!(
            normalize_candidate_host("cdn.discordapp.com"),
            Some("cdn.discordapp.com".to_string())
        );
    }

    #[test]
    fn resolve_leaf_outbound_follows_nested_groups_and_guards_cycles() {
        let proxies = json!({
            "proxies": {
                "sel-vpn": { "type": "Selector", "now": "bal-vpn" },
                "bal-vpn": { "type": "URLTest", "now": "node-de-1" },
                "node-de-1": { "type": "VLESS" },
                "loop-a": { "type": "Selector", "now": "loop-b" },
                "loop-b": { "type": "Fallback", "now": "loop-a" }
            }
        });
        assert_eq!(
            resolve_leaf_outbound_from_proxies_json(&proxies, "sel-vpn"),
            Some("node-de-1".to_string())
        );
        assert_eq!(
            resolve_leaf_outbound_from_proxies_json(&proxies, "node-de-1"),
            Some("node-de-1".to_string())
        );
        assert_eq!(
            resolve_leaf_outbound_from_proxies_json(&proxies, "loop-a"),
            None
        );
    }

    #[test]
    fn explain_domain_exclusion_reports_matching_source() {
        let mut data = RouterStoreData::default();
        data.settings.smart_detect_exclude = vec!["internal.corp".to_string()];
        data.conditions.push(crate::store::TrafficCondition {
            id: "cond_direct".to_string(),
            enabled: true,
            domains: vec!["bank.ru".to_string()],
            ..Default::default()
        });
        data.sections.push(crate::store::RoutingSection {
            id: "sec_direct".to_string(),
            enabled: true,
            condition_refs: vec!["cond_direct".to_string()],
            user_domains: vec!["custom.sec".to_string()],
            ..Default::default()
        });
        assert_eq!(
            explain_domain_exclusion("api.internal.corp", &data).as_deref(),
            Some("smart_detect_exclude:internal.corp")
        );
        assert_eq!(
            explain_domain_exclusion("online.bank.ru", &data).as_deref(),
            Some("condition:cond_direct")
        );
        assert_eq!(
            explain_domain_exclusion("custom.sec", &data).as_deref(),
            Some("section:sec_direct")
        );
        assert_eq!(explain_domain_exclusion("unmatched.org", &data), None);
    }

    #[test]
    fn adaptive_backoff_differentiates_direct_vs_unreachable_and_decays_cleanly() {
        let mut st = SmartDetectRuntimeState::default();

        // DirectReachable ladder is capped at 1800s (30m) so silent censorship shifts recover faster.
        record_probe_feedback(
            &mut st,
            "direct-flaky.example.org",
            ProbeFeedback::DirectReachable,
            1000,
        );
        assert_eq!(st.cooldowns["direct-flaky.example.org"].expires_at, 1300);
        assert_eq!(st.cooldowns["direct-flaky.example.org"].neg_step, 1);

        record_probe_feedback(
            &mut st,
            "direct-flaky.example.org",
            ProbeFeedback::DirectReachable,
            1400,
        );
        assert_eq!(st.cooldowns["direct-flaky.example.org"].expires_at, 2000); // +600s
        record_probe_feedback(
            &mut st,
            "direct-flaky.example.org",
            ProbeFeedback::DirectReachable,
            2100,
        );
        assert_eq!(st.cooldowns["direct-flaky.example.org"].expires_at, 3300); // +1200s
        record_probe_feedback(
            &mut st,
            "direct-flaky.example.org",
            ProbeFeedback::DirectReachable,
            3400,
        );
        assert_eq!(st.cooldowns["direct-flaky.example.org"].expires_at, 5200); // +1800s cap
        record_probe_feedback(
            &mut st,
            "direct-flaky.example.org",
            ProbeFeedback::DirectReachable,
            5300,
        );
        assert_eq!(st.cooldowns["direct-flaky.example.org"].expires_at, 7100); // still 1800s cap

        // After decay_at (5300 + 1800 + 3600 = 10700), backoff decays back to step 0 (300s).
        record_probe_feedback(
            &mut st,
            "direct-flaky.example.org",
            ProbeFeedback::DirectReachable,
            11000,
        );
        assert_eq!(st.cooldowns["direct-flaky.example.org"].expires_at, 11300);
        assert_eq!(st.cooldowns["direct-flaky.example.org"].neg_step, 1);

        // UnreachableEverywhere with unhealthy target proxy does NOT advance backoff.
        record_probe_feedback(
            &mut st,
            "proxy-outage.example.org",
            ProbeFeedback::UnreachableEverywhere {
                targets_healthy: false,
            },
            2000,
        );
        assert_eq!(st.cooldowns["proxy-outage.example.org"].expires_at, 2060);
        assert_eq!(st.cooldowns["proxy-outage.example.org"].neg_step, 0);
        assert_eq!(
            st.cooldowns["proxy-outage.example.org"].kind,
            CooldownKind::TransientRetry
        );
    }

    #[test]
    fn bounded_maps_evict_soonest_expiry_and_never_starve_new_candidates() {
        let mut st = SmartDetectRuntimeState::default();
        let data = RouterStoreData::default();

        // Fill cooldowns to MAX_COOLDOWNS; while all entries are still within decay, adding a
        // newcomer must evict the soonest-expiring entry (`h0.zone0.org`) rather than overflow.
        for i in 0..MAX_COOLDOWNS {
            let host = format!("h{i}.zone{}.org", i % 200);
            record_probe_feedback(
                &mut st,
                &host,
                ProbeFeedback::DirectReachable,
                1000 + i as i64,
            );
        }
        assert_eq!(st.cooldowns.len(), MAX_COOLDOWNS);
        record_probe_feedback(
            &mut st,
            "newcomer.unique.org",
            ProbeFeedback::DirectReachable,
            1600,
        );
        assert_eq!(st.cooldowns.len(), MAX_COOLDOWNS);
        assert!(st.cooldowns.contains_key("newcomer.unique.org"));
        assert!(!st.cooldowns.contains_key("h0.zone0.org"));

        // Past decay_at (1000 + 300 + 3600 = 4900), trimming reclaims decayed entries cleanly.
        record_probe_feedback(
            &mut st,
            "post-decay.unique.org",
            ProbeFeedback::DirectReachable,
            5000,
        );
        assert!(st.cooldowns.len() < MAX_COOLDOWNS);
        assert!(st.cooldowns.contains_key("post-decay.unique.org"));

        // Flood > MAX_STREAKS single-hit hosts followed by a real blocked candidate in Plus mode:
        // must evict oldest/lowest streak instead of `break`-starving the trailing candidate.
        let mut candidates: Vec<String> = (0..(MAX_STREAKS + 25))
            .map(|i| format!("flood-{i}.noise{}.org", i % 50))
            .collect();
        candidates.push("real-victim.target.org".to_string());

        let picked = select_candidates_for_probe(&mut st, candidates, &data, true, 6000);
        assert_eq!(st.streaks.len(), MAX_STREAKS);
        assert_eq!(picked.len(), MAX_PROBES_PER_TICK);
        assert!(st.streaks.contains_key("real-victim.target.org"));
    }

    #[test]
    fn plus_mode_preserves_immediate_fresh_triggers_while_suppressing_flaky_and_dead_zones() {
        let mut st = SmartDetectRuntimeState::default();
        let data = RouterStoreData::default();

        // 1. Fresh candidate in Plus mode fires immediately (0 extra ticks delay).
        let t0 = select_candidates_for_probe(
            &mut st,
            vec!["fresh.blocked.org".to_string()],
            &data,
            true,
            1000,
        );
        assert_eq!(t0, vec!["fresh.blocked.org".to_string()]);

        // 2. Previously negative-probed host whose cooldown just expired requires 2-tick >=30s confirm.
        record_probe_feedback(
            &mut st,
            "flaky.isp.org",
            ProbeFeedback::DirectReachable,
            1000,
        );
        assert_eq!(st.cooldowns["flaky.isp.org"].expires_at, 1300);

        // At t=1310 cooldown expired, but neg_step==1 -> single hit must wait for confirmation.
        let t1 = select_candidates_for_probe(
            &mut st,
            vec!["flaky.isp.org".to_string()],
            &data,
            true,
            1310,
        );
        assert!(t1.is_empty());
        // 30s later, persistent second hit confirms and probes.
        let t2 = select_candidates_for_probe(
            &mut st,
            vec!["flaky.isp.org".to_string()],
            &data,
            true,
            1340,
        );
        assert_eq!(t2, vec!["flaky.isp.org".to_string()]);

        // 3. Mixed zone: 2 dead siblings + 1 blocked sibling under same eTLD+1 must NOT lock out the blocked sibling.
        record_probe_feedback(
            &mut st,
            "t1.mixed-site.org",
            ProbeFeedback::UnreachableEverywhere {
                targets_healthy: true,
            },
            2000,
        );
        record_probe_feedback(
            &mut st,
            "t2.mixed-site.org",
            ProbeFeedback::UnreachableEverywhere {
                targets_healthy: true,
            },
            2030,
        );
        // Zone has 2 unreachable_everywhere hits: new sibling requires 2 ticks >=30s and is deprioritized
        // behind fresh zones, yet still gets detected (not dropped for 3600s!).
        let m1 = select_candidates_for_probe(
            &mut st,
            vec![
                "blocked-api.mixed-site.org".to_string(),
                "fresh-other.org".to_string(),
            ],
            &data,
            true,
            2060,
        );
        assert_eq!(m1, vec!["fresh-other.org".to_string()]);
        let m2 = select_candidates_for_probe(
            &mut st,
            vec!["blocked-api.mixed-site.org".to_string()],
            &data,
            true,
            2090,
        );
        assert_eq!(m2, vec!["blocked-api.mixed-site.org".to_string()]);
    }

    #[test]
    fn wildcard_suffix_exact_keyword_and_root_expansion_rules_match_config_gen() {
        let mut data = RouterStoreData::default();
        data.settings.smart_detect_exclude = vec![
            "full:exact.example.org".to_string(),
            "*.wild.example.org".to_string(),
            ".dot.example.org".to_string(),
            "keyword:intranet".to_string(),
            "multi-a.example.net, domain_suffix:multi-b.example.net # inline comment".to_string(),
        ];

        // `full:` matches exact host only, NEVER subdomains.
        assert!(is_domain_excluded_or_routed("exact.example.org", &data));
        assert!(!is_domain_excluded_or_routed(
            "api.exact.example.org",
            &data
        ));

        // Wildcard `*.`, `.` and `domain_suffix:` match both base and subdomains.
        assert!(is_domain_excluded_or_routed("wild.example.org", &data));
        assert!(is_domain_excluded_or_routed("cdn.wild.example.org", &data));
        assert!(is_domain_excluded_or_routed("a.dot.example.org", &data));
        assert!(is_domain_excluded_or_routed(
            "sub.multi-a.example.net",
            &data
        ));
        assert!(is_domain_excluded_or_routed(
            "sub.multi-b.example.net",
            &data
        ));

        // Keyword rules match substrings.
        assert!(is_domain_excluded_or_routed("git.intranet.corp", &data));
        assert!(!is_domain_excluded_or_routed("notwild.example.org", &data));

        // Root expansion must refuse collapsing `blocked.example.com` -> `example.com` when `full:example.com`
        // is excluded (otherwise `blocked.example.com` would falsely become `excluded_by_rule`).
        assert_eq!(
            expand_to_registrable_domain(
                "blocked.example.com",
                true,
                &["full:example.com".to_string()]
            ),
            "blocked.example.com"
        );
        assert_eq!(
            expand_to_registrable_domain("myblog.blogspot.com", true, &[]),
            "myblog.blogspot.com"
        );
        assert_eq!(
            expand_to_registrable_domain("sub.myblog.blogspot.com", true, &[]),
            "myblog.blogspot.com"
        );

        // `collect_expansion_exclusion_rules` includes direct/block domains and section exclude_domains.
        data.sections.push(RoutingSection {
            id: "vpn".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            exclude_domains: vec!["allow.service.org".to_string()],
            ..Default::default()
        });
        data.sections.push(RoutingSection {
            id: "direct".to_string(),
            enabled: true,
            action: "direct".to_string(),
            domains: vec!["bank.corp.org".to_string()],
            ..Default::default()
        });
        let guards = collect_expansion_exclusion_rules(&data, &["vpn".to_string()]);
        assert_eq!(
            expand_to_registrable_domain("bad.service.org", true, &guards),
            "bad.service.org"
        );
        assert_eq!(
            expand_to_registrable_domain("bad.corp.org", true, &guards),
            "bad.corp.org"
        );
    }

    #[test]
    fn persisted_cooldowns_v2_roundtrips_without_shifting_expiring_entries() {
        let now = 2_000_000_000i64;
        // An entry with 30s remaining must NOT be misclassified as legacy and extended by +300s.
        let mut entries = HashMap::new();
        entries.insert(
            "soon-expiring.example.org".to_string(),
            CooldownEntry {
                expires_at: now + 30,
                decay_at: now + 3630,
                neg_step: 1,
                kind: CooldownKind::DirectReachable,
            },
        );
        let raw_v2 = serde_json::to_string(&PersistedCooldownCache { v: 2, entries }).unwrap();
        let loaded_v2 = parse_persisted_cooldowns(&raw_v2, now);
        assert_eq!(loaded_v2["soon-expiring.example.org"].expires_at, now + 30);

        // Legacy recorded_at map converts `now - 50` -> `now + 250` and drops expired `now - 400`.
        let raw_legacy = serde_json::to_string(&HashMap::from([
            ("active.legacy.org".to_string(), now - 50),
            ("expired.legacy.org".to_string(), now - 400),
        ]))
        .unwrap();
        let loaded_legacy = parse_persisted_cooldowns(&raw_legacy, now);
        assert_eq!(loaded_legacy["active.legacy.org"].expires_at, now + 250);
        assert!(!loaded_legacy.contains_key("expired.legacy.org"));
    }

    #[test]
    fn network_and_proxy_recovery_invalidates_negative_backoff_while_preserving_config_priority() {
        let mut st = SmartDetectRuntimeState::default();
        let mut data = RouterStoreData::default();
        data.settings.smart_detect_mode = "plus".to_string();
        let fp1 = compute_smart_detect_config_fingerprint(&data);

        observe_runtime_context(
            &mut st,
            SmartDetectTickContext {
                core_running: true,
                wan_healthy: true,
                dns_healthy: true,
                targets_healthy: true,
                config_fingerprint: fp1,
                outbound_fingerprint: 1,
                wan_failover_switch_ts: 0,
            },
            1000,
        );

        // Escalate both a direct-flaky host and an unreachable dead host.
        for t in [1000, 1400] {
            record_probe_feedback(
                &mut st,
                "shifted.service.org",
                ProbeFeedback::DirectReachable,
                t,
            );
            record_probe_feedback(
                &mut st,
                "dead.iot.org",
                ProbeFeedback::UnreachableEverywhere {
                    targets_healthy: true,
                },
                t,
            );
        }
        assert!(st.cooldowns["shifted.service.org"].expires_at > 1900);
        assert!(st.cooldowns["dead.iot.org"].expires_at > 2200);

        // Proxy outage -> proxy recovery clears UnreachableEverywhere, keeps DirectReachable.
        observe_runtime_context(
            &mut st,
            SmartDetectTickContext {
                core_running: true,
                wan_healthy: true,
                dns_healthy: true,
                targets_healthy: false,
                config_fingerprint: fp1,
                outbound_fingerprint: 1,
                wan_failover_switch_ts: 0,
            },
            1500,
        );
        observe_runtime_context(
            &mut st,
            SmartDetectTickContext {
                core_running: true,
                wan_healthy: true,
                dns_healthy: true,
                targets_healthy: true,
                config_fingerprint: fp1,
                outbound_fingerprint: 1,
                wan_failover_switch_ts: 0,
            },
            1530,
        );
        assert!(st.cooldowns["shifted.service.org"].expires_at > 1900);
        assert_eq!(st.cooldowns["dead.iot.org"].expires_at, 1530);

        // WAN drop -> WAN recovery expires DirectReachable too and resets neg_step=0.
        observe_runtime_context(
            &mut st,
            SmartDetectTickContext {
                core_running: true,
                wan_healthy: false,
                dns_healthy: true,
                targets_healthy: true,
                config_fingerprint: fp1,
                outbound_fingerprint: 1,
                wan_failover_switch_ts: 0,
            },
            1600,
        );
        observe_runtime_context(
            &mut st,
            SmartDetectTickContext {
                core_running: true,
                wan_healthy: true,
                dns_healthy: true,
                targets_healthy: true,
                config_fingerprint: fp1,
                outbound_fingerprint: 1,
                wan_failover_switch_ts: 0,
            },
            1630,
        );
        assert_eq!(st.cooldowns["shifted.service.org"].expires_at, 1630);
        assert_eq!(st.cooldowns["shifted.service.org"].neg_step, 0);

        // On tick at 1630, `shifted.service.org` (prior DirectReachable) takes priority ahead of `dead.iot.org`.
        let ready = select_candidates_for_probe(
            &mut st,
            vec![
                "dead.iot.org".to_string(),
                "shifted.service.org".to_string(),
            ],
            &data,
            true,
            1630,
        );
        assert_eq!(
            ready,
            vec![
                "shifted.service.org".to_string(),
                "dead.iot.org".to_string(),
            ]
        );

        // Adding a learned `user_domains` rule must NOT alter `config_fingerprint`.
        data.sections.push(mk_section("vpn", "proxy", "proxy", &[]));
        let fp_before_ud = compute_smart_detect_config_fingerprint(&data);
        data.sections[0]
            .user_domains
            .push("learned.example.org".to_string());
        assert_eq!(compute_smart_detect_config_fingerprint(&data), fp_before_ud);
    }

    #[tokio::test]
    async fn stateful_tick_harness_verifies_plus_short_tls_cdn_dedup_proxy_and_wan_recovery() {
        Box::pin(run_stateful_tick_harness_impl()).await;
    }

    async fn run_stateful_tick_harness_impl() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        #[derive(Default)]
        struct MockCoreWorld {
            proxy_up: AtomicBool,
            anomalies_json: std::sync::Mutex<Value>,
            flight_json: std::sync::Mutex<Value>,
            blocked_direct_fail: std::sync::Mutex<HashSet<String>>,
            delay_batch_calls: AtomicUsize,
            probed_hosts: std::sync::Mutex<Vec<String>>,
        }

        let world = Arc::new(MockCoreWorld {
            proxy_up: AtomicBool::new(true),
            anomalies_json: std::sync::Mutex::new(json!({"hosts": []})),
            flight_json: std::sync::Mutex::new(json!({"records": []})),
            blocked_direct_fail: std::sync::Mutex::new(HashSet::from([
                "instagram.com".to_string(),
                "cdn-storm.org".to_string(),
                "vpn-test.org".to_string(),
            ])),
            delay_batch_calls: AtomicUsize::new(0),
            probed_hosts: std::sync::Mutex::new(Vec::new()),
        });

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock clash api");
        let port = listener.local_addr().unwrap().port();
        let world_srv = Arc::clone(&world);
        let srv_handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let w = Arc::clone(&world_srv);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 16384];
                    let mut total = 0usize;
                    let mut content_len = 0usize;
                    let mut header_end = None;
                    while total < buf.len() {
                        let Ok(n) = sock.read(&mut buf[total..]).await else {
                            return;
                        };
                        if n == 0 {
                            break;
                        }
                        total += n;
                        if header_end.is_none()
                            && let Some(pos) =
                                buf[..total].windows(4).position(|win| win == b"\r\n\r\n")
                        {
                            let h_end = pos + 4;
                            header_end = Some(h_end);
                            let hdr = String::from_utf8_lossy(&buf[..h_end]);
                            for line in hdr.lines() {
                                if let Some((k, v)) = line.split_once(':')
                                    && k.trim().eq_ignore_ascii_case("content-length")
                                {
                                    content_len = v.trim().parse::<usize>().unwrap_or(0);
                                }
                            }
                        }
                        if let Some(h_end) = header_end
                            && total >= h_end + content_len
                        {
                            break;
                        }
                    }
                    let req_head = String::from_utf8_lossy(&buf[..header_end.unwrap_or(total)]);
                    let first_line = req_head.lines().next().unwrap_or("");
                    let mut parts = first_line.split_whitespace();
                    let method = parts.next().unwrap_or("GET");
                    let path = parts.next().unwrap_or("/");
                    let body_str = if let Some(h_end) = header_end {
                        String::from_utf8_lossy(&buf[h_end..total.min(h_end + content_len)])
                            .to_string()
                    } else {
                        String::new()
                    };

                    let resp_body = if path.starts_with("/tachyon/anomalies") {
                        w.anomalies_json.lock().unwrap().to_string()
                    } else if path.starts_with("/tachyon/flight") {
                        w.flight_json.lock().unwrap().to_string()
                    } else if path == "/proxies" {
                        json!({
                            "proxies": {
                                "bal-vpn": { "type": "Selector", "now": "node-1" },
                                "node-1": { "type": "VLESS" }
                            }
                        })
                        .to_string()
                    } else if method == "POST" && path == "/tachyon/delay-batch" {
                        w.delay_batch_calls.fetch_add(1, Ordering::SeqCst);
                        let req_json: Value = serde_json::from_str(&body_str).unwrap_or_default();
                        let url = req_json.get("url").and_then(Value::as_str).unwrap_or("");
                        let host = url
                            .strip_prefix("https://")
                            .and_then(|s| s.split('/').next())
                            .unwrap_or("")
                            .to_string();
                        let names: Vec<String> = req_json
                            .get("names")
                            .and_then(Value::as_array)
                            .map(|a| {
                                a.iter()
                                    .filter_map(Value::as_str)
                                    .map(str::to_string)
                                    .collect()
                            })
                            .unwrap_or_default();
                        if names.iter().any(|n| n != "direct") {
                            w.probed_hosts.lock().unwrap().push(host.clone());
                        }
                        let direct_fails = {
                            let set = w.blocked_direct_fail.lock().unwrap();
                            set.iter().any(|rule| host_matches_domain_rule(&host, rule))
                        };
                        let proxy_up = w.proxy_up.load(Ordering::SeqCst);
                        let mut results = serde_json::Map::new();
                        for name in names {
                            if name == "direct" {
                                if !direct_fails {
                                    results.insert(name, json!({ "delay": 25 }));
                                }
                            } else if proxy_up {
                                results.insert(name, json!({ "delay": 95 }));
                            }
                        }
                        json!({ "results": results }).to_string()
                    } else {
                        json!({ "ok": true }).to_string()
                    };

                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp_body.len(),
                        resp_body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        let dir = std::env::temp_dir().join(format!(
            "tachyon_sd_stateful_{}_{}",
            std::process::id(),
            unix_now_secs()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let core_cfg_path = dir.join("core-cfg.json");
        std::fs::write(
            &core_cfg_path,
            serde_json::json!({
                "experimental": {
                    "clash_api": {
                        "external_controller": format!("127.0.0.1:{port}"),
                        "secret": ""
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
        let store_path = dir.join("store.json");
        let cooldown_path = dir.join("seen.json");
        let state = AppState::load_or_create(&store_path).expect("load store");
        {
            let mut d = state.data.write().await;
            d.settings.clash_api_addr = format!("127.0.0.1:{port}");
            d.settings.clash_api_secret.clear();
            d.settings.core_config_path = core_cfg_path.to_string_lossy().into_owned();
            d.settings.core_bin_path = dir.join("no-core-bin").to_string_lossy().into_owned();
            d.settings.smart_detect = true;
            d.settings.smart_detect_mode = "plus".to_string();
            d.settings.smart_detect_expand_to_root = true;
            d.settings.smart_detect_section = "vpn".to_string();
            d.settings.ai_persistent_smart_detect = true;
            d.outbound_sources.clear();
            d.outbound_sources.push(OutboundSource {
                id: "src_vpn".to_string(),
                enabled: true,
                source_type: "urls".to_string(),
                proxy_links: vec![
                    "vless://11111111-1111-1111-1111-111111111111@203.0.113.10:443#DE".to_string(),
                ],
                cached_nodes: vec![crate::store::ParsedProxyNode {
                    tag: "DE".to_string(),
                    protocol: "vless".to_string(),
                    server: "203.0.113.10".to_string(),
                    server_port: 443,
                    country: "DE".to_string(),
                    raw_uri: "vless://11111111-1111-1111-1111-111111111111@203.0.113.10:443#DE"
                        .to_string(),
                    outbound_json: serde_json::json!({
                        "type": "vless",
                        "tag": "DE",
                        "server": "203.0.113.10",
                        "server_port": 443,
                        "uuid": "11111111-1111-1111-1111-111111111111"
                    }),
                }],
                ..Default::default()
            });
            d.sections.clear();
            d.sections.push(RoutingSection {
                id: "vpn".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                outbound_source_refs: vec!["src_vpn".to_string()],
                ..Default::default()
            });
        }
        {
            let mut live = state.live.write().await;
            live.core_running = true;
            live.core_pid = Some(std::process::id());
            live.wan_healthy = true;
            live.dns_healthy = true;
            live.config_drift = false;
            live.outbound_health
                .push(crate::store::OutboundHealthEntry {
                    tag: "node-1".to_string(),
                    kind: "vless".to_string(),
                    dial_ok: 10,
                    ..Default::default()
                });
        }
        let core = CoreManager::new(Arc::clone(&state));
        let rt_lock = RwLock::new(SmartDetectRuntimeState::default());

        // Phase 1: Plus short-TLS (#692) + blocked CDN storm intra-tick deduplication.
        *world.flight_json.lock().unwrap() = json!({
            "records": [
                {"inbound": "tproxy-in", "outbound": "direct", "host": "www.instagram.com", "status": "completed", "error_kind": "", "tx_bytes": 464, "rx_bytes": 2171},
                {"inbound": "tproxy-in", "outbound": "direct", "host": "www.instagram.com", "status": "completed", "error_kind": "", "tx_bytes": 464, "rx_bytes": 2171},
                {"inbound": "tproxy-in", "outbound": "direct", "host": "s0.cdn-storm.org", "status": "error", "error_kind": "timeout"},
                {"inbound": "tproxy-in", "outbound": "direct", "host": "s1.cdn-storm.org", "status": "error", "error_kind": "timeout"}
            ]
        });
        Box::pin(run_smart_detect_tick_inner(
            &state,
            &core,
            &rt_lock,
            1_800_000_000,
            Some(&cooldown_path),
        ))
        .await;

        let learned_p1 = state.data.read().await.sections[0].user_domains.clone();
        assert!(learned_p1.contains(&"instagram.com".to_string()));
        assert!(learned_p1.contains(&"cdn-storm.org".to_string()));
        let probed_p1 = world.probed_hosts.lock().unwrap().clone();
        assert_eq!(
            probed_p1
                .iter()
                .filter(|h| h.ends_with("cdn-storm.org"))
                .count(),
            1,
            "s1.cdn-storm.org must be skipped intra-tick once s0.cdn-storm.org confirms cdn-storm.org: {probed_p1:?}"
        );

        // Phase 2: Proxy outage produces `unreachable_everywhere`, then proxy recovery resets it in 1 tick!
        world.proxy_up.store(false, Ordering::SeqCst);
        {
            let mut live = state.live.write().await;
            live.outbound_health[0].dial_ok = 0;
            live.outbound_health[0].dial_fail = 5;
            live.outbound_health[0].last_err_class = "connect_timeout".to_string();
        }
        *world.flight_json.lock().unwrap() = json!({"records": []});
        *world.anomalies_json.lock().unwrap() = json!({
            "hosts": [
                {"host": "during-outage.vpn-test.org", "fail_count": 2, "last_outbound": "direct", "last_err_class": "timeout"}
            ]
        });
        Box::pin(run_smart_detect_tick_inner(
            &state,
            &core,
            &rt_lock,
            1_800_000_030,
            Some(&cooldown_path),
        ))
        .await;
        assert!(
            !state.data.read().await.sections[0]
                .user_domains
                .contains(&"vpn-test.org".to_string())
        );

        // Proxy recovers at t+60s: even within 60s transient retry, targets_healthy false->true resets immediately!
        world.proxy_up.store(true, Ordering::SeqCst);
        {
            let mut live = state.live.write().await;
            live.outbound_health[0].dial_ok = 2;
            live.outbound_health[0].dial_fail = 0;
            live.outbound_health[0].last_err_class.clear();
        }
        Box::pin(run_smart_detect_tick_inner(
            &state,
            &core,
            &rt_lock,
            1_800_000_060,
            Some(&cooldown_path),
        ))
        .await;
        assert!(
            state.data.read().await.sections[0]
                .user_domains
                .contains(&"vpn-test.org".to_string()),
            "blocked domain during proxy outage must be re-detected on the first recovery tick"
        );

        // Phase 3: Host probed DirectReachable enters backoff, then WAN drops -> WAN recovers & ISP blocks it.
        *world.anomalies_json.lock().unwrap() = json!({
            "hosts": [
                {"host": "post-wan.shift-test.org", "fail_count": 2, "last_outbound": "direct", "last_err_class": "timeout"}
            ]
        });
        Box::pin(run_smart_detect_tick_inner(
            &state,
            &core,
            &rt_lock,
            1_800_000_090,
            Some(&cooldown_path),
        ))
        .await;
        assert!(
            !state.data.read().await.sections[0]
                .user_domains
                .contains(&"shift-test.org".to_string())
        );
        {
            let rt = rt_lock.read().await;
            assert_eq!(
                rt.cooldowns["post-wan.shift-test.org"].kind,
                CooldownKind::DirectReachable
            );
            assert!(rt.cooldowns["post-wan.shift-test.org"].expires_at > 1_800_000_300);
        }

        // WAN goes down -> tick observes unhealthy early -> WAN returns and ISP now blocks host.
        state.live.write().await.wan_healthy = false;
        Box::pin(run_smart_detect_tick_inner(
            &state,
            &core,
            &rt_lock,
            1_800_000_120,
            Some(&cooldown_path),
        ))
        .await;
        world
            .blocked_direct_fail
            .lock()
            .unwrap()
            .insert("shift-test.org".to_string());
        state.live.write().await.wan_healthy = true;
        Box::pin(run_smart_detect_tick_inner(
            &state,
            &core,
            &rt_lock,
            1_800_000_150,
            Some(&cooldown_path),
        ))
        .await;
        assert!(
            state.data.read().await.sections[0]
                .user_domains
                .contains(&"shift-test.org".to_string()),
            "domain backed off prior to WAN outage must be re-detected immediately upon WAN recovery"
        );

        srv_handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[derive(Default)]
    struct TestClashWorld {
        proxies_json: std::sync::Mutex<Value>,
        anomalies_json: std::sync::Mutex<Value>,
        flight_json: std::sync::Mutex<Value>,
        direct_fail_rules: std::sync::Mutex<HashSet<String>>,
        proxy_fail_tags: std::sync::Mutex<HashSet<String>>,
    }

    async fn spawn_test_clash_env(
        tag: &str,
        world: Arc<TestClashWorld>,
    ) -> (
        std::path::PathBuf,
        Arc<AppState>,
        Arc<CoreManager>,
        tokio::task::JoinHandle<()>,
    ) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test clash api");
        let port = listener.local_addr().unwrap().port();
        let w_srv = Arc::clone(&world);
        let srv_handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let w = Arc::clone(&w_srv);
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 16384];
                    let mut total = 0usize;
                    let mut content_len = 0usize;
                    let mut header_end = None;
                    while total < buf.len() {
                        let Ok(n) = sock.read(&mut buf[total..]).await else {
                            return;
                        };
                        if n == 0 {
                            break;
                        }
                        total += n;
                        if header_end.is_none()
                            && let Some(pos) =
                                buf[..total].windows(4).position(|win| win == b"\r\n\r\n")
                        {
                            let h_end = pos + 4;
                            header_end = Some(h_end);
                            let hdr = String::from_utf8_lossy(&buf[..h_end]);
                            for line in hdr.lines() {
                                if let Some((k, v)) = line.split_once(':')
                                    && k.trim().eq_ignore_ascii_case("content-length")
                                {
                                    content_len = v.trim().parse::<usize>().unwrap_or(0);
                                }
                            }
                        }
                        if let Some(h_end) = header_end
                            && total >= h_end + content_len
                        {
                            break;
                        }
                    }
                    let req_head = String::from_utf8_lossy(&buf[..header_end.unwrap_or(total)]);
                    let first_line = req_head.lines().next().unwrap_or("");
                    let mut parts = first_line.split_whitespace();
                    let method = parts.next().unwrap_or("GET");
                    let path = parts.next().unwrap_or("/");
                    let body_str = if let Some(h_end) = header_end {
                        String::from_utf8_lossy(&buf[h_end..total.min(h_end + content_len)])
                            .to_string()
                    } else {
                        String::new()
                    };

                    let resp_body = if path.starts_with("/tachyon/anomalies") {
                        w.anomalies_json.lock().unwrap().to_string()
                    } else if path.starts_with("/tachyon/flight") {
                        w.flight_json.lock().unwrap().to_string()
                    } else if path == "/proxies" {
                        w.proxies_json.lock().unwrap().to_string()
                    } else if method == "POST" && path == "/tachyon/delay-batch" {
                        let req_json: Value = serde_json::from_str(&body_str).unwrap_or_default();
                        let url = req_json.get("url").and_then(Value::as_str).unwrap_or("");
                        let host = url
                            .strip_prefix("https://")
                            .and_then(|s| s.split('/').next())
                            .unwrap_or("")
                            .to_string();
                        let names: Vec<String> = req_json
                            .get("names")
                            .and_then(Value::as_array)
                            .map(|a| {
                                a.iter()
                                    .filter_map(Value::as_str)
                                    .map(str::to_string)
                                    .collect()
                            })
                            .unwrap_or_default();
                        let direct_fails = {
                            let set = w.direct_fail_rules.lock().unwrap();
                            set.iter().any(|rule| host_matches_domain_rule(&host, rule))
                        };
                        let failed_proxies = w.proxy_fail_tags.lock().unwrap().clone();
                        let mut results = serde_json::Map::new();
                        for name in names {
                            if name == "direct" {
                                if !direct_fails {
                                    results.insert(name, json!({ "delay": 20 }));
                                }
                            } else if !failed_proxies.contains(&name) {
                                results.insert(name, json!({ "delay": 90 }));
                            }
                        }
                        json!({ "results": results }).to_string()
                    } else {
                        json!({ "ok": true }).to_string()
                    };

                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        resp_body.len(),
                        resp_body
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });

        let dir = std::env::temp_dir().join(format!(
            "tachyon_sd_{tag}_{}_{}",
            std::process::id(),
            unix_now_secs()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let core_cfg_path = dir.join("core-cfg.json");
        std::fs::write(
            &core_cfg_path,
            json!({
                "experimental": {
                    "clash_api": {
                        "external_controller": format!("127.0.0.1:{port}"),
                        "secret": ""
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
        let state = AppState::load_or_create(dir.join("store.json")).expect("load store");
        {
            let mut d = state.data.write().await;
            d.settings.clash_api_addr = format!("127.0.0.1:{port}");
            d.settings.clash_api_secret.clear();
            d.settings.core_config_path = core_cfg_path.to_string_lossy().into_owned();
            d.settings.core_bin_path = dir.join("no-core-bin").to_string_lossy().into_owned();
        }
        {
            let mut live = state.live.write().await;
            live.core_running = true;
            live.core_pid = Some(std::process::id());
            live.wan_healthy = true;
            live.dns_healthy = true;
            live.config_drift = false;
        }
        let core = CoreManager::new(Arc::clone(&state));
        (dir, state, core, srv_handle)
    }

    #[test]
    fn trs_match_cache_is_bounded_and_evicts_lru_and_clears_on_config_change() {
        let mut st = SmartDetectRuntimeState::default();
        let base_path = PathBuf::from("/tmp/trs-russia_outside.trs");
        for i in 0..MAX_TRS_MATCH_CACHE {
            let host = format!("host-{i}.example");
            insert_trs_match_cache_bounded(&mut st, &host, &base_path, (100, 0, 512), i % 2 == 0);
        }
        assert_eq!(st.trs_match_cache.len(), MAX_TRS_MATCH_CACHE);

        // Touch entry 0 so it becomes MRU; inserting a newcomer evicts entry 1 (LRU).
        assert_eq!(
            lookup_trs_match_cache(&mut st, "host-0.example", &base_path, (100, 0, 512)),
            Some(true)
        );
        insert_trs_match_cache_bounded(
            &mut st,
            "newcomer.example",
            &base_path,
            (100, 0, 512),
            false,
        );
        assert_eq!(st.trs_match_cache.len(), MAX_TRS_MATCH_CACHE);
        assert!(
            st.trs_match_cache
                .contains_key(&("host-0.example".to_string(), base_path.clone()))
        );
        assert!(
            !st.trs_match_cache
                .contains_key(&("host-1.example".to_string(), base_path.clone()))
        );

        // Mismatch on (mtime, len) invalidates the cached entry immediately.
        assert_eq!(
            lookup_trs_match_cache(&mut st, "host-0.example", &base_path, (101, 0, 512)),
            None
        );
        assert!(
            !st.trs_match_cache
                .contains_key(&("host-0.example".to_string(), base_path.clone()))
        );

        // `config_changed` in `observe_runtime_context` clears the cache completely.
        observe_runtime_context(
            &mut st,
            SmartDetectTickContext {
                core_running: true,
                wan_healthy: true,
                dns_healthy: true,
                targets_healthy: true,
                config_fingerprint: 111,
                outbound_fingerprint: 1,
                wan_failover_switch_ts: 0,
            },
            1000,
        );
        assert!(!st.trs_match_cache.is_empty());
        observe_runtime_context(
            &mut st,
            SmartDetectTickContext {
                core_running: true,
                wan_healthy: true,
                dns_healthy: true,
                targets_healthy: true,
                config_fingerprint: 222,
                outbound_fingerprint: 1,
                wan_failover_switch_ts: 0,
            },
            1030,
        );
        assert!(st.trs_match_cache.is_empty());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn trs_match_cache_hits_and_invalidates_on_file_update_and_config_changed() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!(
            "tachyon_sd_trs_cache_{}_{}",
            std::process::id(),
            unix_now_secs()
        ));
        let rules_dir = dir.join("rulesets");
        std::fs::create_dir_all(&rules_dir).unwrap();
        let trs_path = rules_dir.join("trs-russia_outside.trs");
        std::fs::write(&trs_path, "ru-bank.example\n").unwrap();

        let count_log = dir.join("invocations.log");
        let mock_bin = dir.join("mock-tachyon-core.sh");
        let script = format!(
            "#!/bin/sh\necho 1 >> \"{}\"\nif grep -Fxq \"$4\" \"$5\"; then\n  echo \"[0] match\"\nfi\n",
            count_log.display()
        );
        std::fs::write(&mock_bin, script).unwrap();
        std::fs::set_permissions(&mock_bin, std::fs::Permissions::from_mode(0o755)).unwrap();

        let state = AppState::load_or_create(dir.join("store.json")).expect("load store");
        {
            let mut d = state.data.write().await;
            d.settings.core_bin_path = mock_bin.to_string_lossy().into_owned();
            d.settings.rulesets_dir = rules_dir.to_string_lossy().into_owned();
            d.settings.smart_detect_exclude_lists = vec!["russia_outside".to_string()];
        }
        let core = CoreManager::new(Arc::clone(&state));
        let rt_lock = RwLock::new(SmartDetectRuntimeState::default());
        let data_snap = {
            let guard = state.data.read().await;
            snapshot_smart_detect_tick_store(&guard)
        };
        let fp1 = compute_smart_detect_config_fingerprint(&data_snap);
        {
            let mut rt = rt_lock.write().await;
            observe_runtime_context(
                &mut rt,
                SmartDetectTickContext {
                    core_running: true,
                    wan_healthy: true,
                    dns_healthy: true,
                    targets_healthy: true,
                    config_fingerprint: fp1,
                    outbound_fingerprint: 1,
                    wan_failover_switch_ts: 0,
                },
                1000,
            );
        }

        let spawn_count = || {
            std::fs::read_to_string(&count_log)
                .map(|s| s.lines().count())
                .unwrap_or(0)
        };

        // 1. Cold miss spawns once for positive match, repeat hits cache (0 extra spawns).
        assert_eq!(
            Box::pin(explain_exclusion_trs_match_with_rt(
                &core,
                "ru-bank.example",
                &data_snap,
                &rt_lock,
            ))
            .await
            .as_deref(),
            Some("excluded_trs:russia_outside")
        );
        assert_eq!(spawn_count(), 1);
        assert_eq!(
            Box::pin(explain_exclusion_trs_match_with_rt(
                &core,
                "ru-bank.example",
                &data_snap,
                &rt_lock,
            ))
            .await
            .as_deref(),
            Some("excluded_trs:russia_outside")
        );
        assert_eq!(spawn_count(), 1);

        // 2. Negative result also caches cleanly across repeats.
        assert_eq!(
            Box::pin(explain_exclusion_trs_match_with_rt(
                &core,
                "other.example",
                &data_snap,
                &rt_lock,
            ))
            .await,
            None
        );
        assert_eq!(spawn_count(), 2);
        assert_eq!(
            Box::pin(explain_exclusion_trs_match_with_rt(
                &core,
                "other.example",
                &data_snap,
                &rt_lock,
            ))
            .await,
            None
        );
        assert_eq!(spawn_count(), 2);

        // 3. Updating `.trs` content & mtime invalidates cache automatically.
        std::fs::write(&trs_path, "ru-bank.example\nother.example\n").unwrap();
        let f = std::fs::OpenOptions::new()
            .write(true)
            .open(&trs_path)
            .unwrap();
        let _ = f.set_modified(std::time::SystemTime::now() + Duration::from_secs(5));
        assert_eq!(
            Box::pin(explain_exclusion_trs_match_with_rt(
                &core,
                "other.example",
                &data_snap,
                &rt_lock,
            ))
            .await
            .as_deref(),
            Some("excluded_trs:russia_outside")
        );
        assert_eq!(spawn_count(), 3);

        // 4. `config_changed` invalidates cached entries even when `.trs` file didn't change.
        {
            let mut rt = rt_lock.write().await;
            observe_runtime_context(
                &mut rt,
                SmartDetectTickContext {
                    core_running: true,
                    wan_healthy: true,
                    dns_healthy: true,
                    targets_healthy: true,
                    config_fingerprint: fp1 ^ 0x55,
                    outbound_fingerprint: 1,
                    wan_failover_switch_ts: 0,
                },
                1030,
            );
            assert!(rt.trs_match_cache.is_empty());
        }
        assert_eq!(
            Box::pin(explain_exclusion_trs_match_with_rt(
                &core,
                "ru-bank.example",
                &data_snap,
                &rt_lock,
            ))
            .await
            .as_deref(),
            Some("excluded_trs:russia_outside")
        );
        assert_eq!(spawn_count(), 4);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn storm_guard_enforces_rolling_10m_24h_limits_and_per_section_cap() {
        let mut rt = SmartDetectRuntimeState::default();
        let now = 2_000_000_000i64;

        // 13 recent additions in 10m window leaves 2 slots.
        for i in 0..13 {
            record_auto_apply_timestamps(&mut rt, now - 60 + i, 1);
        }
        let mut section_caps = HashMap::from([(
            "vpn".to_string(),
            (10usize, HashSet::from(["existing.example".to_string()])),
        )]);
        let batch = vec![
            PendingDetect {
                domain: "existing.example".to_string(),
                saved_rule: "existing.example".to_string(),
                section_id: "vpn".to_string(),
                proxy_ms: Some(40),
            },
            PendingDetect {
                domain: "a.example".to_string(),
                saved_rule: "a.example".to_string(),
                section_id: "vpn".to_string(),
                proxy_ms: Some(40),
            },
            PendingDetect {
                domain: "b.example".to_string(),
                saved_rule: "b.example".to_string(),
                section_id: "vpn".to_string(),
                proxy_ms: Some(40),
            },
            PendingDetect {
                domain: "c.example".to_string(),
                saved_rule: "c.example".to_string(),
                section_id: "vpn".to_string(),
                proxy_ms: Some(40),
            },
        ];
        let (accepted, blocked) =
            partition_pending_batch_by_storm_guard(batch, &mut rt, &mut section_caps, now);
        assert_eq!(
            accepted
                .iter()
                .map(|p| p.saved_rule.as_str())
                .collect::<Vec<_>>(),
            vec!["existing.example", "a.example", "b.example"]
        );
        assert_eq!(blocked.len(), 1);
        assert!(matches!(
            blocked[0].1,
            StormBlockReason::RateLimit("rate_limit_10m")
        ));

        // 24h cap: spread 59 additions across older 10m buckets inside 24h -> only 1 slot left.
        let mut rt24 = SmartDetectRuntimeState::default();
        for i in 0..59 {
            record_auto_apply_timestamps(&mut rt24, now - 1200 - (i * 60), 1);
        }
        let mut caps24 = HashMap::from([("vpn".to_string(), (0usize, HashSet::new()))]);
        let (acc24, blk24) = partition_pending_batch_by_storm_guard(
            vec![
                PendingDetect {
                    domain: "d1.example".to_string(),
                    saved_rule: "d1.example".to_string(),
                    section_id: "vpn".to_string(),
                    proxy_ms: Some(40),
                },
                PendingDetect {
                    domain: "d2.example".to_string(),
                    saved_rule: "d2.example".to_string(),
                    section_id: "vpn".to_string(),
                    proxy_ms: Some(40),
                },
            ],
            &mut rt24,
            &mut caps24,
            now,
        );
        assert_eq!(acc24.len(), 1);
        assert!(matches!(
            blk24[0].1,
            StormBlockReason::RateLimit("rate_limit_24h")
        ));
        // Aging past 24h clears timestamps cleanly.
        assert_eq!(
            remaining_auto_apply_budget(&mut rt24, now + AUTO_ADD_DAILY_WINDOW_SECS),
            (MAX_AUTO_ADDS_PER_10M, None)
        );

        // Per-section 500-domain cap blocks new entries at 500 while still accepting duplicates.
        let mut rt_cap = SmartDetectRuntimeState::default();
        let mut caps_full = HashMap::from([(
            "vpn".to_string(),
            (
                MAX_SECTION_USER_DOMAINS,
                HashSet::from(["dup.example".to_string()]),
            ),
        )]);
        let (acc_cap, blk_cap) = partition_pending_batch_by_storm_guard(
            vec![
                PendingDetect {
                    domain: "dup.example".to_string(),
                    saved_rule: "dup.example".to_string(),
                    section_id: "vpn".to_string(),
                    proxy_ms: Some(40),
                },
                PendingDetect {
                    domain: "overflow.example".to_string(),
                    saved_rule: "overflow.example".to_string(),
                    section_id: "vpn".to_string(),
                    proxy_ms: Some(40),
                },
            ],
            &mut rt_cap,
            &mut caps_full,
            now,
        );
        assert_eq!(acc_cap.len(), 1);
        assert_eq!(acc_cap[0].saved_rule, "dup.example");
        assert_eq!(blk_cap.len(), 1);
        assert!(matches!(blk_cap[0].1, StormBlockReason::SectionCap));
    }

    #[tokio::test]
    async fn tick_storm_guard_canary_fail_safe_and_rate_limit_and_section_cap() {
        Box::pin(run_tick_storm_guard_test_impl()).await;
    }

    async fn run_tick_storm_guard_test_impl() {
        let world = Arc::new(TestClashWorld {
            proxies_json: std::sync::Mutex::new(json!({
                "proxies": {
                    "bal-vpn": { "type": "Selector", "now": "node-1" },
                    "node-1": { "type": "VLESS" }
                }
            })),
            anomalies_json: std::sync::Mutex::new(json!({ "hosts": [] })),
            flight_json: std::sync::Mutex::new(json!({
                "records": [
                    {"inbound": "tproxy-in", "outbound": "direct", "host": "canary-victim.example.org", "status": "error", "error_kind": "timeout"}
                ]
            })),
            direct_fail_rules: std::sync::Mutex::new(HashSet::from([
                "canary-victim.example.org".to_string(),
                "manual-override.example.org".to_string(),
                "connectivitycheck.gstatic.com".to_string(),
                "captive.apple.com".to_string(),
                "detectportal.firefox.com".to_string(),
            ])),
            proxy_fail_tags: std::sync::Mutex::new(HashSet::new()),
        });
        let (dir, state, core, srv_handle) =
            spawn_test_clash_env("storm", Arc::clone(&world)).await;
        {
            let mut d = state.data.write().await;
            d.settings.smart_detect = true;
            d.settings.smart_detect_mode = "plus".to_string();
            d.settings.smart_detect_expand_to_root = false;
            d.settings.smart_detect_section = "vpn".to_string();
            d.settings.ai_persistent_smart_detect = true;
            d.outbound_sources = vec![OutboundSource {
                id: "src_vpn".to_string(),
                enabled: true,
                source_type: "urls".to_string(),
                proxy_links: vec![
                    "vless://11111111-1111-1111-1111-111111111111@203.0.113.10:443#DE".to_string(),
                ],
                cached_nodes: vec![crate::store::ParsedProxyNode {
                    tag: "DE".to_string(),
                    protocol: "vless".to_string(),
                    server: "203.0.113.10".to_string(),
                    server_port: 443,
                    country: "DE".to_string(),
                    raw_uri: "vless://11111111-1111-1111-1111-111111111111@203.0.113.10:443#DE"
                        .to_string(),
                    outbound_json: serde_json::json!({
                        "type": "vless",
                        "tag": "DE",
                        "server": "203.0.113.10",
                        "server_port": 443,
                        "uuid": "11111111-1111-1111-1111-111111111111"
                    }),
                }],
                ..Default::default()
            }];
            d.sections = vec![RoutingSection {
                id: "vpn".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                outbound_source_refs: vec!["src_vpn".to_string()],
                ..Default::default()
            }];
        }

        let rt_lock = RwLock::new(SmartDetectRuntimeState::default());
        let cooldown_path = dir.join("seen.json");
        let t0 = 1_900_000_000i64;

        // 1. Direct canary targets all fail -> auto-apply is cancelled, domain stays unadded.
        Box::pin(run_smart_detect_tick_inner(
            &state,
            &core,
            &rt_lock,
            t0,
            Some(&cooldown_path),
        ))
        .await;
        assert!(state.data.read().await.sections[0].user_domains.is_empty());
        {
            let rt = rt_lock.read().await;
            assert_eq!(rt.paused_reason, "direct_canary_failed");
            assert_eq!(rt.canary_blocked_batches, 1);
            assert_eq!(
                rt.cooldowns["canary-victim.example.org"].kind,
                CooldownKind::TransientRetry
            );
            assert!(
                rt.recent_events
                    .iter()
                    .any(|e| e.action == "canary_blocked")
            );
        }

        // 2. Explicit manual `probe_single_domain(..., apply=true)` still works even while canary targets fail.
        let manual = Box::pin(probe_single_domain(
            &state,
            &core,
            "manual-override.example.org",
            true,
        ))
        .await
        .expect("manual probe succeeds");
        assert!(manual.applied);
        assert_eq!(manual.verdict, "added");

        // 3. Direct canary recovers -> after TransientRetry (60s), `canary-victim.example.org` is applied.
        {
            let mut fail_set = world.direct_fail_rules.lock().unwrap();
            fail_set.remove("connectivitycheck.gstatic.com");
            fail_set.remove("captive.apple.com");
            fail_set.remove("detectportal.firefox.com");
        }
        Box::pin(run_smart_detect_tick_inner(
            &state,
            &core,
            &rt_lock,
            t0 + TRANSIENT_RETRY_SECS,
            Some(&cooldown_path),
        ))
        .await;
        assert!(
            state.data.read().await.sections[0]
                .user_domains
                .contains(&"canary-victim.example.org".to_string())
        );

        // 4. Rolling 10m storm guard allows only remaining slot (14 -> 15) and pauses at 15.
        {
            let mut rt = rt_lock.write().await;
            rt.auto_apply_timestamps.clear();
            record_auto_apply_timestamps(&mut rt, t0 + 100, MAX_AUTO_ADDS_PER_10M - 1);
        }
        {
            let mut fail_set = world.direct_fail_rules.lock().unwrap();
            fail_set.insert("burst-a.example.org".to_string());
            fail_set.insert("burst-b.example.org".to_string());
        }
        *world.flight_json.lock().unwrap() = json!({
            "records": [
                {"inbound": "tproxy-in", "outbound": "direct", "host": "burst-a.example.org", "status": "error", "error_kind": "timeout"},
                {"inbound": "tproxy-in", "outbound": "direct", "host": "burst-b.example.org", "status": "error", "error_kind": "timeout"}
            ]
        });
        Box::pin(run_smart_detect_tick_inner(
            &state,
            &core,
            &rt_lock,
            t0 + 120,
            Some(&cooldown_path),
        ))
        .await;
        {
            let ud = &state.data.read().await.sections[0].user_domains;
            assert!(ud.contains(&"burst-a.example.org".to_string()));
            assert!(!ud.contains(&"burst-b.example.org".to_string()));
            let rt = rt_lock.read().await;
            assert_eq!(rt.paused_reason, "rate_limit_10m");
            assert_eq!(rt.storm_guard_trips, 1);
        }

        // 5. Per-section 500-domain cap pauses tick cleanly once rate limit clears.
        {
            let mut rt = rt_lock.write().await;
            rt.auto_apply_timestamps.clear();
            let mut d = state.data.write().await;
            d.sections[0].user_domains = (0..MAX_SECTION_USER_DOMAINS)
                .map(|i| format!("cap-{i}.example.org"))
                .collect();
        }
        Box::pin(run_smart_detect_tick_inner(
            &state,
            &core,
            &rt_lock,
            t0 + 200,
            Some(&cooldown_path),
        ))
        .await;
        {
            let rt = rt_lock.read().await;
            assert_eq!(rt.paused_reason, "section_user_domains_cap");
            assert_eq!(rt.section_cap_blocks, 1);
        }

        srv_handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn degraded_outbound_avoidance_prefers_healthy_section_and_respects_explicit_target() {
        // Pure selection logic checks.
        let degraded_first = [
            ProbeCandidateResult {
                section_id: "sec_a",
                outbound_tag: "node-a",
                delay_ms: Some(50),
                degraded: true,
            },
            ProbeCandidateResult {
                section_id: "sec_b",
                outbound_tag: "node-b",
                delay_ms: Some(90),
                degraded: false,
            },
        ];
        assert_eq!(
            select_preferred_probe_match(&degraded_first, true),
            Some(("sec_b", "node-b", 90))
        );
        // Never override when degraded avoidance is disabled (explicit single target).
        assert_eq!(
            select_preferred_probe_match(&degraded_first, false),
            Some(("sec_a", "node-a", 50))
        );
        // Falls back to degraded working section if healthy section failed.
        let only_degraded_works = [
            ProbeCandidateResult {
                section_id: "sec_a",
                outbound_tag: "node-a",
                delay_ms: Some(50),
                degraded: true,
            },
            ProbeCandidateResult {
                section_id: "sec_b",
                outbound_tag: "node-b",
                delay_ms: None,
                degraded: false,
            },
        ];
        assert_eq!(
            select_preferred_probe_match(&only_degraded_works, true),
            Some(("sec_a", "node-a", 50))
        );

        // Full `probe_single_domain` integration with `state.live.outbound_health`.
        let world = Arc::new(TestClashWorld {
            proxies_json: std::sync::Mutex::new(json!({
                "proxies": {
                    "src-a": { "type": "Selector", "now": "node-a" },
                    "src-b": { "type": "Selector", "now": "node-b" },
                    "node-a": { "type": "VLESS" },
                    "node-b": { "type": "VLESS" }
                }
            })),
            anomalies_json: std::sync::Mutex::new(json!({ "hosts": [] })),
            flight_json: std::sync::Mutex::new(json!({ "records": [] })),
            direct_fail_rules: std::sync::Mutex::new(HashSet::from([
                "blocked.example.org".to_string()
            ])),
            proxy_fail_tags: std::sync::Mutex::new(HashSet::new()),
        });
        let (dir, state, core, srv_handle) =
            spawn_test_clash_env("degraded", Arc::clone(&world)).await;
        {
            let mut d = state.data.write().await;
            d.settings.smart_detect = true;
            d.settings.smart_detect_expand_to_root = false;
            d.settings.smart_detect_section.clear();
            d.settings.smart_detect_sections = vec!["sec_a".to_string(), "sec_b".to_string()];
            d.outbound_sources = vec![
                OutboundSource {
                    id: "src_a".to_string(),
                    enabled: true,
                    source_type: "urls".to_string(),
                    proxy_links: vec![
                        "vless://11111111-1111-1111-1111-111111111111@203.0.113.10:443#node-a"
                            .to_string(),
                    ],
                    cached_nodes: vec![crate::store::ParsedProxyNode {
                        tag: "node-a".to_string(),
                        protocol: "vless".to_string(),
                        server: "203.0.113.10".to_string(),
                        server_port: 443,
                        raw_uri:
                            "vless://11111111-1111-1111-1111-111111111111@203.0.113.10:443#node-a"
                                .to_string(),
                        outbound_json: serde_json::json!({
                            "type": "vless",
                            "tag": "node-a",
                            "server": "203.0.113.10",
                            "server_port": 443,
                            "uuid": "11111111-1111-1111-1111-111111111111"
                        }),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
                OutboundSource {
                    id: "src_b".to_string(),
                    enabled: true,
                    source_type: "urls".to_string(),
                    proxy_links: vec![
                        "vless://11111111-1111-1111-1111-111111111112@203.0.113.11:443#node-b"
                            .to_string(),
                    ],
                    cached_nodes: vec![crate::store::ParsedProxyNode {
                        tag: "node-b".to_string(),
                        protocol: "vless".to_string(),
                        server: "203.0.113.11".to_string(),
                        server_port: 443,
                        raw_uri:
                            "vless://11111111-1111-1111-1111-111111111112@203.0.113.11:443#node-b"
                                .to_string(),
                        outbound_json: serde_json::json!({
                            "type": "vless",
                            "tag": "node-b",
                            "server": "203.0.113.11",
                            "server_port": 443,
                            "uuid": "11111111-1111-1111-1111-111111111112"
                        }),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            ];
            d.sections = vec![
                RoutingSection {
                    id: "sec_a".to_string(),
                    enabled: true,
                    action: "proxy".to_string(),
                    outbound_source_refs: vec!["src_a".to_string()],
                    ..Default::default()
                },
                RoutingSection {
                    id: "sec_b".to_string(),
                    enabled: true,
                    action: "proxy".to_string(),
                    outbound_source_refs: vec!["src_b".to_string()],
                    ..Default::default()
                },
            ];
        }
        let sec_tags = {
            let d = state.data.read().await;
            config_gen::resolve_section_outbound_tags(&d)
        };
        {
            let mut live = state.live.write().await;
            live.outbound_health = vec![
                crate::store::OutboundHealthEntry {
                    tag: sec_tags["sec_a"].clone(),
                    kind: "vless".to_string(),
                    dial_ok: 1,
                    dial_fail: 6,
                    last_err_class: "tls_handshake_fail".to_string(),
                    ..Default::default()
                },
                crate::store::OutboundHealthEntry {
                    tag: sec_tags["sec_b"].clone(),
                    kind: "vless".to_string(),
                    dial_ok: 12,
                    dial_fail: 0,
                    ..Default::default()
                },
            ];
        }

        // Multi-section: sec_a is degraded, sec_b is healthy -> picks sec_b.
        let outcome = Box::pin(probe_single_domain(
            &state,
            &core,
            "blocked.example.org",
            false,
        ))
        .await
        .expect("probe multi-section");
        assert_eq!(outcome.matched_section.as_deref(), Some("sec_b"));

        // Explicit single `smart_detect_section = "sec_a"` is NEVER overridden even when degraded.
        state.data.write().await.settings.smart_detect_section = "sec_a".to_string();
        let explicit_outcome = Box::pin(probe_single_domain(
            &state,
            &core,
            "blocked.example.org",
            false,
        ))
        .await
        .expect("probe explicit section");
        assert_eq!(explicit_outcome.matched_section.as_deref(), Some("sec_a"));

        srv_handle.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn composite_condition_section_compiles_user_domains_and_guards_inverted_or_and_conditions() {
        let mut candidate = RouterStoreData::default();
        candidate.settings.fakeip_enabled = true;
        candidate.outbound_sources = vec![OutboundSource {
            id: "src_vpn".to_string(),
            enabled: true,
            source_type: "urls".to_string(),
            proxy_links: vec![
                "vless://11111111-1111-1111-1111-111111111111@203.0.113.10:443#DE".to_string(),
            ],
            ..Default::default()
        }];
        candidate.conditions = vec![
            crate::store::TrafficCondition {
                id: "c_discord".to_string(),
                enabled: true,
                condition_type: "atomic".to_string(),
                user_domains: vec!["discord.com".to_string()],
                ..Default::default()
            },
            crate::store::TrafficCondition {
                id: "c_not_ru".to_string(),
                enabled: true,
                condition_type: "atomic".to_string(),
                domains: vec!["yandex.ru".to_string()],
                invert: true,
                ..Default::default()
            },
            crate::store::TrafficCondition {
                id: "cond_composite".to_string(),
                enabled: true,
                condition_type: "all".to_string(),
                children: vec!["c_discord".to_string(), "c_not_ru".to_string()],
                ..Default::default()
            },
            crate::store::TrafficCondition {
                id: "cond_and_a".to_string(),
                enabled: true,
                condition_type: "atomic".to_string(),
                client_ips: vec!["192.168.1.50/32".to_string()],
                ..Default::default()
            },
            crate::store::TrafficCondition {
                id: "cond_and_b".to_string(),
                enabled: true,
                condition_type: "atomic".to_string(),
                domains: vec!["stream.example".to_string()],
                ..Default::default()
            },
        ];
        candidate.sections = vec![
            RoutingSection {
                id: "vpn_comp".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                outbound_source_refs: vec!["src_vpn".to_string()],
                condition_refs: vec!["cond_composite".to_string()],
                routed_dns_enabled: true,
                routed_dns_use_global: true,
                ..Default::default()
            },
            RoutingSection {
                id: "vpn_inverted".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                outbound_source_refs: vec!["src_vpn".to_string()],
                condition_refs: vec!["c_not_ru".to_string()],
                ..Default::default()
            },
            RoutingSection {
                id: "vpn_and".to_string(),
                enabled: true,
                action: "proxy".to_string(),
                outbound_source_refs: vec!["src_vpn".to_string()],
                condition_operator: "and".to_string(),
                condition_refs: vec!["cond_and_a".to_string(), "cond_and_b".to_string()],
                ..Default::default()
            },
        ];

        // 1. Inserting into composite, inverted, or multi-AND sections updates ONLY `sec.user_domains`.
        let comp_out = insert_domain_into_section_and_linked_condition(
            &mut candidate,
            "vpn_comp",
            "detected.example",
        )
        .unwrap()
        .unwrap();
        assert!(comp_out.1.is_none());

        let inv_out = insert_domain_into_section_and_linked_condition(
            &mut candidate,
            "vpn_inverted",
            "inv-detected.example",
        )
        .unwrap()
        .unwrap();
        assert!(inv_out.1.is_none());
        assert!(
            candidate
                .conditions
                .iter()
                .find(|c| c.id == "c_not_ru")
                .unwrap()
                .user_domains
                .is_empty(),
            "inverted condition must never receive Smart Detect domain"
        );

        let and_out = insert_domain_into_section_and_linked_condition(
            &mut candidate,
            "vpn_and",
            "and-detected.example",
        )
        .unwrap()
        .unwrap();
        assert!(and_out.1.is_none());
        assert!(
            candidate
                .conditions
                .iter()
                .find(|c| c.id == "cond_and_a")
                .unwrap()
                .user_domains
                .is_empty(),
            "AND-combined condition must never receive Smart Detect domain"
        );

        // 2. Verify `config_gen::compile_core_config` emits BOTH the composite rule AND the
        //    independent `sec.user_domains` route & DNS rules for `vpn_comp`.
        let compiled =
            config_gen::compile_core_config(&candidate).expect("compile composite + user_domains");
        let tags = config_gen::resolve_section_outbound_tags(&candidate);
        let vpn_ob = &tags["vpn_comp"];
        let rules = compiled["route"]["rules"].as_array().unwrap();
        assert!(
            rules.iter().any(|r| {
                r["outbound"] == *vpn_ob
                    && r["type"] == "logical"
                    && r["mode"] == "and"
                    && serde_json::to_string(r).unwrap().contains("discord.com")
            }),
            "composite condition rule must still be emitted"
        );
        assert!(
            rules.iter().any(|r| {
                r["outbound"] == *vpn_ob
                    && r["domain_suffix"]
                        .as_array()
                        .is_some_and(|arr| arr.contains(&json!("detected.example")))
            }),
            "section.user_domains must emit its own route rule alongside composite condition_refs"
        );
        let dns_rules = compiled["dns"]["rules"].as_array().unwrap();
        assert!(
            dns_rules.iter().any(|r| {
                r["domain_suffix"]
                    .as_array()
                    .is_some_and(|arr| arr.contains(&json!("detected.example")))
            }),
            "routed DNS rules must also include section.user_domains alongside composite condition_refs"
        );
    }

    #[test]
    fn apply_detected_domains_emits_live_event_for_ordinary_linked_condition_issue_749() {
        std::thread::Builder::new()
            .stack_size(8 * 1024 * 1024)
            .spawn(|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .unwrap();
                rt.block_on(async {
        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon-sd-749-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let clash_port = listener.local_addr().unwrap().port();
        let mock_clash = tokio::spawn(async move {
            use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
            while let Ok((mut sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let _ = sock.read(&mut buf).await;
                    let body = b"{\"ok\":true}";
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.write_all(body).await;
                });
            }
        });
        let core_cfg_path = tmp_dir.join("core.json");
        std::fs::write(
            &core_cfg_path,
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
        .unwrap();

        let store_path = tmp_dir.join("tachyon.json");
        let state = Arc::new(AppState::load_or_create(store_path).unwrap());
        {
            let mut d = state.data.write().await;
            d.settings.core_config_path = core_cfg_path.to_string_lossy().into_owned();
            d.settings.core_bin_path = tmp_dir.join("no-core-bin").to_string_lossy().into_owned();
            d.settings.clash_api_addr = format!("127.0.0.1:{clash_port}");
            d.settings.clash_api_secret.clear();
            d.outbound_sources.push(OutboundSource {
                id: "node_a".to_string(),
                enabled: true,
                source_type: "urls".to_string(),
                proxy_links: vec![
                    "vless://11111111-1111-4111-8111-111111111111@203.0.113.10:443#DE".to_string(),
                ],
                ..Default::default()
            });
            let cond = crate::store::TrafficCondition {
                id: "cond_main".to_string(),
                name: "Main".to_string(),
                enabled: true,
                ..Default::default()
            };
            d.conditions.push(cond);
            let mut sec = mk_section("sec_main", "proxy", "node", &["node_a"]);
            sec.label = "MainVPN".to_string();
            sec.condition_refs = vec!["cond_main".to_string()];
            d.sections.push(sec);
        }
        {
            let mut live = state.live.write().await;
            live.core_running = true;
            live.core_pid = Some(std::process::id());
        }
        let core = Arc::new(CoreManager::new(Arc::clone(&state)));

        let items = vec![("sec_main".to_string(), "detected-749.example".to_string())];
        let (secs, added) = apply_detected_domains_batch_with_count(&state, &core, &items)
            .await
            .unwrap();
        assert_eq!((secs, added), (1, 1));

        let info_events: Vec<String> = {
            let live = state.live.read().await;
            live.events
                .iter()
                .filter(|ev| ev.subsystem == "smart_detect" && ev.level == "info")
                .map(|ev| ev.message.clone())
                .collect()
        };
        assert_eq!(info_events.len(), 1, "events={info_events:?}");
        assert!(info_events[0].contains("detected-749.example"));
        assert!(info_events[0].contains("MainVPN"));

        // Duplicate batch must not push another info event.
        let (secs2, added2) = apply_detected_domains_batch_with_count(&state, &core, &items)
            .await
            .unwrap();
        assert_eq!((secs2, added2), (0, 0));
        let info_count = state
            .live
            .read()
            .await
            .events
            .iter()
            .filter(|ev| ev.subsystem == "smart_detect" && ev.level == "info")
            .count();
        assert_eq!(info_count, 1);

        mock_clash.abort();
        let _ = std::fs::remove_dir_all(&tmp_dir);
                });
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn test_delay_batch_probe_payload_disables_health_recording() {
        let tags = vec!["direct".to_string(), "primary-hy2".to_string()];
        let payload = build_delay_batch_probe_payload("ru.app.chat.global.xiaomi.net", &tags, 5000);
        assert_eq!(
            payload.get("record_health"),
            Some(&json!(false)),
            "smart_detect diagnostic delay-batch probes must set record_health=false: {payload}"
        );
    }

    #[test]
    fn test_explain_domain_exclusion_supports_regex_and_respects_exclude_and_disabled() {
        let mut data = RouterStoreData::default();
        data.sections.clear();
        let mut bypass = mk_section("bypass", "direct", "direct", &[]);
        bypass.enabled = true;
        bypass.domains = vec!["regex:^derp[0-9]+[a-z0-9-]*[.]tailscale[.]com$".to_string()];
        bypass.exclude_domains = vec!["derp28e.tailscale.com".to_string()];
        data.sections.push(bypass);

        assert_eq!(
            explain_domain_exclusion("derp27b.tailscale.com", &data),
            Some("section:bypass".to_string()),
            "domain matched by bypass regex must be excluded from Smart Detect VPN addition"
        );
        assert_eq!(
            explain_domain_exclusion("derp28e.tailscale.com", &data),
            None,
            "domain explicitly listed in bypass.exclude_domains must not be suppressed"
        );

        data.sections[0].enabled = false;
        assert_eq!(
            explain_domain_exclusion("derp27b.tailscale.com", &data),
            None,
            "disabled section must not suppress Smart Detect"
        );
    }

    #[tokio::test]
    async fn test_remove_domain_cooldown_loads_and_persists_direct_reachable() {
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let tmp_dir = std::env::temp_dir().join(format!("tachyon_sd_rm_cd_{uniq}"));
        std::fs::create_dir_all(&tmp_dir).expect("mkdir");
        let cd_path = tmp_dir.join("smart_detect_seen.json");
        let now = 1_800_000_000i64;
        let seeded = json!({
            "v": 2,
            "entries": {
                "other.example": {
                    "expires_at": now + 600,
                    "decay_at": now + 3600,
                    "neg_step": 1,
                    "kind": "unreachable_everywhere"
                },
                "removed.example": {
                    "expires_at": now + 300,
                    "decay_at": now + 300,
                    "neg_step": 0,
                    "kind": "positive"
                }
            }
        });
        std::fs::write(&cd_path, seeded.to_string()).expect("seed cooldown file");

        let rt_lock = RwLock::new(SmartDetectRuntimeState::default());
        record_removed_domain_cooldown(&rt_lock, "removed.example", now, Some(&cd_path)).await;

        {
            let rt = rt_lock.read().await;
            assert!(
                rt.cooldowns.contains_key("other.example"),
                "must load existing entries before persisting"
            );
            assert_eq!(
                rt.cooldowns.get("removed.example").map(|e| e.kind),
                Some(CooldownKind::DirectReachable)
            );
        }

        #[cfg(not(windows))]
        {
            let raw = std::fs::read_to_string(&cd_path).expect("read persisted cooldowns");
            let parsed: PersistedCooldownCache = serde_json::from_str(&raw).expect("parse cache");
            assert!(parsed.entries.contains_key("other.example"));
            assert_eq!(
                parsed.entries.get("removed.example").map(|e| e.kind),
                Some(CooldownKind::DirectReachable)
            );
        }

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn test_explain_ip_cidr_and_route_check_exclusion() {
        let mut data = RouterStoreData::default();
        data.sections.clear();
        let mut cf = mk_section("cf_sec", "proxy", "vless", &[]);
        cf.enabled = true;
        cf.user_subnets = vec!["104.16.0.0/12".to_string()];
        data.sections.push(cf);
        data.settings.smart_detect_exclude_ips = vec!["198.51.100.0/24".to_string()];

        assert_eq!(
            explain_ip_cidr_exclusion(&["104.20.1.5".to_string()], &data),
            Some("section_cidr:cf_sec:104.16.0.0/12".to_string())
        );
        assert_eq!(
            explain_ip_cidr_exclusion(&["198.51.100.42".to_string()], &data),
            Some("smart_detect_exclude_ip:198.51.100.0/24".to_string())
        );
        assert_eq!(
            explain_ip_cidr_exclusion(&["203.0.113.10".to_string()], &data),
            None
        );

        let engine_cidr = json!({
            "outbound": "cf_sec",
            "matched_rule": "rule_set: builtin-cloudflare-subnets-ruleset",
            "resolved_ips": ["203.0.113.10"]
        });
        assert_eq!(
            evaluate_route_check_ip_exclusion(&engine_cidr, &data),
            Some("route_check_ip:cf_sec".to_string())
        );

        let engine_direct = json!({
            "outbound": "direct",
            "matched_rule": "final",
            "resolved_ips": ["203.0.113.10"]
        });
        assert_eq!(
            evaluate_route_check_ip_exclusion(&engine_direct, &data),
            None
        );
    }

    #[test]
    fn extract_candidates_filters_anomaly_port_and_network_issue_109() {
        let anomalies = json!({
            "hosts": [
                {"host": "fdroid-alt.example.org", "fail_count": 4, "last_outbound": "direct", "port": 81, "network": "tcp"},
                {"host": "quic-fail.example.org", "fail_count": 4, "last_outbound": "direct", "port": 443, "network": "udp"},
                {"host": "https-tcp.example.org", "fail_count": 3, "last_outbound": "direct", "port": 443, "network": "TCP"},
                {"host": "http-80.example.org", "fail_count": 2, "last_outbound": "direct", "port": 80},
                {"host": "legacy-zero-port.example.org", "fail_count": 2, "last_outbound": "direct", "port": 0, "network": ""},
                {"host": "legacy-no-fields.example.org", "fail_count": 2, "last_outbound": "direct"}
            ]
        });
        let flight = json!({
            "records": [
                {"host": "flight-alt-port.example.org", "outbound": "direct", "status": "error", "error_kind": "timeout", "dst_port": 81, "network": "tcp"},
                {"host": "flight-udp.example.org", "outbound": "direct", "status": "error", "error_kind": "timeout", "dst_port": 443, "network": "udp"},
                {"destination": "flight-dest-81.example.org:81", "outbound": "direct", "status": "error", "error_kind": "timeout"},
                {"host": "flight-tcp-443.example.org", "outbound": "direct", "status": "error", "error_kind": "timeout", "dst_port": 443, "network": "tcp"},
                {"destination": "flight-dest-443.example.org:443", "outbound": "direct", "status": "error", "error_kind": "timeout"},
                {"host": "flight-legacy.example.org", "outbound": "direct", "status": "error", "error_kind": "timeout"}
            ]
        });

        let cands = extract_direct_failure_candidates(Some(&anomalies), Some(&flight), "default");
        assert_eq!(
            cands,
            vec![
                "flight-tcp-443.example.org".to_string(),
                "flight-dest-443.example.org".to_string(),
                "flight-legacy.example.org".to_string(),
                "https-tcp.example.org".to_string(),
                "http-80.example.org".to_string(),
                "legacy-zero-port.example.org".to_string(),
                "legacy-no-fields.example.org".to_string(),
            ]
        );
    }

    #[test]
    fn delay_from_batch_rejects_restricted_http_statuses_and_preserves_legacy_issue_109() {
        let restricted = json!({
            "results": {
                "direct-403": {"delay": 15, "http_status": 403},
                "direct-451": {"delay": 22, "http_status": 451},
                "direct-503": {"delay": 30, "http_status": 503},
                "ok-200": {"delay": 40, "http_status": 200},
                "ok-204": {"delay": 41, "http_status": 204},
                "ok-301": {"delay": 42, "http_status": 301},
                "ok-302": {"delay": 43, "http_status": 302},
                "ok-404": {"delay": 44, "http_status": 404},
                "legacy": {"delay": 42},
                "zero-delay": {"delay": 0, "http_status": 200}
            }
        });

        assert_eq!(delay_from_batch(&restricted, "direct-403"), None);
        assert_eq!(delay_from_batch(&restricted, "direct-451"), None);
        assert_eq!(delay_from_batch(&restricted, "direct-503"), None);
        assert_eq!(delay_from_batch(&restricted, "ok-200"), Some(40));
        assert_eq!(delay_from_batch(&restricted, "ok-204"), Some(41));
        assert_eq!(delay_from_batch(&restricted, "ok-301"), Some(42));
        assert_eq!(delay_from_batch(&restricted, "ok-302"), Some(43));
        assert_eq!(delay_from_batch(&restricted, "ok-404"), Some(44));
        assert_eq!(delay_from_batch(&restricted, "legacy"), Some(42));
        assert_eq!(delay_from_batch(&restricted, "zero-delay"), None);

        // If both direct and proxy return 403, neither counts as reachable so no reroute happens.
        let both_403 = json!({
            "results": {
                "direct": {"delay": 25, "http_status": 403},
                "proxy": {"delay": 95, "http_status": 403}
            }
        });
        assert_eq!(delay_from_batch(&both_403, "direct"), None);
        assert_eq!(delay_from_batch(&both_403, "proxy"), None);
    }

    #[test]
    fn tcp_port_helpers_normalize_guard_and_skip() {
        assert_eq!(
            normalize_smart_detect_tcp_ports(&[22, 0, 53, 80, 443, 853, 22, 2222]),
            vec![22, 2222]
        );
        assert!(is_lan_or_non_routable_ip("192.168.1.10".parse().unwrap()));
        assert!(is_lan_or_non_routable_ip("198.18.0.5".parse().unwrap()));
        assert!(is_lan_or_non_routable_ip("100.64.0.1".parse().unwrap()));
        assert!(!is_lan_or_non_routable_ip("1.1.1.1".parse().unwrap()));

        let flight = json!({
            "records": [
                {"outbound": "direct", "network": "tcp", "destination": "1.1.1.1:22", "host": "a.example.com", "status": "completed"},
                {"outbound": "direct", "network": "tcp", "destination": "1.1.1.1:22", "host": "b.example.com", "status": "completed"},
                {"outbound": "direct", "network": "tcp", "destination": "1.1.1.1:22", "status": "error", "error_kind": "timeout"}
            ]
        });
        let cands = extract_direct_tcp_port_candidates(None, Some(&flight), &[22]);
        assert_eq!(cands.len(), 1);
        assert_eq!(cands[0].shared_ip_domains, 2);
        assert_eq!(
            classify_tcp_port_candidate_skip(&cands[0], false, &[]).map(|(r, _)| r),
            Some("ip_port_rules_disabled")
        );
        assert_eq!(
            classify_tcp_port_candidate_skip(&cands[0], true, &[]).map(|(r, _)| r),
            Some("shared_ip_guard")
        );

        let lan_cand = TcpPortCandidate {
            host: None,
            ip: Some("192.168.1.50".parse().unwrap()),
            port: 22,
            shared_ip_domains: 0,
        };
        assert_eq!(
            classify_tcp_port_candidate_skip(&lan_cand, true, &[]).map(|(r, _)| r),
            Some("lan_or_non_routable")
        );
    }

    #[tokio::test]
    async fn tcp_port_probes_validate_ssh_banner_direct_and_http_connect() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let ssh_srv = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ssh_port = ssh_srv.local_addr().unwrap().port();
        let bad_srv = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let bad_port = bad_srv.local_addr().unwrap().port();

        let _t1 = tokio::spawn(async move {
            while let Ok((mut s, _)) = ssh_srv.accept().await {
                let _ = s.write_all(b"SSH-2.0-OpenSSH_9.6\r\n").await;
            }
        });
        let _t2 = tokio::spawn(async move {
            while let Ok((mut s, _)) = bad_srv.accept().await {
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\n\r\n").await;
            }
        });

        let proxy_srv = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_port = proxy_srv.local_addr().unwrap().port();
        let _tp = tokio::spawn(async move {
            while let Ok((mut client, _)) = proxy_srv.accept().await {
                let mut buf = [0u8; 512];
                let Ok(n) = client.read(&mut buf).await else {
                    continue;
                };
                if n == 0 {
                    continue;
                }
                let _ = client
                    .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
                    .await;
                let _ = client.write_all(b"SSH-2.0-OpenSSH_9.6\r\n").await;
            }
        });

        assert!(probe_tcp_port_direct("127.0.0.1", ssh_port, Duration::from_secs(1)).await);
        assert!(probe_tcp_port_direct("127.0.0.1", bad_port, Duration::from_secs(1)).await);
        assert!(
            probe_tcp_port_via_http_connect(proxy_port, "127.0.0.1", 22, Duration::from_secs(1))
                .await
        );
    }
}
