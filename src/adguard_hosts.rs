//! AdGuard Home & hosts blocklist compiler, background updater, and per-client
//! DNS block statistics stored in tmpfs (`runtime_state_dir()`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;

use crate::core_mgr::CoreManager;
use crate::crypto_gen::{sha256_bytes_hex, write_file_if_changed, write_json_if_changed};
use crate::store::{
    AppState, RouterStoreData, mask_cidr, runtime_state_dir, unix_now_secs, valid_ip_with_zone,
};

pub const ADGUARD_COMPILED_FILE: &str = "adguard-compiled.json";
pub const HOSTS_LIST_STATUS_FILE: &str = "hosts-list-status.json";
pub const HOSTS_LIST_TXT_FILE: &str = "hosts-list.txt";
pub const DNS_BLOCK_STATS_FILE: &str = "dns-block-stats.json";

pub const TAG_ALLOW_IMPORTANT: &str = "adguard-allow-important";
pub const TAG_BLOCK_IMPORTANT: &str = "adguard-block-important";
pub const TAG_ALLOW: &str = "adguard-allow";
pub const TAG_BLOCK: &str = "adguard-block";

pub const MAX_LINES_PER_LIST: usize = 500_000;
pub const MAX_COMPILED_RULES: usize = 250_000;
pub const MAX_STATS_EVENTS: usize = 4_096;
const MAX_INGESTED_LOG_KEYS: usize = 2_048;
const MAX_RECENT_EVENTS_RETURNED: usize = 100;
const DEFAULT_UPDATE_INTERVAL_SECS: u64 = 86_400;
const MIN_UPDATE_INTERVAL_SECS: u64 = 300;
const MAX_UPDATE_INTERVAL_SECS: u64 = 30 * 86_400;

static STATS_FILE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static UPDATE_RUN_LOCK: OnceLock<AsyncMutex<()>> = OnceLock::new();
static TELEMETRY_SYNC_STATE: OnceLock<Mutex<TelemetrySyncState>> = OnceLock::new();
static TELEMETRY_INGEST_EXEC_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

#[derive(Default)]
struct TelemetrySyncState {
    last_poll_secs: i64,
    seen_order: VecDeque<String>,
    seen_keys: HashMap<String, u64>,
    next_seq: u64,
}

fn stats_lock() -> &'static Mutex<()> {
    STATS_FILE_LOCK.get_or_init(|| Mutex::new(()))
}

fn update_lock() -> &'static AsyncMutex<()> {
    UPDATE_RUN_LOCK.get_or_init(|| AsyncMutex::new(()))
}

fn telemetry_sync_state() -> &'static Mutex<TelemetrySyncState> {
    TELEMETRY_SYNC_STATE.get_or_init(|| Mutex::new(TelemetrySyncState::default()))
}

fn ingest_exec_lock() -> &'static Mutex<()> {
    TELEMETRY_INGEST_EXEC_LOCK.get_or_init(|| Mutex::new(()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleKind {
    Allow,
    Block,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchKind {
    Exact,
    Suffix,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct CompiledDomainRule {
    pub kind: RuleKind,
    #[serde(default)]
    pub important: bool,
    pub match_kind: MatchKind,
    pub domain: String,
    pub raw_rule: String,
    pub source: String,
    #[serde(default)]
    pub query_types: Vec<String>,
    #[serde(default)]
    pub client_cidrs: Vec<String>,
}

impl CompiledDomainRule {
    pub fn has_modifiers(&self) -> bool {
        !self.query_types.is_empty() || !self.client_cidrs.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompactRuleRef {
    pub src_idx: u16,
    /// bit 0: kind (1=Allow, 0=Block)
    /// bit 1: important
    /// bit 2: match_kind (1=Suffix, 0=Exact)
    /// bit 3: hosts syntax (`0.0.0.0 <domain>`)
    pub flags: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom_rule: Option<String>,
}

impl CompactRuleRef {
    fn from_rule(src_idx: u16, rule: &CompiledDomainRule) -> Self {
        let mut flags = 0u8;
        if rule.kind == RuleKind::Allow {
            flags |= 1 << 0;
        }
        if rule.important {
            flags |= 1 << 1;
        }
        if rule.match_kind == MatchKind::Suffix {
            flags |= 1 << 2;
        }
        let is_hosts = rule.raw_rule.starts_with("0.0.0.0 ")
            || rule.raw_rule.starts_with("127.0.0.1 ")
            || rule.raw_rule.starts_with(":: ");
        if is_hosts {
            flags |= 1 << 3;
        }
        let canonical = format_canonical_rule(
            rule.kind,
            rule.important,
            rule.match_kind,
            &rule.domain,
            is_hosts,
        );
        let custom_rule = if canonical == rule.raw_rule {
            None
        } else {
            Some(rule.raw_rule.clone())
        };
        Self {
            src_idx,
            flags,
            custom_rule,
        }
    }

    pub fn kind(&self) -> RuleKind {
        if (self.flags & (1 << 0)) != 0 {
            RuleKind::Allow
        } else {
            RuleKind::Block
        }
    }

    pub fn important(&self) -> bool {
        (self.flags & (1 << 1)) != 0
    }

    pub fn match_kind(&self) -> MatchKind {
        if (self.flags & (1 << 2)) != 0 {
            MatchKind::Suffix
        } else {
            MatchKind::Exact
        }
    }

    pub fn rule_text(&self, domain: &str) -> String {
        if let Some(ref custom) = self.custom_rule {
            return custom.clone();
        }
        format_canonical_rule(
            self.kind(),
            self.important(),
            self.match_kind(),
            domain,
            (self.flags & (1 << 3)) != 0,
        )
    }
}

fn format_canonical_rule(
    kind: RuleKind,
    important: bool,
    match_kind: MatchKind,
    domain: &str,
    is_hosts: bool,
) -> String {
    if is_hosts && kind == RuleKind::Block && !important && match_kind == MatchKind::Exact {
        return format!("0.0.0.0 {domain}");
    }
    let prefix = if kind == RuleKind::Allow { "@@" } else { "" };
    let anchor = if match_kind == MatchKind::Suffix {
        "||"
    } else {
        "|"
    };
    let suffix = if important { "^$important" } else { "^" };
    format!("{prefix}{anchor}{domain}{suffix}")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListSourceStatus {
    pub url: String,
    #[serde(default)]
    pub format: String,
    pub entries: usize,
    pub block_rules: usize,
    pub allow_rules: usize,
    #[serde(default)]
    pub important_rules: usize,
    #[serde(default)]
    pub static_hosts: usize,
    #[serde(default)]
    pub ignored_lines: usize,
    pub ok: bool,
    #[serde(default)]
    pub cached_fallback: bool,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub sha256: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CompiledAdguardIndex {
    pub version: u32,
    pub compiled_digest: String,
    pub updated_at: i64,
    #[serde(default)]
    pub urls: Vec<String>,
    pub total_block_rules: usize,
    pub total_allow_rules: usize,
    pub total_important_rules: usize,
    pub total_static_hosts: usize,
    #[serde(default)]
    pub static_hosts: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub allow_important_exact: Vec<String>,
    #[serde(default)]
    pub allow_important_suffix: Vec<String>,
    #[serde(default)]
    pub block_important_exact: Vec<String>,
    #[serde(default)]
    pub block_important_suffix: Vec<String>,
    #[serde(default)]
    pub allow_exact: Vec<String>,
    #[serde(default)]
    pub allow_suffix: Vec<String>,
    #[serde(default)]
    pub block_exact: Vec<String>,
    #[serde(default)]
    pub block_suffix: Vec<String>,
    #[serde(default)]
    pub modifier_rules: Vec<CompiledDomainRule>,
    #[serde(default)]
    pub sources: Vec<ListSourceStatus>,
    /// Blocked domain/suffix -> compact rule attribution (priority: important first).
    #[serde(default)]
    pub block_exact_meta: BTreeMap<String, CompactRuleRef>,
    #[serde(default)]
    pub block_suffix_meta: BTreeMap<String, CompactRuleRef>,
    #[serde(default)]
    pub allow_exact_meta: BTreeMap<String, CompactRuleRef>,
    #[serde(default)]
    pub allow_suffix_meta: BTreeMap<String, CompactRuleRef>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ParsedInlineRules {
    pub static_hosts: BTreeMap<String, Vec<String>>,
    pub rules: Vec<CompiledDomainRule>,
}

#[derive(Debug, Clone, Default)]
pub struct ParsedListResult {
    pub rules: Vec<CompiledDomainRule>,
    pub static_hosts: BTreeMap<String, Vec<String>>,
    pub block_rules: usize,
    pub allow_rules: usize,
    pub important_rules: usize,
    pub ignored_lines: usize,
    pub detected_format: &'static str,
}

#[derive(Debug, Clone, Default)]
pub struct RuleMatchInfo {
    pub matched_rule: String,
    pub list_source: String,
    pub kind: Option<RuleKind>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DnsBlockEvent {
    pub timestamp_unix: i64,
    pub client_ip: String,
    #[serde(default)]
    pub client_name: String,
    pub domain: String,
    pub matched_rule: String,
    pub list_source: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct DnsBlockDomainRollup {
    count: u64,
    #[serde(default)]
    matched_rule: String,
    #[serde(default)]
    list_source: String,
    #[serde(default)]
    last_seen: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct DnsBlockClientRollup {
    #[serde(default)]
    client_name: String,
    blocked_count: u64,
    #[serde(default)]
    last_seen: i64,
    #[serde(default)]
    domains: HashMap<String, DnsBlockDomainRollup>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct DnsBlockRollupBucket {
    total_blocked: u64,
    #[serde(default)]
    domains: HashMap<String, DnsBlockDomainRollup>,
    #[serde(default)]
    clients: HashMap<String, DnsBlockClientRollup>,
    #[serde(default)]
    rules: HashMap<String, u64>,
    #[serde(default)]
    lists: HashMap<String, u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DnsBlockStatsStore {
    version: u32,
    max_events: usize,
    #[serde(default)]
    cleared_after_unix: i64,
    #[serde(default)]
    rollup_initialized: bool,
    #[serde(default)]
    all_time: DnsBlockRollupBucket,
    #[serde(default)]
    hourly_buckets: BTreeMap<i64, DnsBlockRollupBucket>,
    #[serde(default)]
    five_min_buckets: BTreeMap<i64, DnsBlockRollupBucket>,
    #[serde(default)]
    events: Vec<DnsBlockEvent>,
}

impl Default for DnsBlockStatsStore {
    fn default() -> Self {
        Self {
            version: 2,
            max_events: MAX_STATS_EVENTS,
            cleared_after_unix: 0,
            rollup_initialized: true,
            all_time: DnsBlockRollupBucket::default(),
            hourly_buckets: BTreeMap::new(),
            five_min_buckets: BTreeMap::new(),
            events: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DomainBlockStats {
    pub domain: String,
    pub count: u64,
    pub matched_rule: String,
    pub list_source: String,
    pub last_seen: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientBlockStats {
    pub client_ip: String,
    pub client_name: String,
    pub blocked_count: u64,
    pub unique_domains: usize,
    pub last_seen: i64,
    pub top_domains: Vec<DomainBlockStats>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuleBlockStats {
    pub matched_rule: String,
    pub list_source: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListBlockStats {
    pub list_source: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DnsBlockStatsResponse {
    pub ok: bool,
    pub period: String,
    pub generated_at: i64,
    pub total_blocked: u64,
    pub unique_clients: usize,
    pub unique_domains: usize,
    pub clients: Vec<ClientBlockStats>,
    pub top_domains: Vec<DomainBlockStats>,
    pub top_rules: Vec<RuleBlockStats>,
    pub top_lists: Vec<ListBlockStats>,
    pub recent_events: Vec<DnsBlockEvent>,
}

fn is_loopback_boilerplate_host(domain: &str) -> bool {
    matches!(
        domain,
        "localhost"
            | "localhost.localdomain"
            | "localhost4"
            | "localhost4.localdomain4"
            | "localhost6"
            | "localhost6.localdomain6"
            | "local"
            | "broadcasthost"
            | "ip6-localhost"
            | "ip6-loopback"
            | "ip6-localnet"
            | "ip6-mcastprefix"
            | "ip6-allnodes"
            | "ip6-allrouters"
            | "ip6-allhosts"
            | "0.0.0.0"
    )
}

fn is_sinkhole_ip(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let oct = v4.octets();
            oct == [0, 0, 0, 0] || oct == [127, 0, 0, 1]
        }
        IpAddr::V6(v6) => v6.is_unspecified() || v6.is_loopback(),
    }
}

/// Normalize and validate a DNS rule hostname (no wildcards, no IPs, valid ASCII labels).
pub fn normalize_rule_domain(raw: &str) -> Option<String> {
    let trimmed = raw
        .trim()
        .trim_end_matches('.')
        .trim_start_matches('.')
        .to_ascii_lowercase();
    if trimmed.is_empty() || trimmed.len() > 253 {
        return None;
    }
    if trimmed.parse::<IpAddr>().is_ok() {
        return None;
    }
    if is_loopback_boilerplate_host(&trimmed) {
        return None;
    }
    let labels: Vec<&str> = trimmed.split('.').collect();
    if labels.len() < 2 {
        return None;
    }
    for label in labels {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        let bytes = label.as_bytes();
        if bytes[0] == b'-' || bytes[bytes.len() - 1] == b'-' {
            return None;
        }
        if !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'-' || *b == b'_')
        {
            return None;
        }
    }
    Some(trimmed)
}

fn is_cosmetic_or_scriptlet_line(line: &str) -> bool {
    const MARKERS: &[&str] = &[
        "##", "#@#", "#?#", "#@?#", "#$#", "#@$#", "#%#", "#@%#", "$$", "$@#",
    ];
    MARKERS.iter().any(|m| line.contains(m))
}

fn strip_hosts_inline_comment(line: &str) -> &str {
    for (idx, ch) in line.char_indices() {
        if ch == '#' && (idx == 0 || line[..idx].ends_with(char::is_whitespace)) {
            return line[..idx].trim_end();
        }
    }
    line
}

fn normalize_client_cidr(token: &str) -> Option<String> {
    let clean = token.trim();
    if clean.is_empty() || clean.starts_with('~') {
        return None;
    }
    if clean.contains('/') {
        return mask_cidr(clean);
    }
    let ip: IpAddr = clean.parse().ok()?;
    Some(match ip {
        IpAddr::V4(v4) => format!("{v4}/32"),
        IpAddr::V6(v6) => format!("{v6}/128"),
    })
}

fn normalize_dns_qtype(token: &str) -> Option<String> {
    let up = token.trim().to_ascii_uppercase();
    match up.as_str() {
        "A" | "AAAA" | "HTTPS" | "SVCB" | "TXT" | "MX" | "CNAME" | "PTR" | "SRV" | "NS" | "SOA"
        | "CAA" | "ANY" => Some(up),
        _ => None,
    }
}

#[derive(Default)]
struct ParsedModifiers {
    important: bool,
    query_types: Vec<String>,
    client_cidrs: Vec<String>,
    rewrite_nxdomain: bool,
    rewrite_ip: Option<IpAddr>,
}

fn parse_adguard_modifiers(raw_mods: &str) -> Option<ParsedModifiers> {
    let trimmed = raw_mods.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut parsed = ParsedModifiers::default();
    let mut qset = BTreeSet::new();
    let mut cset = BTreeSet::new();

    for part in trimmed.split(',') {
        let m = part.trim();
        if m.is_empty() {
            return None;
        }
        let lower = m.to_ascii_lowercase();
        if lower == "important" {
            parsed.important = true;
            continue;
        }
        if let Some(val) = m
            .strip_prefix("dnstype=")
            .or_else(|| m.strip_prefix("DNSTYPE="))
        {
            let mut count = 0usize;
            for item in val.split('|') {
                let qt = normalize_dns_qtype(item)?;
                qset.insert(qt);
                count += 1;
            }
            if count == 0 {
                return None;
            }
            continue;
        }
        if let Some(val) = m
            .strip_prefix("client=")
            .or_else(|| m.strip_prefix("CLIENT="))
        {
            let mut count = 0usize;
            for item in val.split('|') {
                let cidr = normalize_client_cidr(item)?;
                cset.insert(cidr);
                count += 1;
            }
            if count == 0 {
                return None;
            }
            continue;
        }
        if let Some(val) = m
            .strip_prefix("dnsrewrite=")
            .or_else(|| m.strip_prefix("DNSREWRITE="))
        {
            let v = val.trim();
            if v.eq_ignore_ascii_case("nxdomain") {
                parsed.rewrite_nxdomain = true;
                continue;
            }
            if let Ok(ip) = v.parse::<IpAddr>() {
                parsed.rewrite_ip = Some(ip);
                continue;
            }
            // Support AdGuard `NOERROR;A;<ip>` / `NOERROR;AAAA;<ip>` shorthand.
            let segs: Vec<&str> = v.split(';').collect();
            if segs.len() == 3
                && segs[0].eq_ignore_ascii_case("noerror")
                && matches!(segs[1].to_ascii_uppercase().as_str(), "A" | "AAAA")
                && let Ok(ip) = segs[2].trim().parse::<IpAddr>()
            {
                parsed.rewrite_ip = Some(ip);
                continue;
            }
            return None;
        }
        // Any HTTP-only or unrecognized modifier (`badfilter`, `third-party`, `script`,
        // `domain=`, `removeparam`, `redirect`, etc.) is ignored safely for DNS filtering.
        return None;
    }

    parsed.query_types = qset.into_iter().collect();
    parsed.client_cidrs = cset.into_iter().collect();
    Some(parsed)
}

pub enum ParsedLineOutcome {
    Rules(Vec<CompiledDomainRule>),
    StaticHosts(Vec<(String, String)>),
    Ignored,
}

/// Parse a single hosts or AdGuard Home filter rule line.
pub fn parse_rule_line(raw_line: &str, source: &str) -> ParsedLineOutcome {
    let line = raw_line.trim().trim_start_matches('\u{feff}').trim();
    if line.is_empty()
        || line.starts_with('!')
        || line.starts_with('#')
        || line.starts_with('[')
        || is_cosmetic_or_scriptlet_line(line)
    {
        return ParsedLineOutcome::Ignored;
    }

    // Check hosts syntax (`IP dom1 dom2 ...` or `dom IP`) when whitespace exists and
    // line doesn't use AdGuard `@@` / `||` / `|` prefixes.
    if !line.starts_with("@@") && !line.starts_with("||") && !line.starts_with('|') {
        let no_comment = strip_hosts_inline_comment(line);
        let tokens: Vec<&str> = no_comment.split_whitespace().collect();
        if tokens.len() >= 2 {
            if let Ok(ip) = tokens[0].parse::<IpAddr>() {
                return parse_hosts_ip_first(ip, &tokens[1..], source);
            }
            if tokens.len() == 2
                && let Ok(ip) = tokens[1].parse::<IpAddr>()
            {
                return parse_hosts_ip_first(ip, &[tokens[0]], source);
            }
            return ParsedLineOutcome::Ignored;
        }
    }

    if line.chars().any(char::is_whitespace) {
        return ParsedLineOutcome::Ignored;
    }

    parse_adguard_rule_line(line, source)
}

fn parse_hosts_ip_first(ip: IpAddr, domain_tokens: &[&str], source: &str) -> ParsedLineOutcome {
    let ip_str = ip.to_string();
    if is_sinkhole_ip(&ip) {
        let mut rules = Vec::new();
        for tok in domain_tokens {
            if let Some(dom) = normalize_rule_domain(tok) {
                rules.push(CompiledDomainRule {
                    kind: RuleKind::Block,
                    important: false,
                    match_kind: MatchKind::Exact,
                    raw_rule: format!("{ip_str} {dom}"),
                    domain: dom,
                    source: source.to_string(),
                    query_types: Vec::new(),
                    client_cidrs: Vec::new(),
                });
            }
        }
        if rules.is_empty() {
            ParsedLineOutcome::Ignored
        } else {
            ParsedLineOutcome::Rules(rules)
        }
    } else if !ip.is_loopback() && !ip.is_multicast() {
        let mut pairs = Vec::new();
        for tok in domain_tokens {
            if let Some(dom) = normalize_rule_domain(tok) {
                pairs.push((dom, ip_str.clone()));
            }
        }
        if pairs.is_empty() {
            ParsedLineOutcome::Ignored
        } else {
            ParsedLineOutcome::StaticHosts(pairs)
        }
    } else {
        ParsedLineOutcome::Ignored
    }
}

fn parse_adguard_rule_line(line: &str, source: &str) -> ParsedLineOutcome {
    let (body_no_mods, mods) = if let Some((left, right)) = line.split_once('$') {
        let Some(parsed) = parse_adguard_modifiers(right) else {
            return ParsedLineOutcome::Ignored;
        };
        (left, parsed)
    } else {
        (line, ParsedModifiers::default())
    };

    let (is_allow, pattern) = if let Some(rest) = body_no_mods.strip_prefix("@@") {
        (true, rest)
    } else {
        (false, body_no_mods)
    };

    if pattern.is_empty()
        || (pattern.starts_with('/') && pattern.ends_with('/'))
        || pattern.contains("://")
        || pattern.contains('/')
        || pattern.contains('?')
        || pattern.contains('=')
        || pattern.contains('@')
        || pattern.contains('!')
        || pattern.contains('[')
        || pattern.contains(']')
        || pattern.contains('(')
        || pattern.contains(')')
        || pattern.contains('\\')
    {
        return ParsedLineOutcome::Ignored;
    }

    let (match_kind, raw_dom) = if let Some(rest) = pattern.strip_prefix("||") {
        let clean = rest
            .strip_suffix('^')
            .unwrap_or(rest)
            .strip_prefix("*.")
            .unwrap_or_else(|| rest.strip_suffix('^').unwrap_or(rest));
        (MatchKind::Suffix, clean)
    } else if let Some(rest) = pattern.strip_prefix('|') {
        let clean = rest.strip_suffix('^').unwrap_or(rest);
        (MatchKind::Exact, clean)
    } else if let Some(rest) = pattern.strip_prefix("*.") {
        let clean = rest.strip_suffix('^').unwrap_or(rest);
        (MatchKind::Suffix, clean)
    } else {
        let clean = pattern.strip_suffix('^').unwrap_or(pattern);
        (MatchKind::Exact, clean)
    };

    if raw_dom.contains('*') || raw_dom.contains('^') || raw_dom.contains('|') {
        return ParsedLineOutcome::Ignored;
    }

    let Some(domain) = normalize_rule_domain(raw_dom) else {
        return ParsedLineOutcome::Ignored;
    };

    if let Some(ip) = mods.rewrite_ip {
        if is_allow {
            return ParsedLineOutcome::Ignored;
        }
        if is_sinkhole_ip(&ip) {
            return ParsedLineOutcome::Rules(vec![CompiledDomainRule {
                kind: RuleKind::Block,
                important: mods.important,
                match_kind,
                domain,
                raw_rule: line.to_string(),
                source: source.to_string(),
                query_types: mods.query_types,
                client_cidrs: mods.client_cidrs,
            }]);
        }
        if !ip.is_loopback() && !ip.is_multicast() && mods.query_types.is_empty() {
            return ParsedLineOutcome::StaticHosts(vec![(domain, ip.to_string())]);
        }
        return ParsedLineOutcome::Ignored;
    }

    let kind = if is_allow && !mods.rewrite_nxdomain {
        RuleKind::Allow
    } else {
        RuleKind::Block
    };

    ParsedLineOutcome::Rules(vec![CompiledDomainRule {
        kind,
        important: mods.important,
        match_kind,
        domain,
        raw_rule: line.to_string(),
        source: source.to_string(),
        query_types: mods.query_types,
        client_cidrs: mods.client_cidrs,
    }])
}

/// Parse an entire downloaded or inline hosts/AdGuard filter list.
pub fn parse_list_content(content: &str, source: &str) -> ParsedListResult {
    let mut out = ParsedListResult::default();
    let mut adguard_seen = 0usize;
    let mut hosts_seen = 0usize;

    for raw_line in content.lines().take(MAX_LINES_PER_LIST) {
        match parse_rule_line(raw_line, source) {
            ParsedLineOutcome::Rules(rules) => {
                for r in rules {
                    if out.rules.len() >= MAX_COMPILED_RULES {
                        break;
                    }
                    if r.raw_rule.starts_with("0.0.0.0 ")
                        || r.raw_rule.starts_with("127.0.0.1 ")
                        || r.raw_rule.starts_with(":: ")
                    {
                        hosts_seen += 1;
                    } else {
                        adguard_seen += 1;
                    }
                    if r.important {
                        out.important_rules += 1;
                    }
                    match r.kind {
                        RuleKind::Allow => out.allow_rules += 1,
                        RuleKind::Block => out.block_rules += 1,
                    }
                    out.rules.push(r);
                }
            }
            ParsedLineOutcome::StaticHosts(pairs) => {
                hosts_seen += pairs.len();
                for (dom, ip) in pairs {
                    let entry = out.static_hosts.entry(dom).or_default();
                    if !entry.contains(&ip) {
                        entry.push(ip);
                    }
                }
            }
            ParsedLineOutcome::Ignored => {
                let t = raw_line.trim();
                if !t.is_empty()
                    && !t.starts_with('#')
                    && !t.starts_with('!')
                    && !t.starts_with('[')
                {
                    out.ignored_lines += 1;
                }
            }
        }
    }

    out.detected_format = if adguard_seen > 0 && hosts_seen > 0 {
        "mixed"
    } else if adguard_seen > 0 {
        "adguard"
    } else if hosts_seen > 0 {
        "hosts"
    } else {
        "empty"
    };
    out
}

/// Collect unique, enabled remote list URLs from global settings and enabled routing sections.
pub fn collect_active_hosts_list_urls(store: &RouterStoreData) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    if store.settings.hosts_enabled {
        for raw in &store.settings.hosts_list_urls {
            let u = raw.trim();
            if !u.is_empty() && seen.insert(u.to_string()) {
                out.push(u.to_string());
            }
        }
    }

    for sec in &store.sections {
        if !sec.enabled {
            continue;
        }
        let disabled: HashSet<&str> = sec
            .hosts_list_disabled
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect();
        for raw in &sec.hosts_list_urls {
            let u = raw.trim();
            if !u.is_empty() && !disabled.contains(u) && seen.insert(u.to_string()) {
                out.push(u.to_string());
            }
        }
    }

    out
}

/// Parse inline hosts and AdGuard rules from a detached snapshot of only the
/// global static-host lines and enabled sections' DNS-host inputs.
fn collect_inline_rules_from_inputs<'a>(
    global_static_hosts: &[String],
    sections: impl IntoIterator<Item = (&'a str, &'a str)>,
) -> ParsedInlineRules {
    let mut out = ParsedInlineRules::default();

    let mut append_parsed = |parsed: ParsedListResult| {
        for (dom, ips) in parsed.static_hosts {
            let bucket = out.static_hosts.entry(dom).or_default();
            for ip in ips {
                if !bucket.contains(&ip) {
                    bucket.push(ip);
                }
            }
        }
        for rule in parsed.rules {
            if out.rules.len() >= MAX_COMPILED_RULES {
                break;
            }
            out.rules.push(rule);
        }
    };

    if !global_static_hosts.is_empty() {
        let joined = global_static_hosts.join("\n");
        append_parsed(parse_list_content(&joined, "inline:global"));
    }

    for (sec_name, dns_hosts) in sections {
        if dns_hosts.trim().is_empty() {
            continue;
        }
        let src = format!("inline:{sec_name}");
        append_parsed(parse_list_content(dns_hosts, &src));
    }

    out
}

#[derive(Debug, Clone, Default)]
struct InlineRulesInputSnapshot {
    global_static_hosts: Vec<String>,
    sections: Vec<(String, String)>,
}

impl InlineRulesInputSnapshot {
    fn from_store(store: &RouterStoreData) -> Self {
        let sections = store
            .sections
            .iter()
            .filter(|sec| sec.enabled && !sec.dns_hosts.trim().is_empty())
            .map(|sec| {
                (
                    if sec.label.trim().is_empty() {
                        sec.id.clone()
                    } else {
                        sec.label.clone()
                    },
                    sec.dns_hosts.clone(),
                )
            })
            .collect();
        Self {
            global_static_hosts: if store.settings.hosts_enabled {
                store.settings.static_hosts.clone()
            } else {
                Vec::new()
            },
            sections,
        }
    }

    fn parse(&self) -> ParsedInlineRules {
        collect_inline_rules_from_inputs(
            &self.global_static_hosts,
            self.sections
                .iter()
                .map(|(name, dns_hosts)| (name.as_str(), dns_hosts.as_str())),
        )
    }
}

/// Parse inline hosts and AdGuard rules from `store.settings.static_hosts` and enabled
/// routing sections' `dns_hosts`.
pub fn collect_inline_rules(store: &RouterStoreData) -> ParsedInlineRules {
    let global_hosts: &[String] = if store.settings.hosts_enabled {
        &store.settings.static_hosts
    } else {
        &[]
    };
    collect_inline_rules_from_inputs(
        global_hosts,
        store
            .sections
            .iter()
            .filter(|sec| sec.enabled && !sec.dns_hosts.trim().is_empty())
            .map(|sec| {
                (
                    if sec.label.trim().is_empty() {
                        sec.id.as_str()
                    } else {
                        sec.label.as_str()
                    },
                    sec.dns_hosts.as_str(),
                )
            }),
    )
}

/// Parse update interval tokens (`30m`, `1h`, `6h`, `12h`, `24h`, `7d`, or seconds) safely.
pub fn parse_update_interval_secs(raw: &str) -> u64 {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return DEFAULT_UPDATE_INTERVAL_SECS;
    }
    let secs = if let Some(n) = s.strip_suffix('d') {
        n.trim()
            .parse::<u64>()
            .ok()
            .map(|v| v.saturating_mul(86_400))
    } else if let Some(n) = s.strip_suffix('h') {
        n.trim()
            .parse::<u64>()
            .ok()
            .map(|v| v.saturating_mul(3_600))
    } else if let Some(n) = s.strip_suffix('m') {
        n.trim().parse::<u64>().ok().map(|v| v.saturating_mul(60))
    } else if let Some(n) = s.strip_suffix('s') {
        n.trim().parse::<u64>().ok()
    } else {
        s.parse::<u64>().ok()
    };
    secs.unwrap_or(DEFAULT_UPDATE_INTERVAL_SECS)
        .clamp(MIN_UPDATE_INTERVAL_SECS, MAX_UPDATE_INTERVAL_SECS)
}

fn auto_update_schedule(store: &RouterStoreData) -> Option<u64> {
    let mut enabled = false;
    let mut min_interval = MAX_UPDATE_INTERVAL_SECS;

    if store.settings.hosts_list_auto_update && !store.settings.hosts_list_urls.is_empty() {
        enabled = true;
        min_interval = min_interval.min(parse_update_interval_secs(
            &store.settings.hosts_list_update_interval,
        ));
    }
    for sec in &store.sections {
        if sec.enabled && sec.hosts_list_auto_update && !sec.hosts_list_urls.is_empty() {
            enabled = true;
            min_interval =
                min_interval.min(parse_update_interval_secs(&sec.hosts_list_update_interval));
        }
    }

    if enabled { Some(min_interval) } else { None }
}

fn insert_meta_if_higher_priority(
    map: &mut BTreeMap<String, CompactRuleRef>,
    domain: &str,
    cand: CompactRuleRef,
) {
    match map.get(domain) {
        Some(existing) if existing.important() && !cand.important() => {}
        Some(_) => {
            if !cand.important() {
                // Keep first-listed source for deterministic attribution at equal priority.
                return;
            }
            map.insert(domain.to_string(), cand);
        }
        None => {
            map.insert(domain.to_string(), cand);
        }
    }
}

/// Compile downloaded remote lists and persist tmpfs artifacts cleanly.
/// Returns `(CompiledAdguardIndex, rules_changed_on_disk)`.
pub fn compile_and_store_remote_lists_in(
    rt_dir: &Path,
    fetched: &[(String, String, bool, String)], // (url, body, ok_fetch, err_msg)
    now_unix: i64,
) -> anyhow::Result<(CompiledAdguardIndex, bool)> {
    let mut allow_imp_exact = BTreeSet::new();
    let mut allow_imp_suffix = BTreeSet::new();
    let mut block_imp_exact = BTreeSet::new();
    let mut block_imp_suffix = BTreeSet::new();
    let mut allow_exact = BTreeSet::new();
    let mut allow_suffix = BTreeSet::new();
    let mut block_exact = BTreeSet::new();
    let mut block_suffix = BTreeSet::new();
    let mut modifier_rules_set = BTreeSet::new();
    let mut static_hosts: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut sources: Vec<ListSourceStatus> = Vec::with_capacity(fetched.len());
    let mut block_exact_meta: BTreeMap<String, CompactRuleRef> = BTreeMap::new();
    let mut block_suffix_meta: BTreeMap<String, CompactRuleRef> = BTreeMap::new();
    let mut allow_exact_meta: BTreeMap<String, CompactRuleRef> = BTreeMap::new();
    let mut allow_suffix_meta: BTreeMap<String, CompactRuleRef> = BTreeMap::new();
    let mut urls: Vec<String> = Vec::with_capacity(fetched.len());

    let mut total_block_rules = 0usize;
    let mut total_allow_rules = 0usize;
    let mut total_important_rules = 0usize;

    for (idx, (url, body, ok_fetch, err_msg)) in fetched.iter().enumerate() {
        let src_idx = u16::try_from(idx).unwrap_or(u16::MAX);
        urls.push(url.clone());
        let parsed = parse_list_content(body, url);
        let static_count: usize = parsed.static_hosts.values().map(Vec::len).sum();
        sources.push(ListSourceStatus {
            url: url.clone(),
            format: parsed.detected_format.to_string(),
            entries: parsed.rules.len() + static_count,
            block_rules: parsed.block_rules,
            allow_rules: parsed.allow_rules,
            important_rules: parsed.important_rules,
            static_hosts: static_count,
            ignored_lines: parsed.ignored_lines,
            ok: *ok_fetch,
            cached_fallback: !*ok_fetch && !body.is_empty(),
            error: err_msg.clone(),
            sha256: if body.is_empty() {
                String::new()
            } else {
                sha256_bytes_hex(body.as_bytes())
            },
        });

        for (dom, ips) in parsed.static_hosts {
            let bucket = static_hosts.entry(dom).or_default();
            for ip in ips {
                if !bucket.contains(&ip) {
                    bucket.push(ip);
                }
            }
        }

        for rule in parsed.rules {
            if total_block_rules + total_allow_rules >= MAX_COMPILED_RULES {
                break;
            }
            if rule.important {
                total_important_rules += 1;
            }
            match rule.kind {
                RuleKind::Allow => total_allow_rules += 1,
                RuleKind::Block => total_block_rules += 1,
            }

            if rule.has_modifiers() {
                modifier_rules_set.insert(rule);
                continue;
            }

            let meta = CompactRuleRef::from_rule(src_idx, &rule);
            match (rule.kind, rule.important, rule.match_kind) {
                (RuleKind::Allow, true, MatchKind::Exact) => {
                    allow_imp_exact.insert(rule.domain.clone());
                    insert_meta_if_higher_priority(&mut allow_exact_meta, &rule.domain, meta);
                }
                (RuleKind::Allow, true, MatchKind::Suffix) => {
                    allow_imp_suffix.insert(rule.domain.clone());
                    insert_meta_if_higher_priority(&mut allow_suffix_meta, &rule.domain, meta);
                }
                (RuleKind::Block, true, MatchKind::Exact) => {
                    block_imp_exact.insert(rule.domain.clone());
                    insert_meta_if_higher_priority(&mut block_exact_meta, &rule.domain, meta);
                }
                (RuleKind::Block, true, MatchKind::Suffix) => {
                    block_imp_suffix.insert(rule.domain.clone());
                    insert_meta_if_higher_priority(&mut block_suffix_meta, &rule.domain, meta);
                }
                (RuleKind::Allow, false, MatchKind::Exact) => {
                    allow_exact.insert(rule.domain.clone());
                    insert_meta_if_higher_priority(&mut allow_exact_meta, &rule.domain, meta);
                }
                (RuleKind::Allow, false, MatchKind::Suffix) => {
                    allow_suffix.insert(rule.domain.clone());
                    insert_meta_if_higher_priority(&mut allow_suffix_meta, &rule.domain, meta);
                }
                (RuleKind::Block, false, MatchKind::Exact) => {
                    block_exact.insert(rule.domain.clone());
                    insert_meta_if_higher_priority(&mut block_exact_meta, &rule.domain, meta);
                }
                (RuleKind::Block, false, MatchKind::Suffix) => {
                    block_suffix.insert(rule.domain.clone());
                    insert_meta_if_higher_priority(&mut block_suffix_meta, &rule.domain, meta);
                }
            }
        }
    }

    let allow_important_exact: Vec<String> = allow_imp_exact.into_iter().collect();
    let allow_important_suffix: Vec<String> = allow_imp_suffix.into_iter().collect();
    let block_important_exact: Vec<String> = block_imp_exact.into_iter().collect();
    let block_important_suffix: Vec<String> = block_imp_suffix.into_iter().collect();
    let allow_exact: Vec<String> = allow_exact.into_iter().collect();
    let allow_suffix: Vec<String> = allow_suffix.into_iter().collect();
    let block_exact: Vec<String> = block_exact.into_iter().collect();
    let block_suffix: Vec<String> = block_suffix.into_iter().collect();
    let modifier_rules: Vec<CompiledDomainRule> = modifier_rules_set.into_iter().collect();
    let total_static_hosts: usize = static_hosts.values().map(Vec::len).sum();

    let digest_input = serde_json::to_vec(&json!({
        "allow_important_exact": allow_important_exact,
        "allow_important_suffix": allow_important_suffix,
        "block_important_exact": block_important_exact,
        "block_important_suffix": block_important_suffix,
        "allow_exact": allow_exact,
        "allow_suffix": allow_suffix,
        "block_exact": block_exact,
        "block_suffix": block_suffix,
        "modifier_rules": modifier_rules,
        "static_hosts": static_hosts,
    }))?;
    let compiled_digest = sha256_bytes_hex(&digest_input);

    let prev_digest = load_compiled_index_in(rt_dir)
        .map(|p| p.compiled_digest)
        .unwrap_or_default();

    let index = CompiledAdguardIndex {
        version: 1,
        compiled_digest: compiled_digest.clone(),
        updated_at: now_unix,
        urls: urls.clone(),
        total_block_rules,
        total_allow_rules,
        total_important_rules,
        total_static_hosts,
        static_hosts,
        allow_important_exact,
        allow_important_suffix,
        block_important_exact,
        block_important_suffix,
        allow_exact,
        allow_suffix,
        block_exact,
        block_suffix,
        modifier_rules,
        sources: sources.clone(),
        block_exact_meta,
        block_suffix_meta,
        allow_exact_meta,
        allow_suffix_meta,
    };

    let mut ruleset_changed = prev_digest != compiled_digest;
    ruleset_changed |= write_ruleset_bucket_in(
        rt_dir,
        TAG_ALLOW_IMPORTANT,
        &index.allow_important_exact,
        &index.allow_important_suffix,
    )?;
    ruleset_changed |= write_ruleset_bucket_in(
        rt_dir,
        TAG_BLOCK_IMPORTANT,
        &index.block_important_exact,
        &index.block_important_suffix,
    )?;
    ruleset_changed |=
        write_ruleset_bucket_in(rt_dir, TAG_ALLOW, &index.allow_exact, &index.allow_suffix)?;
    ruleset_changed |=
        write_ruleset_bucket_in(rt_dir, TAG_BLOCK, &index.block_exact, &index.block_suffix)?;

    let txt_payload = build_compat_hosts_txt(&index);
    let _ = write_file_if_changed(rt_dir.join(HOSTS_LIST_TXT_FILE), txt_payload.as_bytes())?;
    let _ = write_json_if_changed(rt_dir.join(ADGUARD_COMPILED_FILE), &index)?;

    let errors: Vec<String> = sources
        .iter()
        .filter(|s| !s.ok && !s.error.is_empty())
        .map(|s| s.error.clone())
        .collect();
    let status_doc = json!({
        "updated_at": now_unix,
        "entries": total_block_rules + total_allow_rules + total_static_hosts,
        "block_rules": total_block_rules,
        "allow_rules": total_allow_rules,
        "important_rules": total_important_rules,
        "static_hosts": total_static_hosts,
        "urls_count": urls.len(),
        "compiled_digest": compiled_digest,
        "errors": errors,
        "sources": sources,
    });
    let _ = write_json_if_changed(rt_dir.join(HOSTS_LIST_STATUS_FILE), &status_doc)?;

    Ok((index, ruleset_changed))
}

fn write_ruleset_bucket_in(
    rt_dir: &Path,
    tag: &str,
    exact: &[String],
    suffix: &[String],
) -> anyhow::Result<bool> {
    let path = rt_dir.join(format!("{tag}.json"));
    let trs_path = rt_dir.join(format!("{tag}.trs"));
    if exact.is_empty() && suffix.is_empty() {
        let mut changed = false;
        if trs_path.exists() {
            let _ = std::fs::remove_file(&trs_path);
            changed = true;
        }
        if path.exists() {
            changed |= write_file_if_changed(&path, br#"{"version":3,"rules":[]}"#)?;
        }
        return Ok(changed);
    }
    let mut rule_obj = serde_json::Map::new();
    if !exact.is_empty() {
        rule_obj.insert("domain".into(), json!(exact));
    }
    if !suffix.is_empty() {
        rule_obj.insert("domain_suffix".into(), json!(suffix));
    }
    let doc = json!({
        "version": 3,
        "rules": [Value::Object(rule_obj)],
    });
    let bytes = serde_json::to_vec(&doc)?;
    write_file_if_changed(&path, &bytes)
}

const ADGUARD_TIER_TAGS: [&str; 4] = [
    TAG_ALLOW_IMPORTANT,
    TAG_BLOCK_IMPORTANT,
    TAG_ALLOW,
    TAG_BLOCK,
];

fn is_valid_adguard_trs_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.len() >= 96)
        && CoreManager::file_has_valid_trs_magic(path)
}

/// Resolve the active rule-set path and format (`"trs"` or `"source"` JSON fallback) for a tier.
pub fn resolve_tier_ruleset_in(rt_dir: &Path, tag: &str) -> Option<(PathBuf, &'static str)> {
    let json_path = rt_dir.join(format!("{tag}.json"));
    let trs_path = rt_dir.join(format!("{tag}.trs"));
    let json_exists = json_path.exists();
    let json_has_entries = ruleset_file_has_entries(&json_path);

    if json_exists && !json_has_entries {
        return None;
    }
    if is_valid_adguard_trs_file(&trs_path) {
        return Some((trs_path, "trs"));
    }
    if json_has_entries {
        return Some((json_path, "source"));
    }
    None
}

/// Compile non-empty `adguard-*.json` tier buckets into native `.trs` (`TSRS v2`) images.
pub fn compile_adguard_tiers_to_trs_in(rt_dir: &Path, core_bin: &str) -> bool {
    let bin = core_bin.trim();
    if bin.is_empty() || !Path::new(bin).is_file() {
        return false;
    }

    let mut any_changed = false;
    for tag in ADGUARD_TIER_TAGS {
        let json_path = rt_dir.join(format!("{tag}.json"));
        let trs_path = rt_dir.join(format!("{tag}.trs"));
        if !ruleset_file_has_entries(&json_path) {
            if trs_path.exists() && std::fs::remove_file(&trs_path).is_ok() {
                any_changed = true;
            }
            continue;
        }

        let trs_up_to_date = is_valid_adguard_trs_file(&trs_path)
            && std::fs::metadata(&trs_path)
                .and_then(|m| m.modified())
                .ok()
                .zip(
                    std::fs::metadata(&json_path)
                        .and_then(|m| m.modified())
                        .ok(),
                )
                .is_some_and(|(trs_mtime, json_mtime)| trs_mtime > json_mtime);
        if trs_up_to_date {
            continue;
        }

        let tmp_trs_path = rt_dir.join(format!("{tag}.trs.tmp"));
        let _ = std::fs::remove_file(&tmp_trs_path);
        let status = std::process::Command::new(bin)
            .args([
                "rule-set",
                "compile",
                "-f",
                "trs",
                &json_path.to_string_lossy(),
                "-o",
                &tmp_trs_path.to_string_lossy(),
            ])
            .status();

        if status.is_ok_and(|s| s.success())
            && is_valid_adguard_trs_file(&tmp_trs_path)
            && let Ok(bytes) = std::fs::read(&tmp_trs_path)
            && let Ok(changed) = write_file_if_changed(&trs_path, &bytes)
        {
            any_changed |= changed;
        }
        let _ = std::fs::remove_file(&tmp_trs_path);
    }

    any_changed
}

/// Ensure any non-empty `adguard-*.json` tier files are compiled to `.trs` via installed `tachyon-core`.
pub async fn ensure_adguard_trs_compiled_in(rt_dir: &Path, core: &CoreManager) -> bool {
    let core_bin = core.resolve_bin_path().await;
    if core_bin.trim().is_empty() || !Path::new(core_bin.trim()).is_file() {
        return false;
    }
    let dir = rt_dir.to_path_buf();
    let job = tokio::task::spawn_blocking(move || compile_adguard_tiers_to_trs_in(&dir, &core_bin));
    matches!(
        tokio::time::timeout(std::time::Duration::from_secs(30), job).await,
        Ok(Ok(changed)) if changed
    )
}

fn build_compat_hosts_txt(index: &CompiledAdguardIndex) -> String {
    let mut doms = BTreeSet::new();
    for d in &index.block_important_exact {
        doms.insert(d.as_str());
    }
    for d in &index.block_exact {
        doms.insert(d.as_str());
    }
    for d in &index.block_important_suffix {
        doms.insert(d.as_str());
    }
    for d in &index.block_suffix {
        doms.insert(d.as_str());
    }
    let mut out = String::new();
    for d in doms {
        out.push_str("0.0.0.0 ");
        out.push_str(d);
        out.push('\n');
    }
    out
}

pub fn load_compiled_index_in(rt_dir: &Path) -> Option<CompiledAdguardIndex> {
    let path = rt_dir.join(ADGUARD_COMPILED_FILE);
    let raw = std::fs::read_to_string(path).ok()?;
    crate::store::from_json_str_via_value::<CompiledAdguardIndex>(&raw).ok()
}

struct LazyCompiledIndex<'a> {
    rt_dir: &'a Path,
    loaded: Option<Option<CompiledAdguardIndex>>,
    load_count: usize,
}

impl<'a> LazyCompiledIndex<'a> {
    fn new(rt_dir: &'a Path) -> Self {
        Self {
            rt_dir,
            loaded: None,
            load_count: 0,
        }
    }

    fn get(&mut self) -> Option<&CompiledAdguardIndex> {
        if self.loaded.is_none() {
            self.load_count += 1;
            self.loaded = Some(load_compiled_index_in(self.rt_dir));
        }
        self.loaded.as_ref().and_then(Option::as_ref)
    }
}

enum CompiledIndexSource<'a, 'b> {
    Borrowed(Option<&'a CompiledAdguardIndex>),
    Lazy(&'b mut LazyCompiledIndex<'a>),
}

impl CompiledIndexSource<'_, '_> {
    fn get(&mut self) -> Option<&CompiledAdguardIndex> {
        match self {
            Self::Borrowed(idx) => *idx,
            Self::Lazy(lazy) => lazy.get(),
        }
    }
}

pub fn ruleset_file_has_entries(path: &Path) -> bool {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return false;
    };
    val.get("rules")
        .and_then(Value::as_array)
        .is_some_and(|arr| {
            arr.iter().any(|r| {
                r.get("domain")
                    .and_then(Value::as_array)
                    .is_some_and(|d| !d.is_empty())
                    || r.get("domain_suffix")
                        .and_then(Value::as_array)
                        .is_some_and(|d| !d.is_empty())
            })
        })
}

fn cache_path_for_url(rt_dir: &Path, url: &str) -> PathBuf {
    let h = sha256_bytes_hex(url.as_bytes());
    let short = &h[..16.min(h.len())];
    rt_dir.join("hosts-cache").join(format!("{short}.txt"))
}

/// Remove orphaned compiled `adguard-*.trs` / `adguard-*.json` tier files when
/// no hosts/AdGuard lists or active hosts sections remain configured.
pub(crate) fn cleanup_orphan_adguard_files_in(rt_dir: &Path) -> bool {
    let mut removed = false;
    for tag in ADGUARD_TIER_TAGS {
        for ext in ["trs", "json"] {
            let p = rt_dir.join(format!("{tag}.{ext}"));
            if p.exists() && std::fs::remove_file(&p).is_ok() {
                removed = true;
            }
        }
    }
    for name in [ADGUARD_COMPILED_FILE, HOSTS_LIST_TXT_FILE] {
        let p = rt_dir.join(name);
        if p.exists() && std::fs::remove_file(&p).is_ok() {
            removed = true;
        }
    }
    removed
}

fn has_active_hosts_sections(store: &RouterStoreData) -> bool {
    store.sections.iter().any(|s| {
        s.enabled
            && (s.connection_type == "hosts"
                || s.action == "hosts"
                || !s.hosts_list_urls.is_empty()
                || !s.dns_hosts.trim().is_empty())
    })
}

/// Download configured remote hosts/AdGuard lists, compile rules to tmpfs, and optionally
/// reload `tachyon-core` ONLY when compiled rules changed.
pub async fn update_hosts_lists_in(
    rt_dir: &Path,
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    trigger_reload_on_change: bool,
) -> anyhow::Result<Value> {
    let _guard = update_lock().lock().await;
    let (urls, inline_inputs, proxy_opt, has_hosts_sections) = {
        let store = state.data.read().await;
        (
            collect_active_hosts_list_urls(&store),
            InlineRulesInputSnapshot::from_store(&store),
            CoreManager::resolve_lists_download_proxy_url(&core.state, &store),
            has_active_hosts_sections(&store),
        )
    };
    let mut fetched: Vec<(String, String, bool, String)> = Vec::with_capacity(urls.len());

    for url in &urls {
        let cache_file = cache_path_for_url(rt_dir, url);
        match core
            .curl_fetch_with_doh_fallback(url, false, 15, proxy_opt.as_deref())
            .await
        {
            Ok(bytes) => {
                let text = String::from_utf8_lossy(&bytes).into_owned();
                let _ = write_file_if_changed(&cache_file, text.as_bytes());
                fetched.push((url.clone(), text, true, String::new()));
            }
            Err(err) => {
                let cached = std::fs::read_to_string(&cache_file).unwrap_or_default();
                fetched.push((url.clone(), cached, false, format!("{url}: {err}")));
            }
        }
    }

    let now = unix_now_secs();
    let (index, json_changed) = compile_and_store_remote_lists_in(rt_dir, &fetched, now)?;
    let orphan_removed = if urls.is_empty() && !has_hosts_sections {
        cleanup_orphan_adguard_files_in(rt_dir)
    } else {
        false
    };
    let trs_changed = if urls.is_empty() && !has_hosts_sections {
        false
    } else {
        ensure_adguard_trs_compiled_in(rt_dir, core).await
    };
    let changed = json_changed || trs_changed || orphan_removed;

    let mut reloaded = false;
    if trigger_reload_on_change && changed {
        let running = { state.live.read().await.core_running };
        if running
            && Box::pin(core.apply_or_reload_force_rulesets())
                .await
                .is_ok()
        {
            reloaded = true;
        }
    }

    let errors: Vec<String> = index
        .sources
        .iter()
        .filter(|s| !s.ok && !s.error.is_empty())
        .map(|s| s.error.clone())
        .collect();
    let inline_rule_count = inline_inputs.parse().rules.len();
    let total_entries = index.total_block_rules
        + index.total_allow_rules
        + index.total_static_hosts
        + inline_rule_count;

    Ok(json!({
        "ok": errors.is_empty(),
        "success": errors.is_empty(),
        "status": if errors.is_empty() { "completed" } else { "partial" },
        "running": false,
        "completed": true,
        "entries": total_entries,
        "block_rules": index.total_block_rules,
        "allow_rules": index.total_allow_rules,
        "important_rules": index.total_important_rules,
        "static_hosts": index.total_static_hosts,
        "urls": index.urls.len(),
        "urls_count": index.urls.len(),
        "changed": changed,
        "reloaded": reloaded,
        "updated_at": now,
        "errors": errors,
        "sources": index.sources,
    }))
}

pub async fn update_hosts_lists(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    trigger_reload_on_change: bool,
) -> anyhow::Result<Value> {
    update_hosts_lists_in(&runtime_state_dir(), state, core, trigger_reload_on_change).await
}

/// Read current status of hosts/AdGuard lists from tmpfs without disk writes.
pub fn get_hosts_list_status_in(rt_dir: &Path, store: &RouterStoreData) -> Value {
    let urls = collect_active_hosts_list_urls(store);
    let inline = collect_inline_rules(store);
    let status_path = rt_dir.join(HOSTS_LIST_STATUS_FILE);

    if let Ok(raw) = std::fs::read_to_string(&status_path)
        && let Ok(mut parsed) = serde_json::from_str::<Value>(&raw)
        && let Some(obj) = parsed.as_object_mut()
    {
        let has_errors = obj
            .get("errors")
            .and_then(Value::as_array)
            .is_some_and(|e| !e.is_empty());
        obj.insert("ok".into(), json!(true));
        obj.insert("success".into(), json!(!has_errors));
        obj.entry("status").or_insert_with(|| json!("completed"));
        obj.insert("running".into(), json!(false));
        obj.insert("completed".into(), json!(true));
        obj.insert("urls_count".into(), json!(urls.len()));
        obj.insert("inline_rules".into(), json!(inline.rules.len()));
        obj.insert(
            "auto_update".into(),
            json!(auto_update_schedule(store).is_some()),
        );
        return Value::Object(obj.clone());
    }

    json!({
        "ok": true,
        "success": true,
        "status": "idle",
        "running": false,
        "completed": false,
        "entries": inline.rules.len() + inline.static_hosts.values().map(Vec::len).sum::<usize>(),
        "block_rules": inline.rules.iter().filter(|r| r.kind == RuleKind::Block).count(),
        "allow_rules": inline.rules.iter().filter(|r| r.kind == RuleKind::Allow).count(),
        "important_rules": inline.rules.iter().filter(|r| r.important).count(),
        "static_hosts": inline.static_hosts.values().map(Vec::len).sum::<usize>(),
        "inline_rules": inline.rules.len(),
        "urls_count": urls.len(),
        "updated_at": 0,
        "auto_update": auto_update_schedule(store).is_some(),
        "errors": [],
        "sources": []
    })
}

pub fn get_hosts_list_status(store: &RouterStoreData) -> Value {
    get_hosts_list_status_in(&runtime_state_dir(), store)
}

fn match_domain_in_meta_map<'a>(
    map: &'a BTreeMap<String, CompactRuleRef>,
    domain: &str,
    suffix_mode: bool,
) -> Option<(String, &'a CompactRuleRef)> {
    if !suffix_mode {
        return map.get(domain).map(|r| (domain.to_string(), r));
    }
    let mut cur: Option<&str> = Some(domain);
    while let Some(d) = cur {
        if let Some(r) = map.get(d) {
            return Some((d.to_string(), r));
        }
        cur = d.split_once('.').map(|(_, rest)| rest);
    }
    None
}

fn rule_matches_domain(rule: &CompiledDomainRule, domain: &str) -> bool {
    match rule.match_kind {
        MatchKind::Exact => domain == rule.domain,
        MatchKind::Suffix => {
            domain == rule.domain
                || (domain.len() > rule.domain.len()
                    && domain.ends_with(&rule.domain)
                    && domain.as_bytes()[domain.len() - rule.domain.len() - 1] == b'.')
        }
    }
}

fn client_matches_cidrs(client_ip: &str, cidrs: &[String]) -> bool {
    if cidrs.is_empty() {
        return true;
    }
    if client_ip.is_empty() {
        return false;
    }
    cidrs.iter().any(|c| crate::store::ip_in_cidr(client_ip, c))
}

fn find_inline_match(
    inline: &ParsedInlineRules,
    domain: &str,
    client_ip: &str,
    kind: RuleKind,
    important: bool,
) -> Option<RuleMatchInfo> {
    for r in &inline.rules {
        if r.kind == kind
            && r.important == important
            && rule_matches_domain(r, domain)
            && client_matches_cidrs(client_ip, &r.client_cidrs)
        {
            return Some(RuleMatchInfo {
                matched_rule: r.raw_rule.clone(),
                list_source: r.source.clone(),
                kind: Some(r.kind),
            });
        }
    }
    None
}

fn find_compiled_match(
    index: &CompiledAdguardIndex,
    domain: &str,
    client_ip: &str,
    kind: RuleKind,
    important: bool,
) -> Option<RuleMatchInfo> {
    let source_name = |src_idx: u16| -> String {
        index
            .sources
            .get(src_idx as usize)
            .map(|s| s.url.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "list".to_string())
    };

    for r in &index.modifier_rules {
        if r.kind == kind
            && r.important == important
            && rule_matches_domain(r, domain)
            && client_matches_cidrs(client_ip, &r.client_cidrs)
        {
            return Some(RuleMatchInfo {
                matched_rule: r.raw_rule.clone(),
                list_source: r.source.clone(),
                kind: Some(r.kind),
            });
        }
    }

    let (exact_map, suffix_map) = match kind {
        RuleKind::Allow => (&index.allow_exact_meta, &index.allow_suffix_meta),
        RuleKind::Block => (&index.block_exact_meta, &index.block_suffix_meta),
    };
    if let Some((pat_dom, meta)) = match_domain_in_meta_map(exact_map, domain, false)
        && meta.important() == important
    {
        return Some(RuleMatchInfo {
            matched_rule: meta.rule_text(&pat_dom),
            list_source: source_name(meta.src_idx),
            kind: Some(kind),
        });
    }
    if let Some((pat_dom, meta)) = match_domain_in_meta_map(suffix_map, domain, true)
        && meta.important() == important
    {
        return Some(RuleMatchInfo {
            matched_rule: meta.rule_text(&pat_dom),
            list_source: source_name(meta.src_idx),
            kind: Some(kind),
        });
    }
    None
}

fn resolve_rule_for_domain_with_inline(
    domain: &str,
    client_ip: &str,
    inline: &ParsedInlineRules,
    index: &mut CompiledIndexSource<'_, '_>,
) -> Option<RuleMatchInfo> {
    let norm = domain.trim().trim_end_matches('.').to_ascii_lowercase();
    if norm.is_empty() {
        return None;
    }

    // Tier 1: @@$important
    if let Some(m) = find_inline_match(inline, &norm, client_ip, RuleKind::Allow, true) {
        return Some(m);
    }
    if let Some(idx) = index.get()
        && let Some(m) = find_compiled_match(idx, &norm, client_ip, RuleKind::Allow, true)
    {
        return Some(m);
    }

    // Tier 2: block$important
    if let Some(m) = find_inline_match(inline, &norm, client_ip, RuleKind::Block, true) {
        return Some(m);
    }
    if let Some(idx) = index.get()
        && let Some(m) = find_compiled_match(idx, &norm, client_ip, RuleKind::Block, true)
    {
        return Some(m);
    }

    // Tier 3: @@ normal
    if let Some(m) = find_inline_match(inline, &norm, client_ip, RuleKind::Allow, false) {
        return Some(m);
    }
    if let Some(idx) = index.get()
        && let Some(m) = find_compiled_match(idx, &norm, client_ip, RuleKind::Allow, false)
    {
        return Some(m);
    }

    // Tier 4: normal block
    if let Some(m) = find_inline_match(inline, &norm, client_ip, RuleKind::Block, false) {
        return Some(m);
    }
    if let Some(idx) = index.get()
        && let Some(m) = find_compiled_match(idx, &norm, client_ip, RuleKind::Block, false)
    {
        return Some(m);
    }

    None
}

/// Resolve the winning block/allow rule and source list for a domain across inline and
/// compiled remote lists respecting tier priority:
/// Tier 1: `@@...$important` -> Tier 2: `...$important` -> Tier 3: `@@...` -> Tier 4: block.
#[cfg_attr(not(test), allow(dead_code))]
pub fn resolve_rule_for_domain(
    domain: &str,
    client_ip: &str,
    store: &RouterStoreData,
    index: Option<&CompiledAdguardIndex>,
) -> Option<RuleMatchInfo> {
    let inline = collect_inline_rules(store);
    let mut source = CompiledIndexSource::Borrowed(index);
    resolve_rule_for_domain_with_inline(domain, client_ip, &inline, &mut source)
}

fn resolve_block_attribution_with_inline(
    domain: &str,
    client_ip: &str,
    rule_hint: &str,
    list_hint: &str,
    inline: &ParsedInlineRules,
    index: &mut CompiledIndexSource<'_, '_>,
) -> (String, String) {
    let norm = domain.trim().trim_end_matches('.').to_ascii_lowercase();

    for important in [true, false] {
        if let Some(m) = find_inline_match(inline, &norm, client_ip, RuleKind::Block, important) {
            return (m.matched_rule, m.list_source);
        }
        if let Some(idx) = index.get()
            && let Some(m) = find_compiled_match(idx, &norm, client_ip, RuleKind::Block, important)
        {
            return (m.matched_rule, m.list_source);
        }
    }

    let fallback_rule = if !rule_hint.trim().is_empty()
        && (rule_hint.starts_with("||")
            || rule_hint.starts_with('|')
            || rule_hint.starts_with("0.0.0.0 "))
    {
        rule_hint.trim().to_string()
    } else {
        format!("||{norm}^")
    };
    let fallback_src = if !list_hint.trim().is_empty() {
        list_hint.trim().to_string()
    } else {
        TAG_BLOCK.to_string()
    };
    (fallback_rule, fallback_src)
}

#[derive(Clone, Copy)]
struct RollupCaps {
    max_domains: usize,
    max_clients: usize,
    max_client_domains: usize,
    max_rules: usize,
    max_lists: usize,
}

const ALL_TIME_ROLLUP_CAPS: RollupCaps = RollupCaps {
    max_domains: 256,
    max_clients: 128,
    max_client_domains: 24,
    max_rules: 64,
    max_lists: 32,
};

const WINDOW_ROLLUP_CAPS: RollupCaps = RollupCaps {
    max_domains: 64,
    max_clients: 32,
    max_client_domains: 16,
    max_rules: 32,
    max_lists: 16,
};

const HOURLY_BUCKET_WIDTH_SECS: i64 = 3_600;
const HOURLY_BUCKET_RETENTION: usize = 168;
const FIVE_MIN_BUCKET_WIDTH_SECS: i64 = 300;
const FIVE_MIN_BUCKET_RETENTION: usize = 24;
const RULE_KEY_SEP: char = '\x1f';

fn bucket_floor(ts: i64, width: i64) -> i64 {
    ts - ts.rem_euclid(width)
}

fn encode_rule_key(matched_rule: &str, list_source: &str) -> String {
    let mut key = String::with_capacity(matched_rule.len() + 1 + list_source.len());
    key.push_str(matched_rule);
    key.push(RULE_KEY_SEP);
    key.push_str(list_source);
    key
}

fn decode_rule_key(key: &str) -> (&str, &str) {
    key.split_once(RULE_KEY_SEP).unwrap_or((key, TAG_BLOCK))
}

fn trim_domain_rollup_map(map: &mut HashMap<String, DnsBlockDomainRollup>, cap: usize) {
    while map.len() > cap {
        let Some(victim) = map
            .iter()
            .min_by(|a, b| {
                a.1.count
                    .cmp(&b.1.count)
                    .then(a.1.last_seen.cmp(&b.1.last_seen))
                    .then(a.0.cmp(b.0))
            })
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        map.remove(&victim);
    }
}

fn trim_u64_rollup_map(map: &mut HashMap<String, u64>, cap: usize) {
    while map.len() > cap {
        let Some(victim) = map
            .iter()
            .min_by(|a, b| a.1.cmp(b.1).then(a.0.cmp(b.0)))
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        map.remove(&victim);
    }
}

fn trim_client_rollup_map(map: &mut HashMap<String, DnsBlockClientRollup>, cap: usize) {
    while map.len() > cap {
        let Some(victim) = map
            .iter()
            .min_by(|a, b| {
                a.1.blocked_count
                    .cmp(&b.1.blocked_count)
                    .then(a.1.last_seen.cmp(&b.1.last_seen))
                    .then(a.0.cmp(b.0))
            })
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        map.remove(&victim);
    }
}

fn upsert_domain_rollup(
    map: &mut HashMap<String, DnsBlockDomainRollup>,
    domain: &str,
    matched_rule: &str,
    list_source: &str,
    ts: i64,
    delta: u64,
    cap: usize,
) {
    if let Some(entry) = map.get_mut(domain) {
        entry.count = entry.count.saturating_add(delta);
        if ts >= entry.last_seen {
            entry.matched_rule = matched_rule.to_string();
            entry.list_source = list_source.to_string();
            entry.last_seen = ts;
        }
        return;
    }
    if map.len() >= cap {
        trim_domain_rollup_map(map, cap.saturating_sub(1));
    }
    if cap > 0 {
        map.insert(
            domain.to_string(),
            DnsBlockDomainRollup {
                count: delta,
                matched_rule: matched_rule.to_string(),
                list_source: list_source.to_string(),
                last_seen: ts,
            },
        );
    }
}

fn upsert_u64_rollup(map: &mut HashMap<String, u64>, key: String, delta: u64, cap: usize) {
    if let Some(v) = map.get_mut(&key) {
        *v = v.saturating_add(delta);
        return;
    }
    if map.len() >= cap {
        trim_u64_rollup_map(map, cap.saturating_sub(1));
    }
    if cap > 0 {
        map.insert(key, delta);
    }
}

fn record_event_into_bucket(
    bucket: &mut DnsBlockRollupBucket,
    ev: &DnsBlockEvent,
    caps: RollupCaps,
) {
    bucket.total_blocked = bucket.total_blocked.saturating_add(1);
    upsert_domain_rollup(
        &mut bucket.domains,
        &ev.domain,
        &ev.matched_rule,
        &ev.list_source,
        ev.timestamp_unix,
        1,
        caps.max_domains,
    );
    upsert_u64_rollup(
        &mut bucket.rules,
        encode_rule_key(&ev.matched_rule, &ev.list_source),
        1,
        caps.max_rules,
    );
    upsert_u64_rollup(&mut bucket.lists, ev.list_source.clone(), 1, caps.max_lists);

    if !bucket.clients.contains_key(&ev.client_ip) && bucket.clients.len() >= caps.max_clients {
        trim_client_rollup_map(&mut bucket.clients, caps.max_clients.saturating_sub(1));
    }
    if caps.max_clients > 0 {
        let cl = bucket
            .clients
            .entry(ev.client_ip.clone())
            .or_insert_with(|| DnsBlockClientRollup {
                client_name: ev.client_name.clone(),
                blocked_count: 0,
                last_seen: ev.timestamp_unix,
                domains: HashMap::new(),
            });
        if cl.client_name.is_empty() && !ev.client_name.is_empty() {
            cl.client_name = ev.client_name.clone();
        }
        cl.blocked_count = cl.blocked_count.saturating_add(1);
        if ev.timestamp_unix > cl.last_seen {
            cl.last_seen = ev.timestamp_unix;
        }
        upsert_domain_rollup(
            &mut cl.domains,
            &ev.domain,
            &ev.matched_rule,
            &ev.list_source,
            ev.timestamp_unix,
            1,
            caps.max_client_domains,
        );
    }
}

fn prune_rollup_buckets(
    buckets: &mut BTreeMap<i64, DnsBlockRollupBucket>,
    width_secs: i64,
    max_buckets: usize,
) {
    if let Some(&latest) = buckets.keys().next_back() {
        let min_keep = latest.saturating_sub(width_secs.saturating_mul(max_buckets as i64));
        buckets.retain(|&k, _| k >= min_keep);
    }
    while buckets.len() > max_buckets {
        if let Some(&oldest) = buckets.keys().next() {
            buckets.remove(&oldest);
        } else {
            break;
        }
    }
}

fn record_event_into_rollups(store: &mut DnsBlockStatsStore, ev: &DnsBlockEvent) {
    store.rollup_initialized = true;
    store.version = 2;
    record_event_into_bucket(&mut store.all_time, ev, ALL_TIME_ROLLUP_CAPS);

    let hour_key = bucket_floor(ev.timestamp_unix, HOURLY_BUCKET_WIDTH_SECS);
    record_event_into_bucket(
        store.hourly_buckets.entry(hour_key).or_default(),
        ev,
        WINDOW_ROLLUP_CAPS,
    );
    prune_rollup_buckets(
        &mut store.hourly_buckets,
        HOURLY_BUCKET_WIDTH_SECS,
        HOURLY_BUCKET_RETENTION,
    );

    let five_min_key = bucket_floor(ev.timestamp_unix, FIVE_MIN_BUCKET_WIDTH_SECS);
    record_event_into_bucket(
        store.five_min_buckets.entry(five_min_key).or_default(),
        ev,
        WINDOW_ROLLUP_CAPS,
    );
    prune_rollup_buckets(
        &mut store.five_min_buckets,
        FIVE_MIN_BUCKET_WIDTH_SECS,
        FIVE_MIN_BUCKET_RETENTION,
    );
}

fn load_stats_store_locked(rt_dir: &Path) -> DnsBlockStatsStore {
    let path = rt_dir.join(DNS_BLOCK_STATS_FILE);
    let Ok(raw) = std::fs::read_to_string(path) else {
        return DnsBlockStatsStore::default();
    };
    let mut store =
        crate::store::from_json_str_via_value::<DnsBlockStatsStore>(&raw).unwrap_or_default();
    if !store.rollup_initialized {
        if !store.events.is_empty() {
            let existing = store.events.clone();
            for ev in &existing {
                record_event_into_rollups(&mut store, ev);
            }
        }
        store.rollup_initialized = true;
        store.version = 2;
    }
    store
}

fn save_stats_store_locked(rt_dir: &Path, store: &DnsBlockStatsStore) -> anyhow::Result<bool> {
    let bytes = serde_json::to_vec(store)?;
    write_file_if_changed(rt_dir.join(DNS_BLOCK_STATS_FILE), &bytes)
}

fn compact_matched_rule(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() > 96
        && let Some(inner) = trimmed
            .strip_prefix("rule_set=[")
            .and_then(|s| s.strip_suffix(']'))
    {
        let mut parts = inner.split_whitespace();
        if let Some(first) = parts.next() {
            let rest = parts.count();
            if rest > 0 {
                return format!("rule_set=[{first} +{rest}]");
            }
            return format!("rule_set=[{first}]");
        }
    }
    trimmed.to_string()
}

fn push_event_into_store(store: &mut DnsBlockStatsStore, mut event: DnsBlockEvent) {
    event.domain = event
        .domain
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    event.client_ip = event.client_ip.trim().to_string();
    event.client_name = event.client_name.trim().to_string();
    event.matched_rule = compact_matched_rule(&event.matched_rule);
    event.list_source = event.list_source.trim().to_string();

    if event.domain.is_empty() {
        return;
    }
    if event.client_ip.is_empty() {
        event.client_ip = "unknown".to_string();
    }
    if event.matched_rule.is_empty() {
        event.matched_rule = format!("||{}^", event.domain);
    }
    if event.list_source.is_empty() {
        event.list_source = TAG_BLOCK.to_string();
    }
    if event.timestamp_unix <= 0 {
        event.timestamp_unix = unix_now_secs();
    }

    record_event_into_rollups(store, &event);

    let cap = store.max_events.clamp(16, MAX_STATS_EVENTS);
    store.max_events = cap;
    store.events.push(event);
    if store.events.len() > cap {
        let excess = store.events.len() - cap;
        store.events.drain(0..excess);
    }
}

/// Record a batch of DNS block events under a single lock/write cycle.
pub fn ingest_dns_block_events_in(
    rt_dir: &Path,
    events: Vec<DnsBlockEvent>,
) -> anyhow::Result<usize> {
    if events.is_empty() {
        return Ok(0);
    }
    let _guard = stats_lock()
        .lock()
        .map_err(|_| anyhow::anyhow!("stats lock poisoned"))?;
    let mut store = load_stats_store_locked(rt_dir);
    let cutoff = store.cleared_after_unix;
    let mut count = 0usize;
    for ev in events {
        if ev.timestamp_unix >= cutoff {
            push_event_into_store(&mut store, ev);
            count += 1;
        }
    }
    if count > 0 {
        let _ = save_stats_store_locked(rt_dir, &store)?;
    }
    Ok(count)
}

/// Clear persisted block statistics in `rt_dir` and set `cleared_after_unix`
/// so already-buffered events older than `clear_unix` are not re-ingested.
pub fn clear_dns_block_stats_at_in(rt_dir: &Path, clear_unix: i64) -> anyhow::Result<()> {
    let _guard = stats_lock()
        .lock()
        .map_err(|_| anyhow::anyhow!("stats lock poisoned"))?;
    let mut store = load_stats_store_locked(rt_dir);
    store.events.clear();
    store.all_time = DnsBlockRollupBucket::default();
    store.hourly_buckets.clear();
    store.five_min_buckets.clear();
    store.rollup_initialized = true;
    store.version = 2;
    store.cleared_after_unix = clear_unix;
    let _ = save_stats_store_locked(rt_dir, &store)?;
    Ok(())
}

/// Clear persisted block statistics in the active runtime tmpfs directory.
pub fn clear_dns_block_stats() -> anyhow::Result<()> {
    clear_dns_block_stats_at_in(&runtime_state_dir(), unix_now_secs())
}

fn period_cutoff(period: &str, now_unix: i64) -> anyhow::Result<(&'static str, i64)> {
    match period.trim().to_ascii_lowercase().as_str() {
        "1h" => Ok(("1h", now_unix.saturating_sub(3_600))),
        "" | "24h" => Ok(("24h", now_unix.saturating_sub(86_400))),
        "7d" => Ok(("7d", now_unix.saturating_sub(7 * 86_400))),
        "all" => Ok(("all", 0)),
        other => Err(anyhow::anyhow!(
            "unsupported period '{other}'; expected one of 1h, 24h, 7d, all"
        )),
    }
}

fn build_client_name_map(
    device_registry: &HashMap<String, crate::store::DeviceMeta>,
    lan_devices: &[crate::sys_info::LanDevice],
) -> HashMap<String, String> {
    let mut map = HashMap::new();
    for dev in lan_devices {
        let ip = dev.ip.trim();
        if ip.is_empty() {
            continue;
        }
        let label = [
            dev.custom_name.as_str(),
            dev.hostname.as_str(),
            dev.vendor.as_str(),
        ]
        .into_iter()
        .map(str::trim)
        .find(|s| !s.is_empty());
        if let Some(name) = label {
            map.insert(ip.to_string(), name.to_string());
        }
    }
    for meta in device_registry.values() {
        let ip = meta.ip.trim();
        let cname = meta.custom_name.trim();
        if !ip.is_empty() && !cname.is_empty() {
            map.entry(ip.to_string())
                .or_insert_with(|| cname.to_string());
        }
    }
    map
}

fn merge_rollup_bucket_into(dst: &mut DnsBlockRollupBucket, src: &DnsBlockRollupBucket) {
    dst.total_blocked = dst.total_blocked.saturating_add(src.total_blocked);
    for (domain, d) in &src.domains {
        let entry = dst.domains.entry(domain.clone()).or_default();
        entry.count = entry.count.saturating_add(d.count);
        if d.last_seen >= entry.last_seen {
            entry.matched_rule = d.matched_rule.clone();
            entry.list_source = d.list_source.clone();
            entry.last_seen = d.last_seen;
        }
    }
    for (rule_key, count) in &src.rules {
        *dst.rules.entry(rule_key.clone()).or_insert(0) += *count;
    }
    for (list_src, count) in &src.lists {
        *dst.lists.entry(list_src.clone()).or_insert(0) += *count;
    }
    for (client_ip, cl) in &src.clients {
        let entry = dst
            .clients
            .entry(client_ip.clone())
            .or_insert_with(|| DnsBlockClientRollup {
                client_name: cl.client_name.clone(),
                blocked_count: 0,
                last_seen: cl.last_seen,
                domains: HashMap::new(),
            });
        if entry.client_name.is_empty() && !cl.client_name.is_empty() {
            entry.client_name = cl.client_name.clone();
        }
        entry.blocked_count = entry.blocked_count.saturating_add(cl.blocked_count);
        if cl.last_seen > entry.last_seen {
            entry.last_seen = cl.last_seen;
        }
        for (domain, d) in &cl.domains {
            let de = entry.domains.entry(domain.clone()).or_default();
            de.count = de.count.saturating_add(d.count);
            if d.last_seen >= de.last_seen {
                de.matched_rule = d.matched_rule.clone();
                de.list_source = d.list_source.clone();
                de.last_seen = d.last_seen;
            }
        }
    }
}

fn build_response_from_rollup(
    norm_period: &str,
    now_unix: i64,
    rollup: DnsBlockRollupBucket,
    client_names: &HashMap<String, String>,
    recent_events: Vec<DnsBlockEvent>,
) -> DnsBlockStatsResponse {
    fn collect_sorted_domains(
        map: HashMap<String, DnsBlockDomainRollup>,
        limit: usize,
    ) -> Vec<DomainBlockStats> {
        let mut list: Vec<(String, DnsBlockDomainRollup)> = map.into_iter().collect();
        list.sort_by(|a, b| b.1.count.cmp(&a.1.count).then(a.0.cmp(&b.0)));
        list.truncate(limit);
        list.into_iter()
            .map(|(domain, d)| DomainBlockStats {
                domain,
                count: d.count,
                matched_rule: d.matched_rule,
                list_source: d.list_source,
                last_seen: d.last_seen,
            })
            .collect()
    }

    let unique_clients = rollup.clients.len();
    let unique_domains = rollup.domains.len();

    let mut clients: Vec<ClientBlockStats> = rollup
        .clients
        .into_iter()
        .map(|(client_ip, agg)| {
            let client_name = if agg.client_name.is_empty() {
                client_names.get(&client_ip).cloned().unwrap_or_default()
            } else {
                agg.client_name
            };
            let dom_len = agg.domains.len();
            let top_domains = collect_sorted_domains(agg.domains, 20);
            ClientBlockStats {
                client_ip,
                client_name,
                blocked_count: agg.blocked_count,
                unique_domains: dom_len,
                last_seen: agg.last_seen,
                top_domains,
            }
        })
        .collect();
    clients.sort_by(|a, b| {
        b.blocked_count
            .cmp(&a.blocked_count)
            .then(a.client_ip.cmp(&b.client_ip))
    });

    let top_domains = collect_sorted_domains(rollup.domains, 50);

    let mut rule_entries: Vec<(String, u64)> = rollup.rules.into_iter().collect();
    rule_entries.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then(decode_rule_key(&a.0).0.cmp(decode_rule_key(&b.0).0))
    });
    rule_entries.truncate(50);
    let top_rules: Vec<RuleBlockStats> = rule_entries
        .into_iter()
        .map(|(key, count)| {
            let (matched_rule, list_source) = decode_rule_key(&key);
            RuleBlockStats {
                matched_rule: matched_rule.to_string(),
                list_source: list_source.to_string(),
                count,
            }
        })
        .collect();

    let mut list_entries: Vec<(String, u64)> = rollup.lists.into_iter().collect();
    list_entries.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let top_lists: Vec<ListBlockStats> = list_entries
        .into_iter()
        .map(|(list_source, count)| ListBlockStats { list_source, count })
        .collect();

    DnsBlockStatsResponse {
        ok: true,
        period: norm_period.to_string(),
        generated_at: now_unix,
        total_blocked: rollup.total_blocked,
        unique_clients,
        unique_domains,
        clients,
        top_domains,
        top_rules,
        top_lists,
        recent_events,
    }
}

/// Query aggregated per-client and per-domain DNS block statistics for `period` (`1h`, `24h`, `7d`, `all`).
pub fn query_dns_block_stats_in(
    rt_dir: &Path,
    period: &str,
    now_unix: i64,
    client_names: &HashMap<String, String>,
) -> anyhow::Result<DnsBlockStatsResponse> {
    let (norm_period, cutoff) = period_cutoff(period, now_unix)?;
    let store = {
        let _guard = stats_lock()
            .lock()
            .map_err(|_| anyhow::anyhow!("stats lock poisoned"))?;
        load_stats_store_locked(rt_dir)
    };

    let mut filtered: Vec<DnsBlockEvent> = store
        .events
        .iter()
        .filter(|e| e.timestamp_unix >= cutoff)
        .cloned()
        .collect();

    for ev in &mut filtered {
        if ev.client_name.is_empty()
            && let Some(name) = client_names.get(&ev.client_ip)
        {
            ev.client_name = name.clone();
        }
    }

    // Use rollup buckets whenever the raw ring buffer has evicted older events for this period,
    // so total counters never freeze at MAX_STATS_EVENTS (4096) and each period reflects its own window.
    let evicted = (store.all_time.total_blocked as usize) > store.events.len();
    let oldest_in_ring = store.events.iter().map(|e| e.timestamp_unix).min();
    let ring_covers_window =
        !evicted || (norm_period == "1h" && oldest_in_ring.is_some_and(|min_ts| min_ts <= cutoff));

    if !ring_covers_window {
        let mut recent_events = filtered;
        recent_events.sort_by_key(|a| std::cmp::Reverse(a.timestamp_unix));
        recent_events.truncate(MAX_RECENT_EVENTS_RETURNED);

        let rollup = match norm_period {
            "all" => store.all_time,
            "1h" => {
                let mut merged = DnsBlockRollupBucket::default();
                let min_bucket = bucket_floor(cutoff, FIVE_MIN_BUCKET_WIDTH_SECS);
                for (&ts, bucket) in &store.five_min_buckets {
                    if ts >= min_bucket && ts <= now_unix {
                        merge_rollup_bucket_into(&mut merged, bucket);
                    }
                }
                merged
            }
            _ => {
                let mut merged = DnsBlockRollupBucket::default();
                let min_bucket = bucket_floor(cutoff, HOURLY_BUCKET_WIDTH_SECS);
                for (&ts, bucket) in &store.hourly_buckets {
                    if ts >= min_bucket && ts <= now_unix {
                        merge_rollup_bucket_into(&mut merged, bucket);
                    }
                }
                merged
            }
        };
        return Ok(build_response_from_rollup(
            norm_period,
            now_unix,
            rollup,
            client_names,
            recent_events,
        ));
    }

    struct DomainHitAgg<'a> {
        count: u64,
        matched_rule: &'a str,
        list_source: &'a str,
        last_seen: i64,
    }
    struct ClientAgg<'a> {
        client_name: &'a str,
        blocked_count: u64,
        last_seen: i64,
        domains: HashMap<&'a str, DomainHitAgg<'a>>,
    }
    fn record_domain_hit<'a>(map: &mut HashMap<&'a str, DomainHitAgg<'a>>, ev: &'a DnsBlockEvent) {
        let entry = map
            .entry(ev.domain.as_str())
            .or_insert_with(|| DomainHitAgg {
                count: 0,
                matched_rule: ev.matched_rule.as_str(),
                list_source: ev.list_source.as_str(),
                last_seen: ev.timestamp_unix,
            });
        entry.count += 1;
        if ev.timestamp_unix >= entry.last_seen {
            entry.matched_rule = ev.matched_rule.as_str();
            entry.list_source = ev.list_source.as_str();
            entry.last_seen = ev.timestamp_unix;
        }
    }

    let total_blocked = filtered.len() as u64;
    let mut global_domains: HashMap<&str, DomainHitAgg<'_>> = HashMap::new();
    let mut global_rules: HashMap<(&str, &str), u64> = HashMap::new();
    let mut global_lists: HashMap<&str, u64> = HashMap::new();
    let mut per_client: HashMap<&str, ClientAgg<'_>> = HashMap::new();

    for ev in &filtered {
        record_domain_hit(&mut global_domains, ev);

        *global_rules
            .entry((ev.matched_rule.as_str(), ev.list_source.as_str()))
            .or_insert(0) += 1;
        *global_lists.entry(ev.list_source.as_str()).or_insert(0) += 1;

        let cl = per_client
            .entry(ev.client_ip.as_str())
            .or_insert_with(|| ClientAgg {
                client_name: ev.client_name.as_str(),
                blocked_count: 0,
                last_seen: ev.timestamp_unix,
                domains: HashMap::new(),
            });
        if cl.client_name.is_empty() && !ev.client_name.is_empty() {
            cl.client_name = ev.client_name.as_str();
        }
        cl.blocked_count += 1;
        if ev.timestamp_unix > cl.last_seen {
            cl.last_seen = ev.timestamp_unix;
        }
        record_domain_hit(&mut cl.domains, ev);
    }

    fn collect_sorted_domains<'a>(
        map: HashMap<&'a str, DomainHitAgg<'a>>,
        limit: usize,
    ) -> Vec<DomainBlockStats> {
        let mut list: Vec<(&'a str, DomainHitAgg<'a>)> = map.into_iter().collect();
        list.sort_by(|a, b| b.1.count.cmp(&a.1.count).then(a.0.cmp(b.0)));
        list.truncate(limit);
        list.into_iter()
            .map(|(domain, d)| DomainBlockStats {
                domain: domain.to_string(),
                count: d.count,
                matched_rule: d.matched_rule.to_string(),
                list_source: d.list_source.to_string(),
                last_seen: d.last_seen,
            })
            .collect()
    }

    let unique_clients = per_client.len();
    let unique_domains = global_domains.len();

    let mut clients: Vec<ClientBlockStats> = per_client
        .into_iter()
        .map(|(client_ip, agg)| {
            let dom_len = agg.domains.len();
            let top_domains = collect_sorted_domains(agg.domains, 20);
            ClientBlockStats {
                client_ip: client_ip.to_string(),
                client_name: agg.client_name.to_string(),
                blocked_count: agg.blocked_count,
                unique_domains: dom_len,
                last_seen: agg.last_seen,
                top_domains,
            }
        })
        .collect();
    clients.sort_by(|a, b| {
        b.blocked_count
            .cmp(&a.blocked_count)
            .then(a.client_ip.cmp(&b.client_ip))
    });

    let top_domains = collect_sorted_domains(global_domains, 50);

    let mut rule_entries: Vec<((&str, &str), u64)> = global_rules.into_iter().collect();
    rule_entries.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.0.cmp(b.0.0)));
    rule_entries.truncate(50);
    let top_rules: Vec<RuleBlockStats> = rule_entries
        .into_iter()
        .map(|((matched_rule, list_source), count)| RuleBlockStats {
            matched_rule: matched_rule.to_string(),
            list_source: list_source.to_string(),
            count,
        })
        .collect();

    let mut list_entries: Vec<(&str, u64)> = global_lists.into_iter().collect();
    list_entries.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    let top_lists: Vec<ListBlockStats> = list_entries
        .into_iter()
        .map(|(list_source, count)| ListBlockStats {
            list_source: list_source.to_string(),
            count,
        })
        .collect();

    filtered.sort_by_key(|a| std::cmp::Reverse(a.timestamp_unix));
    filtered.truncate(MAX_RECENT_EVENTS_RETURNED);

    Ok(DnsBlockStatsResponse {
        ok: true,
        period: norm_period.to_string(),
        generated_at: now_unix,
        total_blocked,
        unique_clients,
        unique_domains,
        clients,
        top_domains,
        top_rules,
        top_lists,
        recent_events: filtered,
    })
}

struct BatchDedupTracker<'a> {
    sync_mutex: &'a Mutex<TelemetrySyncState>,
    base_next_seq: u64,
    batch_accepted: u64,
    batch_seen: HashMap<String, u64>,
}

impl<'a> BatchDedupTracker<'a> {
    fn new(sync_mutex: &'a Mutex<TelemetrySyncState>) -> Self {
        let base_next_seq = sync_mutex.lock().map(|sync| sync.next_seq).unwrap_or(0);
        Self {
            sync_mutex,
            base_next_seq,
            batch_accepted: 0,
            batch_seen: HashMap::new(),
        }
    }

    fn is_seen_in_window(&self, key: &str) -> bool {
        let virtual_next = self.base_next_seq.saturating_add(self.batch_accepted);
        let alive_min = virtual_next.saturating_sub(MAX_INGESTED_LOG_KEYS as u64);
        if let Some(&seq) = self.batch_seen.get(key) {
            return seq >= alive_min;
        }
        self.sync_mutex
            .lock()
            .is_ok_and(|sync| sync.seen_keys.get(key).is_some_and(|&seq| seq >= alive_min))
    }

    fn record_accepted(&mut self, key: String) {
        let seq = self.base_next_seq.saturating_add(self.batch_accepted);
        self.batch_accepted = self.batch_accepted.saturating_add(1);
        self.batch_seen.insert(key, seq);
    }
}

fn mark_dedup_key(state: &mut TelemetrySyncState, key: String) -> bool {
    if state.seen_keys.contains_key(&key) {
        return false;
    }
    let seq = state.next_seq;
    state.next_seq = state.next_seq.saturating_add(1);
    state.seen_keys.insert(key.clone(), seq);
    state.seen_order.push_back(key);
    while state.seen_order.len() > MAX_INGESTED_LOG_KEYS {
        if let Some(old) = state.seen_order.pop_front() {
            state.seen_keys.remove(&old);
        }
    }
    true
}

fn extract_ip_token(raw: &str) -> Option<String> {
    let cleaned = raw
        .trim()
        .trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | ',' | ';' | '"'));
    if cleaned.is_empty() {
        return None;
    }
    // Strip optional `:port` on IPv4 or `[ipv6]:port`
    if let Ok(ip) = cleaned.parse::<IpAddr>() {
        return Some(ip.to_string());
    }
    if let Some((host_part, port_part)) = cleaned.rsplit_once(':')
        && port_part.parse::<u16>().is_ok()
    {
        let unbracket = host_part.trim_matches(|c| c == '[' || c == ']');
        if let Ok(ip) = unbracket.parse::<IpAddr>() {
            return Some(ip.to_string());
        }
    }
    if valid_ip_with_zone(cleaned) {
        return Some(cleaned.to_string());
    }
    None
}

fn extract_domain_from_log_tokens(line: &str) -> Option<String> {
    for tok in line.split_whitespace() {
        let stripped = tok
            .split('=')
            .next_back()
            .unwrap_or(tok)
            .trim_matches(|c: char| matches!(c, '(' | ')' | '[' | ']' | ',' | ';' | '"' | '\''));
        let host = stripped
            .split_once(':')
            .filter(|(_, p)| p.parse::<u16>().is_ok())
            .map_or(stripped, |(h, _)| h);
        if let Some(dom) = normalize_rule_domain(host) {
            return Some(dom);
        }
    }
    None
}

fn extract_client_ip_from_log(line: &str) -> Option<String> {
    // Prefer explicit `client=<ip>`, `src=<ip>`, `from <ip>` first.
    let tokens: Vec<&str> = line.split_whitespace().collect();
    for (idx, tok) in tokens.iter().enumerate() {
        let lower = tok.to_ascii_lowercase();
        for key in ["client=", "client_ip=", "src=", "src_ip=", "source_ip="] {
            if let Some(rest) = lower.strip_prefix(key)
                && let Some(ip) = extract_ip_token(rest)
            {
                return Some(ip);
            }
        }
        if matches!(lower.as_str(), "from" | "client")
            && let Some(next) = tokens.get(idx + 1)
            && let Some(ip) = extract_ip_token(next)
        {
            return Some(ip);
        }
    }
    for tok in tokens {
        if let Some(ip) = extract_ip_token(tok) {
            return Some(ip);
        }
    }
    None
}

fn parse_text_log_dns_block(
    line: &str,
    now_unix: i64,
    inline_inputs: &InlineRulesInputSnapshot,
    index: &mut LazyCompiledIndex<'_>,
    inline_cache: &mut Option<ParsedInlineRules>,
    dedup_tracker: &BatchDedupTracker<'_>,
) -> Option<(String, DnsBlockEvent)> {
    let lower = line.to_ascii_lowercase();
    if lower.contains("udp")
        && (lower.contains(":443") || lower.contains("port=443") || lower.contains("port 443"))
        && !lower.contains("adguard")
        && !lower.contains("nxdomain")
    {
        return None;
    }
    let has_dns_block_marker = (lower.contains("adguard") && !lower.contains("adguard-allow"))
        || (lower.contains("dns")
            && (lower.contains("nxdomain")
                || lower.contains("predefined nxdomain")
                || lower.contains("blocked")
                || lower.contains("rejected")
                || lower.contains("hosts")));
    if !has_dns_block_marker {
        return None;
    }

    let dedup = format!("log:{line}");
    if dedup_tracker.is_seen_in_window(&dedup) {
        return None;
    }

    let domain = extract_domain_from_log_tokens(line)?;
    if domain == "use-application-dns.net"
        || (!lower.contains("adguard")
            && !lower.contains("rule_set")
            && !lower.contains("trs-")
            && crate::config_gen::is_doh_anti_bypass_domain(&domain))
    {
        return None;
    }

    let client_ip = extract_client_ip_from_log(line).unwrap_or_else(|| "router".to_string());
    let inline = inline_cache.get_or_insert_with(|| inline_inputs.parse());
    let mut index_src = CompiledIndexSource::Lazy(index);
    if !lower.contains("adguard") {
        // Require matching an active block rule unless the log explicitly carries an `adguard` tag.
        resolve_rule_for_domain_with_inline(&domain, &client_ip, inline, &mut index_src)
            .filter(|m| m.kind == Some(RuleKind::Block))?;
    }

    let rule_hint = line
        .split_whitespace()
        .find_map(|tok| {
            tok.strip_prefix("rule=")
                .or_else(|| tok.strip_prefix("rule_set="))
        })
        .map(|s| s.trim_matches(|c| c == ',' || c == ')'))
        .unwrap_or("");
    let (matched_rule, list_source) = resolve_block_attribution_with_inline(
        &domain,
        &client_ip,
        rule_hint,
        "",
        inline,
        &mut index_src,
    );

    Some((
        dedup,
        DnsBlockEvent {
            timestamp_unix: now_unix,
            client_ip,
            client_name: String::new(),
            domain,
            matched_rule,
            list_source,
        },
    ))
}

fn extract_block_target(raw: &str, allow_ip: bool) -> Option<String> {
    let cleaned = raw
        .trim()
        .trim_matches(|c: char| matches!(c, '(' | ')' | ',' | ';' | '"' | '\''));
    if cleaned.is_empty() {
        return None;
    }
    let host_only = if let Some((h, p)) = cleaned.rsplit_once(':')
        && p.parse::<u16>().is_ok()
        && (!h.contains(':') || h.starts_with('['))
    {
        h.trim_matches(|c| c == '[' || c == ']')
    } else {
        cleaned.trim_matches(|c| c == '[' || c == ']')
    };
    if allow_ip
        && let Ok(ip) = host_only.parse::<IpAddr>()
        && !ip.is_unspecified()
        && !ip.is_loopback()
    {
        return Some(ip.to_string());
    }
    normalize_rule_domain(host_only)
}

struct RouteBlockContext<'a> {
    rule: &'a str,
    outbound: &'a str,
    error_detail: &'a str,
    domain: &'a str,
    client_ip: &'a str,
}

fn extract_route_block_attribution(
    ctx: &RouteBlockContext<'_>,
    inline_inputs: &InlineRulesInputSnapshot,
    index: &mut LazyCompiledIndex<'_>,
    inline_cache: &mut Option<ParsedInlineRules>,
) -> (String, String) {
    let RouteBlockContext {
        rule,
        outbound,
        error_detail,
        domain,
        client_ip,
    } = *ctx;
    let rule_lower = rule.to_ascii_lowercase();
    if let Some(pos) = rule_lower.find("rule_set=[") {
        let rest = &rule[pos + "rule_set=[".len()..];
        if let Some(end) = rest.find(']') {
            let first = rest[..end]
                .split([',', ' '])
                .map(str::trim)
                .find(|s| !s.is_empty());
            if let Some(tag) = first {
                let matched = if rule.trim().is_empty() {
                    tag.to_string()
                } else {
                    rule.trim().to_string()
                };
                return (matched, tag.to_string());
            }
        }
    }
    if let Some(pos) = rule_lower.find("rule_set=") {
        let rest = &rule[pos + "rule_set=".len()..];
        let first = rest
            .split([' ', ',', ']'])
            .map(|s| s.trim_matches(|c| matches!(c, '[' | ']' | '"')))
            .find(|s| !s.is_empty());
        if let Some(tag) = first {
            let matched = if rule.trim().is_empty() {
                tag.to_string()
            } else {
                rule.trim().to_string()
            };
            return (matched, tag.to_string());
        }
    }
    let inline = inline_cache.get_or_insert_with(|| inline_inputs.parse());
    let mut index_src = CompiledIndexSource::Lazy(index);
    let (attr_rule, attr_src) =
        resolve_block_attribution_with_inline(domain, client_ip, rule, "", inline, &mut index_src);
    if attr_src != TAG_BLOCK {
        return (attr_rule, attr_src);
    }
    let matched = if !rule.trim().is_empty() {
        rule.trim().to_string()
    } else if !error_detail.trim().is_empty() {
        error_detail.trim().to_string()
    } else if !outbound.trim().is_empty() {
        outbound.trim().to_string()
    } else {
        attr_rule
    };
    let list_src = if !outbound.trim().is_empty() {
        outbound.trim().to_string()
    } else {
        "block".to_string()
    };
    (matched, list_src)
}

fn parse_json_entry_dns_block(
    entry: &Value,
    prefix: &str,
    now_unix: i64,
    inline_inputs: &InlineRulesInputSnapshot,
    index: &mut LazyCompiledIndex<'_>,
    inline_cache: &mut Option<ParsedInlineRules>,
    dedup_tracker: &BatchDedupTracker<'_>,
) -> Option<(String, DnsBlockEvent)> {
    if let Some(s) = entry.as_str() {
        return parse_text_log_dns_block(
            s,
            now_unix,
            inline_inputs,
            index,
            inline_cache,
            dedup_tracker,
        );
    }
    let obj = entry.as_object()?;
    let msg = obj
        .get("msg")
        .or_else(|| obj.get("message"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let rcode = obj.get("rcode").and_then(Value::as_str).unwrap_or("");
    let outbound = obj.get("outbound").and_then(Value::as_str).unwrap_or("");
    let error_detail = obj
        .get("error_detail")
        .or_else(|| obj.get("error"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let rule = obj
        .get("rule")
        .or_else(|| obj.get("rule_set"))
        .or_else(|| obj.get("rulePayload"))
        .or_else(|| obj.get("outbound"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let status = obj
        .get("status")
        .or_else(|| obj.get("action"))
        .or_else(|| obj.get("reason"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let rule_lower = rule.to_ascii_lowercase();
    let combined_lower = format!("{msg} {rcode} {rule} {status}").to_ascii_lowercase();

    let has_block_chain = obj
        .get("chains")
        .or_else(|| entry.pointer("/metadata/chains"))
        .and_then(Value::as_array)
        .is_some_and(|arr| {
            arr.iter().filter_map(Value::as_str).any(|c| {
                matches!(
                    c.trim().to_ascii_lowercase().as_str(),
                    "block" | "reject" | "block-out"
                )
            })
        });
    let err_lower = error_detail.to_ascii_lowercase();
    let is_route_block = !rule_lower.contains("adguard-allow")
        && (matches!(
            outbound.trim().to_ascii_lowercase().as_str(),
            "block" | "reject" | "block-out"
        ) || has_block_chain
            || err_lower.contains("blocked by outbound")
            || err_lower.contains("rejected")
            || rule_lower.contains("=> route(block)")
            || rule_lower.contains("=> route(reject)")
            || rule_lower.contains("=> dns(reject)"));

    let explicit_adguard = (rule_lower.contains("adguard")
        || combined_lower.contains("adguard-block"))
        && !rule_lower.contains("adguard-allow");
    let is_dns_nxdomain = rcode.eq_ignore_ascii_case("nxdomain")
        || (combined_lower.contains("nxdomain")
            && (combined_lower.contains("dns") || combined_lower.contains("predefined")));
    let is_dns_blocked = combined_lower.contains("dns")
        && (combined_lower.contains("blocked") || combined_lower.contains("rejected"));

    // Skip `disable_quic` UDP/443 rejections so they do not pollute adblock counters.
    let net_str = obj
        .get("network")
        .or_else(|| entry.pointer("/metadata/network"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let dst_port_u64 = obj
        .get("dst_port")
        .or_else(|| obj.get("port"))
        .or_else(|| entry.pointer("/metadata/destinationPort"))
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
        })
        .unwrap_or(0);
    let is_quic_reject = net_str.eq_ignore_ascii_case("udp")
        && dst_port_u64 == 443
        && !explicit_adguard
        && !is_dns_nxdomain
        && !is_dns_blocked;
    if is_quic_reject {
        return None;
    }

    if !is_route_block && !explicit_adguard && !is_dns_nxdomain && !is_dns_blocked {
        if !msg.is_empty() {
            return parse_text_log_dns_block(
                msg,
                now_unix,
                inline_inputs,
                index,
                inline_cache,
                dedup_tracker,
            );
        }
        return None;
    }

    let domain = [
        obj.get("domain"),
        obj.get("host"),
        entry.pointer("/metadata/host"),
        entry.pointer("/metadata/sniffHost"),
        obj.get("destination"),
        entry.pointer("/metadata/destinationIP"),
    ]
    .into_iter()
    .flatten()
    .filter_map(Value::as_str)
    .find_map(|raw| extract_block_target(raw, is_route_block))
    .or_else(|| extract_domain_from_log_tokens(msg))?;
    if domain == "use-application-dns.net"
        || (!explicit_adguard
            && !rule_lower.contains("rule_set")
            && !rule_lower.contains("trs-")
            && (is_dns_nxdomain || rule_lower.contains("=> dns(reject)"))
            && crate::config_gen::is_doh_anti_bypass_domain(&domain))
    {
        return None;
    }

    let client_ip = [
        obj.get("client_ip"),
        obj.get("src_ip"),
        obj.get("source_ip"),
        obj.get("source"),
        obj.get("client"),
        entry.pointer("/metadata/sourceIP"),
    ]
    .into_iter()
    .flatten()
    .filter_map(Value::as_str)
    .find_map(extract_ip_token)
    .or_else(|| extract_client_ip_from_log(msg))
    .unwrap_or_else(|| "router".to_string());

    let ts_ms_raw = obj
        .get("timestamp_ms")
        .and_then(Value::as_i64)
        .filter(|t| *t > 1_000_000_000_000);
    let ts = ts_ms_raw
        .map(|ms| ms / 1000)
        .or_else(|| {
            obj.get("ts")
                .or_else(|| obj.get("timestamp"))
                .or_else(|| obj.get("timestamp_unix"))
                .and_then(Value::as_i64)
                .filter(|t| *t > 1_000_000_000)
        })
        .unwrap_or(now_unix);
    let dedup_ts = ts_ms_raw.unwrap_or(ts);
    let entry_id = obj
        .get("id")
        .or_else(|| obj.get("seq"))
        .and_then(|v| {
            v.as_str()
                .map(str::to_string)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_else(|| format!("{dedup_ts}|{client_ip}|{domain}|{rule}|{msg}"));
    let dedup = format!("{prefix}:{entry_id}");
    if dedup_tracker.is_seen_in_window(&dedup) {
        return None;
    }

    if !explicit_adguard && !is_route_block {
        let inline = inline_cache.get_or_insert_with(|| inline_inputs.parse());
        let mut index_src = CompiledIndexSource::Lazy(index);
        resolve_rule_for_domain_with_inline(&domain, &client_ip, inline, &mut index_src)
            .filter(|m| m.kind == Some(RuleKind::Block))?;
    }

    let (matched_rule, list_source) = if is_route_block {
        let route_ctx = RouteBlockContext {
            rule,
            outbound,
            error_detail,
            domain: &domain,
            client_ip: &client_ip,
        };
        extract_route_block_attribution(&route_ctx, inline_inputs, index, inline_cache)
    } else {
        let inline = inline_cache.get_or_insert_with(|| inline_inputs.parse());
        let mut index_src = CompiledIndexSource::Lazy(index);
        resolve_block_attribution_with_inline(&domain, &client_ip, rule, "", inline, &mut index_src)
    };

    Some((
        dedup,
        DnsBlockEvent {
            timestamp_unix: ts,
            client_ip,
            client_name: String::new(),
            domain,
            matched_rule,
            list_source,
        },
    ))
}

/// Extract new DNS block events from core logs, `/tachyon/logs/recent`, `/tachyon/flight`,
/// and `/connections`, deduplicating against already-seen log/record keys.
pub fn ingest_core_telemetry_payloads_in(
    rt_dir: &Path,
    store: &RouterStoreData,
    live_recent_logs: &[String],
    logs_json: Option<&Value>,
    flight_json: Option<&Value>,
    conns_json: Option<&Value>,
    now_unix: i64,
) -> anyhow::Result<usize> {
    ingest_core_telemetry_payloads_tracked_in(
        rt_dir,
        store,
        live_recent_logs,
        logs_json,
        flight_json,
        conns_json,
        now_unix,
    )
    .map(|(added, _)| added)
}

fn ingest_core_telemetry_payloads_tracked_in(
    rt_dir: &Path,
    store: &RouterStoreData,
    live_recent_logs: &[String],
    logs_json: Option<&Value>,
    flight_json: Option<&Value>,
    conns_json: Option<&Value>,
    now_unix: i64,
) -> anyhow::Result<(usize, usize)> {
    let inline_inputs = InlineRulesInputSnapshot::from_store(store);
    ingest_core_telemetry_payloads_tracked_with_inputs_in(
        rt_dir,
        &inline_inputs,
        live_recent_logs,
        logs_json,
        flight_json,
        conns_json,
        now_unix,
    )
}

#[allow(clippy::too_many_arguments)]
fn ingest_core_telemetry_payloads_tracked_with_inputs_in(
    rt_dir: &Path,
    inline_inputs: &InlineRulesInputSnapshot,
    live_recent_logs: &[String],
    logs_json: Option<&Value>,
    flight_json: Option<&Value>,
    conns_json: Option<&Value>,
    now_unix: i64,
) -> anyhow::Result<(usize, usize)> {
    let _exec_guard = ingest_exec_lock()
        .lock()
        .map_err(|_| anyhow::anyhow!("telemetry ingest exec lock poisoned"))?;
    ingest_core_telemetry_payloads_with_sync_inputs_in(
        rt_dir,
        inline_inputs,
        live_recent_logs,
        logs_json,
        flight_json,
        conns_json,
        now_unix,
        telemetry_sync_state(),
    )
}

#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn ingest_core_telemetry_payloads_with_sync_in(
    rt_dir: &Path,
    store: &RouterStoreData,
    live_recent_logs: &[String],
    logs_json: Option<&Value>,
    flight_json: Option<&Value>,
    conns_json: Option<&Value>,
    now_unix: i64,
    sync_mutex: &Mutex<TelemetrySyncState>,
) -> anyhow::Result<(usize, usize)> {
    let inline_inputs = InlineRulesInputSnapshot::from_store(store);
    ingest_core_telemetry_payloads_with_sync_inputs_in(
        rt_dir,
        &inline_inputs,
        live_recent_logs,
        logs_json,
        flight_json,
        conns_json,
        now_unix,
        sync_mutex,
    )
}

#[allow(clippy::too_many_arguments)]
fn ingest_core_telemetry_payloads_with_sync_inputs_in(
    rt_dir: &Path,
    inline_inputs: &InlineRulesInputSnapshot,
    live_recent_logs: &[String],
    logs_json: Option<&Value>,
    flight_json: Option<&Value>,
    conns_json: Option<&Value>,
    now_unix: i64,
    sync_mutex: &Mutex<TelemetrySyncState>,
) -> anyhow::Result<(usize, usize)> {
    let mut index = LazyCompiledIndex::new(rt_dir);
    let mut inline_cache: Option<ParsedInlineRules> = None;
    let mut candidates: Vec<(String, DnsBlockEvent)> = Vec::new();
    let mut dedup_tracker = BatchDedupTracker::new(sync_mutex);

    for line in live_recent_logs {
        if let Some(item) = parse_text_log_dns_block(
            line,
            now_unix,
            inline_inputs,
            &mut index,
            &mut inline_cache,
            &dedup_tracker,
        ) {
            dedup_tracker.record_accepted(item.0.clone());
            candidates.push(item);
        }
    }

    if let Some(arr) = logs_json
        .and_then(|v| v.get("entries"))
        .and_then(Value::as_array)
    {
        for entry in arr {
            if let Some(item) = parse_json_entry_dns_block(
                entry,
                "corelog",
                now_unix,
                inline_inputs,
                &mut index,
                &mut inline_cache,
                &dedup_tracker,
            ) {
                dedup_tracker.record_accepted(item.0.clone());
                candidates.push(item);
            }
        }
    }

    if let Some(arr) = flight_json
        .and_then(|v| v.get("records").or_else(|| v.get("entries")))
        .and_then(Value::as_array)
    {
        for entry in arr {
            if let Some(item) = parse_json_entry_dns_block(
                entry,
                "flight",
                now_unix,
                inline_inputs,
                &mut index,
                &mut inline_cache,
                &dedup_tracker,
            ) {
                dedup_tracker.record_accepted(item.0.clone());
                candidates.push(item);
            }
        }
    }

    if let Some(arr) = conns_json
        .and_then(|v| v.get("connections"))
        .and_then(Value::as_array)
    {
        for entry in arr {
            if let Some(item) = parse_json_entry_dns_block(
                entry,
                "conn",
                now_unix,
                inline_inputs,
                &mut index,
                &mut inline_cache,
                &dedup_tracker,
            ) {
                dedup_tracker.record_accepted(item.0.clone());
                candidates.push(item);
            }
        }
    }

    let load_count = index.load_count;
    if candidates.is_empty() {
        return Ok((0, load_count));
    }

    let mut fresh = Vec::new();
    {
        let mut sync = sync_mutex
            .lock()
            .map_err(|_| anyhow::anyhow!("telemetry sync lock poisoned"))?;
        for (key, ev) in candidates {
            if mark_dedup_key(&mut sync, key) {
                fresh.push(ev);
            }
        }
    }

    let added = ingest_dns_block_events_in(rt_dir, fresh)?;
    Ok((added, load_count))
}

/// Poll `tachyon-core` logs/flight/connections at most once every `min_interval_secs`
/// and ingest any newly observed DNS block events into tmpfs.
pub async fn sync_telemetry_from_core_if_needed(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    min_interval_secs: i64,
) {
    let now = unix_now_secs();
    {
        let Ok(mut sync) = telemetry_sync_state().lock() else {
            return;
        };
        if min_interval_secs > 0 && now.saturating_sub(sync.last_poll_secs) < min_interval_secs {
            return;
        }
        sync.last_poll_secs = now;
    }

    let (core_running, live_logs) = {
        let live = state.live.read().await;
        (live.core_running, live.recent_logs.clone())
    };
    if !core_running && live_logs.is_empty() {
        return;
    }

    let (logs_val, flight_val, conns_val) = if core_running && !core.is_data_plane_busy().await {
        let (l, f, c) = tokio::join!(
            core.get_core_recent_logs("info", 120),
            core.get_core_flight_recorder(),
            core.clash_request("GET", "/connections", None),
        );
        (l.ok(), Some(f), c.ok())
    } else {
        (None, None, None)
    };
    let inline_inputs = {
        let store = state.data.read().await;
        InlineRulesInputSnapshot::from_store(&store)
    };

    let _ = ingest_core_telemetry_payloads_tracked_with_inputs_in(
        &runtime_state_dir(),
        &inline_inputs,
        &live_logs,
        logs_val.as_ref(),
        flight_val.as_ref(),
        conns_val.as_ref(),
        now,
    );
}

pub async fn query_dns_block_stats_for_state(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    period: &str,
) -> anyhow::Result<DnsBlockStatsResponse> {
    Box::pin(sync_telemetry_from_core_if_needed(state, core, 2)).await;
    let device_registry = { state.data.read().await.device_registry.clone() };
    let lan_devices = { state.live.read().await.lan_devices.clone() };
    let names = build_client_name_map(&device_registry, &lan_devices);
    query_dns_block_stats_in(&runtime_state_dir(), period, unix_now_secs(), &names)
}

fn read_last_update_timestamp_in(rt_dir: &Path) -> i64 {
    let path = rt_dir.join(HOSTS_LIST_STATUS_FILE);
    let Ok(raw) = std::fs::read_to_string(path) else {
        return 0;
    };
    serde_json::from_str::<Value>(&raw)
        .ok()
        .and_then(|v| v.get("updated_at").and_then(Value::as_i64))
        .unwrap_or(0)
}

fn read_hosts_list_has_failures_in(rt_dir: &Path) -> bool {
    let status_path = rt_dir.join(HOSTS_LIST_STATUS_FILE);
    let Ok(raw) = std::fs::read_to_string(&status_path) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return false;
    };
    if val.get("ok").and_then(Value::as_bool) == Some(false) {
        return true;
    }
    if matches!(
        val.get("status").and_then(Value::as_str),
        Some("partial" | "error")
    ) {
        return true;
    }
    val.get("sources")
        .and_then(Value::as_array)
        .is_some_and(|sources| {
            sources
                .iter()
                .any(|s| s.get("ok").and_then(Value::as_bool) == Some(false))
        })
}

fn should_trigger_hosts_update(
    has_urls: bool,
    schedule_secs: Option<u64>,
    last_ts: i64,
    now_ts: i64,
    next_retry_at: i64,
) -> bool {
    if !has_urls {
        return false;
    }
    if next_retry_at > 0 {
        return now_ts >= next_retry_at;
    }
    if last_ts <= 0 {
        return true;
    }
    schedule_secs
        .is_some_and(|interval_secs| now_ts.saturating_sub(last_ts) >= interval_secs as i64)
}

fn has_active_adguard_or_hosts_config(
    store: &RouterStoreData,
    active_urls: &[String],
    rt_dir: &Path,
) -> bool {
    if !active_urls.is_empty()
        || (store.settings.hosts_enabled && !store.settings.static_hosts.is_empty())
        || store.settings.block_doh
        || store.sections.iter().any(|s| {
            s.enabled
                && (s.connection_type == "hosts"
                    || s.action == "hosts"
                    || s.action == "block"
                    || s.action == "reject"
                    || s.connection_type == "block"
                    || s.connection_type == "reject"
                    || !s.hosts_list_urls.is_empty()
                    || !s.dns_hosts.is_empty())
        })
    {
        return true;
    }
    #[cfg(feature = "parental")]
    {
        if store.profiles.iter().any(|p| {
            p.enabled
                && (p.block_doh
                    || !p.blocked_domains.is_empty()
                    || !p.blocked_categories.is_empty())
        }) || store.schedules.iter().any(|s| {
            s.enabled
                && (s.action == "block"
                    || !s.blocked_domains.is_empty()
                    || !s.blocked_categories.is_empty())
        }) {
            return true;
        }
    }
    [
        format!("{TAG_BLOCK}.trs"),
        format!("{TAG_BLOCK}.json"),
        format!("{TAG_BLOCK_IMPORTANT}.trs"),
        format!("{TAG_BLOCK_IMPORTANT}.json"),
    ]
    .iter()
    .any(|name| rt_dir.join(name).exists())
}

/// Spawn background periodic updater for configured hosts/AdGuard lists and continuous
/// DNS block telemetry sync from `tachyon-core`.
pub(crate) fn adguard_hosts_retry_delay_secs(consecutive_failures: u32) -> i64 {
    match consecutive_failures {
        0 => 0,
        1 => 60,
        2 => 180,
        3 => 600,
        4 => 1800,
        _ => 3600,
    }
}

pub fn spawn_adguard_hosts_loop(state: Arc<AppState>, core: Arc<CoreManager>) {
    tokio::spawn(async move {
        // Short initial grace delay so core startup and interface bring-up finish first.
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
        let mut next_retry_at: i64 = 0;
        let mut consecutive_failures: u32 = 0;
        let mut prev_urls: Vec<String> = Vec::new();
        loop {
            let rt_dir = runtime_state_dir();
            let (urls, schedule, hosts_or_adguard_active, should_cleanup_orphans) = {
                let store = state.data.read().await;
                let active_urls = collect_active_hosts_list_urls(&store);
                let has_hosts_secs = has_active_hosts_sections(&store);
                let active = has_active_adguard_or_hosts_config(&store, &active_urls, &rt_dir);
                let cleanup = active_urls.is_empty() && !has_hosts_secs;
                (active_urls, auto_update_schedule(&store), active, cleanup)
            };
            if urls != prev_urls {
                consecutive_failures = 0;
                next_retry_at = 0;
                prev_urls = urls.clone();
            }
            if should_cleanup_orphans && cleanup_orphan_adguard_files_in(&rt_dir) {
                let running = { state.live.read().await.core_running };
                if running {
                    let _ = Box::pin(core.apply_or_reload_force_rulesets()).await;
                }
            }
            let last_ts = read_last_update_timestamp_in(&rt_dir);
            let now = unix_now_secs();
            if consecutive_failures == 0
                && next_retry_at == 0
                && !urls.is_empty()
                && read_hosts_list_has_failures_in(&rt_dir)
            {
                consecutive_failures = 1;
                let retry_delay = adguard_hosts_retry_delay_secs(1);
                next_retry_at = if now.saturating_sub(last_ts) >= retry_delay {
                    now
                } else {
                    now.saturating_add(retry_delay)
                };
            }

            if should_trigger_hosts_update(!urls.is_empty(), schedule, last_ts, now, next_retry_at)
            {
                match Box::pin(update_hosts_lists_in(&rt_dir, &state, &core, true)).await {
                    Ok(val)
                        if val.get("ok").and_then(Value::as_bool) == Some(true)
                            && val.get("status").and_then(Value::as_str) != Some("partial") =>
                    {
                        consecutive_failures = 0;
                        next_retry_at = 0;
                    }
                    Ok(_) | Err(_) => {
                        consecutive_failures = consecutive_failures.saturating_add(1);
                        let done_at = unix_now_secs();
                        next_retry_at = done_at
                            .saturating_add(adguard_hosts_retry_delay_secs(consecutive_failures));
                    }
                }
            }

            if hosts_or_adguard_active || core.is_telemetry_active() {
                Box::pin(sync_telemetry_from_core_if_needed(&state, &core, 8)).await;
            }
            tokio::time::sleep(std::time::Duration::from_secs(10)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_rt_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tachyon-adguard-test-{}-{}-{}",
            name,
            std::process::id(),
            unix_now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_hosts_adguard_exceptions_modifiers_and_ignores_unsupported() {
        let raw = "\
# Hosts file header
127.0.0.1 localhost
::1 ip6-localhost
0.0.0.0 ads.example.com tracking.example.com # inline comment
192.168.1.50 nas.lan
printer.lan 192.168.1.60

! AdGuard Home filter header
[Adblock Plus 2.0]
example.com##.ad-banner
example.com#@#.ad-banner
example.com#$#div { display: none; }
example.com#%#//scriptlet('noop')

||adnetwork.org^
||priority.adnetwork.org^$important
@@||safe.adnetwork.org^
@@||critical.adnetwork.org^$important
|exact-only.example.net^
*.wildcard-sub.example.net^
||v6-only.example.org^$dnstype=AAAA
||client-only.example.org^$client=192.168.1.50|10.0.0.0/8
||rewritten.lan^$dnsrewrite=192.168.1.77
||blocked-rewrite.org^$dnsrewrite=NXDOMAIN

! Unsupported rules must be ignored safely
||cdn.example.com^$third-party,script
||bad.example.com^$badfilter
||example.com/ads.js
/ads-[0-9]+\\.js/
";
        let parsed = parse_list_content(raw, "https://example.org/list.txt");

        assert_eq!(parsed.detected_format, "mixed");
        assert_eq!(
            parsed.static_hosts.get("nas.lan"),
            Some(&vec!["192.168.1.50".to_string()])
        );
        assert_eq!(
            parsed.static_hosts.get("printer.lan"),
            Some(&vec!["192.168.1.60".to_string()])
        );
        assert_eq!(
            parsed.static_hosts.get("rewritten.lan"),
            Some(&vec!["192.168.1.77".to_string()])
        );

        assert!(parsed.rules.iter().any(|r| {
            r.kind == RuleKind::Block
                && r.match_kind == MatchKind::Exact
                && r.domain == "ads.example.com"
        }));
        assert!(parsed.rules.iter().any(|r| {
            r.kind == RuleKind::Block
                && r.match_kind == MatchKind::Exact
                && r.domain == "tracking.example.com"
        }));
        assert!(!parsed.rules.iter().any(|r| r.domain == "localhost"));
        assert!(!parsed.rules.iter().any(|r| r.domain == "ip6-localhost"));
        assert!(!parsed.rules.iter().any(|r| r.domain == "cdn.example.com"));
        assert!(!parsed.rules.iter().any(|r| r.domain == "bad.example.com"));
        assert!(!parsed.rules.iter().any(|r| r.domain == "example.com"));

        assert!(parsed.rules.iter().any(|r| {
            r.kind == RuleKind::Block
                && !r.important
                && r.match_kind == MatchKind::Suffix
                && r.domain == "adnetwork.org"
        }));
        assert!(parsed.rules.iter().any(|r| {
            r.kind == RuleKind::Block && r.important && r.domain == "priority.adnetwork.org"
        }));
        assert!(parsed.rules.iter().any(|r| {
            r.kind == RuleKind::Allow
                && !r.important
                && r.match_kind == MatchKind::Suffix
                && r.domain == "safe.adnetwork.org"
        }));
        assert!(parsed.rules.iter().any(|r| {
            r.kind == RuleKind::Allow && r.important && r.domain == "critical.adnetwork.org"
        }));
        assert!(parsed.rules.iter().any(|r| {
            r.kind == RuleKind::Block
                && r.match_kind == MatchKind::Exact
                && r.domain == "exact-only.example.net"
        }));
        assert!(parsed.rules.iter().any(|r| {
            r.kind == RuleKind::Block
                && r.match_kind == MatchKind::Suffix
                && r.domain == "wildcard-sub.example.net"
        }));
        assert!(parsed.rules.iter().any(|r| {
            r.domain == "v6-only.example.org" && r.query_types == vec!["AAAA".to_string()]
        }));
        assert!(parsed.rules.iter().any(|r| {
            r.domain == "client-only.example.org"
                && r.client_cidrs == vec!["10.0.0.0/8".to_string(), "192.168.1.50/32".to_string()]
        }));
        assert!(
            parsed
                .rules
                .iter()
                .any(|r| { r.kind == RuleKind::Block && r.domain == "blocked-rewrite.org" })
        );
    }

    #[test]
    fn cross_list_exception_overrides_block_and_unchanged_compilation_reports_false() {
        let rt_dir = temp_rt_dir("compile");
        let list_a = (
            "https://list-a.invalid/ads.txt".to_string(),
            "||tracker.example.org^\n0.0.0.0 exact.example.org\n||forced.example.org^$important\n"
                .to_string(),
            true,
            String::new(),
        );
        let list_b = (
            "https://list-b.invalid/allow.txt".to_string(),
            "@@||tracker.example.org^\n@@||forced.example.org^\n@@||forced-allow.example.org^$important\n||forced-allow.example.org^$important\n"
                .to_string(),
            true,
            String::new(),
        );

        let (idx1, changed1) = compile_and_store_remote_lists_in(
            &rt_dir,
            &[list_a.clone(), list_b.clone()],
            1_700_000_000,
        )
        .unwrap();
        assert!(changed1, "first compile must mark tmpfs rulesets changed");
        assert!(ruleset_file_has_entries(
            &rt_dir.join(format!("{TAG_BLOCK}.json"))
        ));
        assert!(ruleset_file_has_entries(
            &rt_dir.join(format!("{TAG_ALLOW}.json"))
        ));
        assert!(ruleset_file_has_entries(
            &rt_dir.join(format!("{TAG_BLOCK_IMPORTANT}.json"))
        ));
        assert!(ruleset_file_has_entries(
            &rt_dir.join(format!("{TAG_ALLOW_IMPORTANT}.json"))
        ));

        // Recompiling semantically identical lists (even with extra comment lines) must NOT trigger reload.
        let list_a_comment = (
            list_a.0.clone(),
            format!("! Updated timestamp 2026-11-21\n{}", list_a.1),
            true,
            String::new(),
        );
        let (idx2, changed2) =
            compile_and_store_remote_lists_in(&rt_dir, &[list_a_comment, list_b], 1_700_003_600)
                .unwrap();
        assert!(!changed2, "comment-only change must not mark rules changed");
        assert_eq!(idx1.compiled_digest, idx2.compiled_digest);

        let store = RouterStoreData::default();
        // Cross-list exception overrides normal block on subdomain and domain.
        let m1 = resolve_rule_for_domain(
            "sub.tracker.example.org",
            "192.168.1.50",
            &store,
            Some(&idx2),
        )
        .unwrap();
        assert_eq!(m1.kind, Some(RuleKind::Allow));
        assert_eq!(m1.list_source, "https://list-b.invalid/allow.txt");

        // `$important` block overrides normal `@@` exception.
        let m2 = resolve_rule_for_domain(
            "sub.forced.example.org",
            "192.168.1.50",
            &store,
            Some(&idx2),
        )
        .unwrap();
        assert_eq!(m2.kind, Some(RuleKind::Block));

        // `$important` exception overrides `$important` block.
        let m3 = resolve_rule_for_domain(
            "forced-allow.example.org",
            "192.168.1.50",
            &store,
            Some(&idx2),
        )
        .unwrap();
        assert_eq!(m3.kind, Some(RuleKind::Allow));

        let _ = std::fs::remove_dir_all(&rt_dir);
    }

    #[test]
    fn stats_ring_caps_events_and_filters_by_period_and_client() {
        let rt_dir = temp_rt_dir("stats");
        let now = 1_700_100_000i64;
        let events = vec![
            DnsBlockEvent {
                timestamp_unix: now - 10 * 86_400,
                client_ip: "192.168.1.20".into(),
                client_name: String::new(),
                domain: "old-ad.example.org".into(),
                matched_rule: "||old-ad.example.org^".into(),
                list_source: "https://list-a.invalid/ads.txt".into(),
            },
            DnsBlockEvent {
                timestamp_unix: now - 2 * 86_400,
                client_ip: "192.168.1.20".into(),
                client_name: String::new(),
                domain: "week-ad.example.org".into(),
                matched_rule: "||week-ad.example.org^".into(),
                list_source: "https://list-a.invalid/ads.txt".into(),
            },
            DnsBlockEvent {
                timestamp_unix: now - 1_800,
                client_ip: "192.168.1.50".into(),
                client_name: String::new(),
                domain: "recent-ad.example.org".into(),
                matched_rule: "||recent-ad.example.org^".into(),
                list_source: "https://list-b.invalid/ads.txt".into(),
            },
            DnsBlockEvent {
                timestamp_unix: now - 300,
                client_ip: "192.168.1.50".into(),
                client_name: String::new(),
                domain: "recent-ad.example.org".into(),
                matched_rule: "||recent-ad.example.org^".into(),
                list_source: "https://list-b.invalid/ads.txt".into(),
            },
        ];
        ingest_dns_block_events_in(&rt_dir, events).unwrap();

        let mut names = HashMap::new();
        names.insert("192.168.1.50".to_string(), "workstation".to_string());

        let r_1h = query_dns_block_stats_in(&rt_dir, "1h", now, &names).unwrap();
        assert_eq!(r_1h.total_blocked, 2);
        assert_eq!(r_1h.unique_clients, 1);
        assert_eq!(r_1h.clients[0].client_ip, "192.168.1.50");
        assert_eq!(r_1h.clients[0].client_name, "workstation");
        assert_eq!(r_1h.clients[0].blocked_count, 2);
        assert_eq!(r_1h.top_domains[0].matched_rule, "||recent-ad.example.org^");

        let r_7d = query_dns_block_stats_in(&rt_dir, "7d", now, &names).unwrap();
        assert_eq!(r_7d.total_blocked, 3);
        assert_eq!(r_7d.unique_clients, 2);

        let r_all = query_dns_block_stats_in(&rt_dir, "all", now, &names).unwrap();
        assert_eq!(r_all.total_blocked, 4);
        assert!(query_dns_block_stats_in(&rt_dir, "99d", now, &names).is_err());

        // Test bounded ring buffer eviction while keeping unbounded rollup totals past MAX_STATS_EVENTS.
        let extra: Vec<DnsBlockEvent> = (0..(MAX_STATS_EVENTS + 100))
            .map(|i| DnsBlockEvent {
                timestamp_unix: now + i as i64,
                client_ip: "192.168.1.99".into(),
                client_name: String::new(),
                domain: format!("flood-{}.example.org", i % 20),
                matched_rule: "||example.org^".into(),
                list_source: "inline:test".into(),
            })
            .collect();
        ingest_dns_block_events_in(&rt_dir, extra).unwrap();
        let query_now = now + (MAX_STATS_EVENTS as i64) + 100;
        let r_all_past_cap = query_dns_block_stats_in(&rt_dir, "all", query_now, &names).unwrap();
        assert_eq!(
            r_all_past_cap.total_blocked,
            (MAX_STATS_EVENTS + 100 + 4) as u64
        );
        assert!(r_all_past_cap.recent_events.len() <= MAX_RECENT_EVENTS_RETURNED);

        let r_1h_past_cap = query_dns_block_stats_in(&rt_dir, "1h", query_now, &names).unwrap();
        let r_24h_past_cap = query_dns_block_stats_in(&rt_dir, "24h", query_now, &names).unwrap();
        assert!(
            r_1h_past_cap.total_blocked < r_24h_past_cap.total_blocked,
            "1h window ({}) must differ from 24h window ({}) after exceeding 4096 events",
            r_1h_past_cap.total_blocked,
            r_24h_past_cap.total_blocked
        );
        assert!(
            r_24h_past_cap.total_blocked < r_all_past_cap.total_blocked,
            "24h window ({}) must exclude older events counted in all-time ({})",
            r_24h_past_cap.total_blocked,
            r_all_past_cap.total_blocked
        );

        clear_dns_block_stats_at_in(&rt_dir, query_now + 10).unwrap();
        let r_cleared = query_dns_block_stats_in(&rt_dir, "all", query_now + 20, &names).unwrap();
        assert_eq!(r_cleared.total_blocked, 0);
        assert!(r_cleared.clients.is_empty());
        assert!(r_cleared.top_domains.is_empty());

        let _ = std::fs::remove_dir_all(&rt_dir);
    }

    #[test]
    fn ingests_core_logs_and_flight_and_deduplicates_identical_polls() {
        let rt_dir = temp_rt_dir("ingest");
        let list = (
            "https://ads.invalid/filter.txt".to_string(),
            "||telemetry.example.net^\n0.0.0.0 metrics.example.org\n".to_string(),
            true,
            String::new(),
        );
        let now = 1_700_200_000i64;
        compile_and_store_remote_lists_in(&rt_dir, &[list], now).unwrap();

        let store = RouterStoreData::default();
        let live_logs = vec![
            "[dns] client=192.168.1.42 domain=a.telemetry.example.net rcode=NXDOMAIN rule=adguard-block"
                .to_string(),
            "[dns] client=192.168.1.43 domain=allowlisted.example.com rcode=NOERROR".to_string(),
        ];
        let logs_json = json!({
            "entries": [
                {
                    "id": "log-101",
                    "ts": now - 5,
                    "msg": "dns blocked",
                    "domain": "metrics.example.org",
                    "client_ip": "192.168.1.44",
                    "rcode": "NXDOMAIN",
                    "rule": "adguard-block"
                }
            ]
        });
        let flight_json = json!({
            "records": [
                {
                    "id": "fl-202",
                    "ts": now - 2,
                    "host": "sub.telemetry.example.net",
                    "client": "192.168.1.42",
                    "status": "blocked",
                    "rule": "adguard-block"
                }
            ]
        });

        let added1 = ingest_core_telemetry_payloads_in(
            &rt_dir,
            &store,
            &live_logs,
            Some(&logs_json),
            Some(&flight_json),
            None,
            now,
        )
        .unwrap();
        assert_eq!(added1, 3);

        // Polling the same snapshots again must not double count.
        let added2 = ingest_core_telemetry_payloads_in(
            &rt_dir,
            &store,
            &live_logs,
            Some(&logs_json),
            Some(&flight_json),
            None,
            now + 5,
        )
        .unwrap();
        assert_eq!(added2, 0);

        let stats = query_dns_block_stats_in(&rt_dir, "1h", now + 5, &HashMap::new()).unwrap();
        assert_eq!(stats.total_blocked, 3);
        assert_eq!(stats.clients[0].client_ip, "192.168.1.42");
        assert_eq!(stats.clients[0].blocked_count, 2);
        assert!(
            stats
                .top_rules
                .iter()
                .any(|r| r.matched_rule == "||telemetry.example.net^"
                    && r.list_source == "https://ads.invalid/filter.txt"
                    && r.count == 2)
        );
        assert!(
            stats
                .top_rules
                .iter()
                .any(|r| r.matched_rule == "0.0.0.0 metrics.example.org"
                    && r.list_source == "https://ads.invalid/filter.txt"
                    && r.count == 1)
        );

        let _ = std::fs::remove_dir_all(&rt_dir);
    }

    #[test]
    fn ingest_reuses_inline_rules_preserving_tiers_exceptions_and_attribution() {
        let rt_dir = temp_rt_dir("inline-reuse");
        let mut store = RouterStoreData::default();
        store.settings.hosts_enabled = true;
        store.settings.static_hosts = vec![
            "||ads.inline.example^".into(),
            "@@||allowed.inline.example^".into(),
            "||override.inline.example^$important".into(),
            "@@||override.inline.example^".into(),
            "||client-only.inline.example^$client=192.168.50.0/24".into(),
        ];
        store.sections.push(crate::store::RoutingSection {
            id: "sec_ad".into(),
            label: "AdSec".into(),
            enabled: true,
            dns_hosts:
                "@@||forced-allow.inline.example^$important\n||forced-allow.inline.example^\n"
                    .into(),
            ..Default::default()
        });

        let now = 1_795_530_000i64;
        // Batch 1: no block events at all
        let n0 = ingest_core_telemetry_payloads_in(
            &rt_dir,
            &store,
            &["normal info line".to_string()],
            None,
            None,
            None,
            now,
        )
        .unwrap();
        assert_eq!(n0, 0);

        // Batch 2: mixed events checking inline block, important override, allow exception, and client CIDR
        let logs = vec![
            "dns rejected query ads.inline.example from 192.168.50.10".to_string(),
            "dns rejected query allowed.inline.example from 192.168.50.10".to_string(),
            "dns rejected query override.inline.example from 192.168.50.10".to_string(),
            "dns rejected query forced-allow.inline.example from 192.168.50.10".to_string(),
            "dns rejected query client-only.inline.example from 192.168.50.10".to_string(),
            "dns rejected query client-only.inline.example from 10.0.0.5".to_string(),
        ];
        let flight = json!({
            "entries": [
                {
                    "id": "f-inline-1",
                    "timestamp": now + 1,
                    "rule": "route(adguard)",
                    "outbound": "block",
                    "host": "ads.inline.example",
                    "source": "192.168.50.10"
                }
            ]
        });
        let n1 = ingest_core_telemetry_payloads_in(
            &rt_dir,
            &store,
            &logs,
            None,
            Some(&flight),
            None,
            now + 2,
        )
        .unwrap();
        assert_eq!(n1, 4);

        let stats = query_dns_block_stats_in(&rt_dir, "all", now + 2, &HashMap::new()).unwrap();
        assert_eq!(stats.total_blocked, 4);
        assert!(stats.top_rules.iter().any(|r| {
            r.matched_rule == "||override.inline.example^$important"
                && r.list_source == "inline:global"
                && r.count == 1
        }));
        assert!(stats.top_rules.iter().any(|r| {
            r.matched_rule == "||client-only.inline.example^$client=192.168.50.0/24"
                && r.list_source == "inline:global"
                && r.count == 1
        }));

        let _ = std::fs::remove_dir_all(&rt_dir);
    }

    #[test]
    fn inline_rule_input_snapshot_matches_enabled_store_inputs() {
        let mut store = RouterStoreData::default();
        store.settings.hosts_enabled = true;
        store.settings.static_hosts = vec![
            "0.0.0.0 global-host.example".to_string(),
            "||global-ad.example^".to_string(),
        ];
        store.sections = vec![
            crate::store::RoutingSection {
                id: "sec-1".to_string(),
                label: "Section One".to_string(),
                enabled: true,
                dns_hosts: "192.168.1.10 section-host.example\n||section-ad.example^".to_string(),
                ..Default::default()
            },
            crate::store::RoutingSection {
                id: "disabled".to_string(),
                enabled: false,
                dns_hosts: "||disabled.example^".to_string(),
                ..Default::default()
            },
        ];

        let expected = collect_inline_rules(&store);
        let snapshot = InlineRulesInputSnapshot::from_store(&store);
        let actual = snapshot.parse();

        assert_eq!(
            serde_json::to_value(&actual).unwrap(),
            serde_json::to_value(&expected).unwrap()
        );
        assert!(
            actual
                .rules
                .iter()
                .any(|rule| rule.domain == "global-host.example")
        );
        assert!(actual.static_hosts.contains_key("section-host.example"));
        assert!(!actual.static_hosts.contains_key("disabled.example"));
        assert!(
            actual
                .rules
                .iter()
                .any(|rule| rule.domain == "global-ad.example")
        );
        assert!(
            actual
                .rules
                .iter()
                .any(|rule| rule.domain == "section-ad.example")
        );
        assert!(
            !actual
                .rules
                .iter()
                .any(|rule| rule.domain == "disabled.example")
        );
    }

    #[test]
    fn collects_urls_excluding_disabled_and_parses_intervals() {
        let mut store = RouterStoreData::default();
        store.settings.hosts_enabled = true;
        store.settings.hosts_list_urls = vec!["https://g.invalid/a.txt".into()];
        let mut sec1 = crate::store::RoutingSection {
            id: "adguard".into(),
            label: "AdGuard".into(),
            enabled: true,
            hosts_list_urls: vec![
                "https://s.invalid/active.txt".into(),
                "https://s.invalid/off.txt".into(),
                "https://g.invalid/a.txt".into(),
            ],
            hosts_list_disabled: vec!["https://s.invalid/off.txt".into()],
            ..Default::default()
        };
        let sec2 = crate::store::RoutingSection {
            id: "disabled-sec".into(),
            label: "DisabledSec".into(),
            enabled: false,
            hosts_list_urls: vec!["https://s.invalid/disabled-sec.txt".into()],
            ..Default::default()
        };
        store.sections = vec![sec1.clone(), sec2];

        let urls = collect_active_hosts_list_urls(&store);
        assert_eq!(
            urls,
            vec![
                "https://g.invalid/a.txt".to_string(),
                "https://s.invalid/active.txt".to_string(),
            ]
        );

        assert_eq!(parse_update_interval_secs("1h"), 3_600);
        assert_eq!(parse_update_interval_secs("12h"), 43_200);
        assert_eq!(parse_update_interval_secs("24h"), 86_400);
        assert_eq!(parse_update_interval_secs("7d"), 604_800);
        assert_eq!(parse_update_interval_secs("1m"), MIN_UPDATE_INTERVAL_SECS);
        sec1.hosts_list_auto_update = true;
        sec1.hosts_list_update_interval = "6h".into();
        store.sections[0] = sec1;
        assert_eq!(auto_update_schedule(&store), Some(21_600));
    }

    #[test]
    fn ingests_real_flight_outbound_block_and_ip_targets_and_clears_stats() {
        let rt_dir = temp_rt_dir("flight-outbound-block");
        let store = RouterStoreData::default();
        let now = 1_795_520_000i64;

        let flight_json = json!({
            "entries": [
                {
                    "id": 1001,
                    "timestamp_ms": now * 1000,
                    "source": "192.168.1.137:36002",
                    "host": "logservice-dra.dt.hihonorcloud.com",
                    "destination": "logservice-dra.dt.hihonorcloud.com:443",
                    "outbound": "block",
                    "error_detail": "blocked by outbound",
                    "rule": "rule_set=[trs-ads_hagezi_pro] => route(block)"
                },
                {
                    "id": 1002,
                    "timestamp_ms": (now + 1) * 1000,
                    "source": "192.168.1.137:36010",
                    "host": "logservice-dra.dt.hihonorcloud.com",
                    "destination": "logservice-dra.dt.hihonorcloud.com:443",
                    "outbound": "block",
                    "error_detail": "blocked by outbound",
                    "rule": "rule_set=[trs-ads_hagezi_pro] => route(block)"
                },
                {
                    "id": 1003,
                    "timestamp_ms": (now + 2) * 1000,
                    "source": "192.168.1.140:51234",
                    "host": "",
                    "destination": "149.154.167.51:443",
                    "outbound": "block",
                    "error_detail": "blocked by outbound",
                    "rule": "ip_cidr=[149.154.160.0/20] => route(block)"
                }
            ]
        });

        let added = ingest_core_telemetry_payloads_in(
            &rt_dir,
            &store,
            &[],
            None,
            Some(&flight_json),
            None,
            now + 2,
        )
        .unwrap();
        assert_eq!(added, 3);

        let stats = query_dns_block_stats_in(&rt_dir, "24h", now + 3, &HashMap::new()).unwrap();
        assert_eq!(stats.total_blocked, 3);
        assert_eq!(stats.unique_clients, 2);
        assert_eq!(stats.unique_domains, 2);
        assert_eq!(
            stats.top_domains[0].domain,
            "logservice-dra.dt.hihonorcloud.com"
        );
        assert_eq!(stats.top_domains[0].count, 2);
        assert_eq!(stats.top_domains[0].list_source, "trs-ads_hagezi_pro");
        assert!(
            stats
                .top_domains
                .iter()
                .any(|d| d.domain == "149.154.167.51" && d.count == 1)
        );
        assert_eq!(stats.clients[0].client_ip, "192.168.1.137");
        assert_eq!(stats.clients[0].blocked_count, 2);

        clear_dns_block_stats_at_in(&rt_dir, now + 10).unwrap();
        let after_clear =
            query_dns_block_stats_in(&rt_dir, "24h", now + 11, &HashMap::new()).unwrap();
        assert_eq!(after_clear.total_blocked, 0);

        // Older buffered entries must not reappear after clear.
        let added_again = ingest_core_telemetry_payloads_in(
            &rt_dir,
            &store,
            &[],
            None,
            Some(&flight_json),
            None,
            now + 12,
        )
        .unwrap();
        assert_eq!(added_again, 0);

        // New block event after clear timestamp is recorded normally.
        let newer_flight = json!({
            "entries": [
                {
                    "id": 1004,
                    "timestamp_ms": (now + 15) * 1000,
                    "source": "192.168.1.140:51290",
                    "destination": "149.154.167.91:443",
                    "outbound": "block",
                    "error_detail": "blocked by outbound",
                    "rule": "ip_cidr=[149.154.160.0/20] => route(block)"
                }
            ]
        });
        let added_new = ingest_core_telemetry_payloads_in(
            &rt_dir,
            &store,
            &[],
            None,
            Some(&newer_flight),
            None,
            now + 16,
        )
        .unwrap();
        assert_eq!(added_new, 1);

        let after_new =
            query_dns_block_stats_in(&rt_dir, "24h", now + 16, &HashMap::new()).unwrap();
        assert_eq!(after_new.total_blocked, 1);
        assert_eq!(after_new.top_domains[0].domain, "149.154.167.91");

        let _ = std::fs::remove_dir_all(&rt_dir);
    }

    #[test]
    fn write_ruleset_bucket_removes_stale_trs_when_tier_becomes_empty() {
        let rt_dir = temp_rt_dir("stale_trs");
        write_ruleset_bucket_in(&rt_dir, TAG_BLOCK, &["ads.example.org".into()], &[]).unwrap();
        let trs_path = rt_dir.join(format!("{TAG_BLOCK}.trs"));
        let mut fake_trs = vec![0u8; 96];
        fake_trs[0..4].copy_from_slice(b"TSRS");
        fake_trs[4..8].copy_from_slice(&2u32.to_le_bytes());
        std::fs::write(&trs_path, &fake_trs).unwrap();
        assert!(trs_path.exists());

        let changed = write_ruleset_bucket_in(&rt_dir, TAG_BLOCK, &[], &[]).unwrap();
        assert!(changed);
        assert!(!trs_path.exists());
        assert!(resolve_tier_ruleset_in(&rt_dir, TAG_BLOCK).is_none());

        let _ = std::fs::remove_dir_all(&rt_dir);
    }

    #[test]
    fn resolve_tier_ruleset_prefers_valid_trs_and_falls_back_to_json() {
        let rt_dir = temp_rt_dir("resolve_tier");
        write_ruleset_bucket_in(&rt_dir, TAG_BLOCK, &["ads.example.org".into()], &[]).unwrap();

        let (resolved_json, fmt_json) = resolve_tier_ruleset_in(&rt_dir, TAG_BLOCK).unwrap();
        assert_eq!(fmt_json, "source");
        assert!(resolved_json.ends_with(format!("{TAG_BLOCK}.json")));

        let trs_path = rt_dir.join(format!("{TAG_BLOCK}.trs"));
        std::fs::write(&trs_path, b"corrupt").unwrap();
        let (fallback_path, fallback_fmt) = resolve_tier_ruleset_in(&rt_dir, TAG_BLOCK).unwrap();
        assert_eq!(fallback_fmt, "source");
        assert!(fallback_path.ends_with(format!("{TAG_BLOCK}.json")));

        let mut valid_trs = vec![0u8; 96];
        valid_trs[0..4].copy_from_slice(b"TSRS");
        valid_trs[4..8].copy_from_slice(&2u32.to_le_bytes());
        std::fs::write(&trs_path, &valid_trs).unwrap();
        let (resolved_trs, fmt_trs) = resolve_tier_ruleset_in(&rt_dir, TAG_BLOCK).unwrap();
        assert_eq!(fmt_trs, "trs");
        assert_eq!(resolved_trs, trs_path);

        let _ = std::fs::remove_dir_all(&rt_dir);
    }

    #[test]
    fn compile_adguard_tiers_to_trs_in_skips_gracefully_when_binary_missing() {
        let rt_dir = temp_rt_dir("missing_bin");
        write_ruleset_bucket_in(&rt_dir, TAG_BLOCK, &["ads.example.org".into()], &[]).unwrap();
        assert!(!compile_adguard_tiers_to_trs_in(
            &rt_dir,
            &rt_dir.join("nonexistent-tachyon-core").to_string_lossy()
        ));
        assert!(!rt_dir.join(format!("{TAG_BLOCK}.trs")).exists());

        let _ = std::fs::remove_dir_all(&rt_dir);
    }

    #[test]
    fn lazy_compiled_index_skips_file_load_when_unneeded_and_loads_once_when_needed() {
        let rt_dir = temp_rt_dir("lazy_idx");
        let idx_payload = CompiledAdguardIndex {
            version: 1,
            compiled_digest: "h1".into(),
            updated_at: 1_700_000_000,
            total_block_rules: 1,
            block_suffix: vec!["tracker.invalid".into()],
            sources: vec![ListSourceStatus {
                url: "https://example.invalid/ads.txt".into(),
                entries: 1,
                block_rules: 1,
                ok: true,
                ..Default::default()
            }],
            block_suffix_meta: BTreeMap::from([(
                "tracker.invalid".into(),
                CompactRuleRef {
                    src_idx: 0,
                    flags: 4,
                    custom_rule: None,
                },
            )]),
            ..Default::default()
        };
        std::fs::write(
            rt_dir.join(ADGUARD_COMPILED_FILE),
            serde_json::to_vec(&idx_payload).unwrap(),
        )
        .unwrap();

        let mut store = RouterStoreData::default();
        store.settings.hosts_enabled = true;
        store.settings.static_hosts = vec!["||imp.example.invalid^$important".into()];

        // Case 1: Normal allowed telemetry without block heuristics -> 0 compiled index loads
        let ok_flight = json!({
            "entries": [{
                "id": "ok-1",
                "outbound": "direct-out",
                "host": "good.example.com",
                "rule": "route(direct-out)"
            }]
        });
        let (added0, loads0) = ingest_core_telemetry_payloads_tracked_in(
            &rt_dir,
            &store,
            &["2026-11-28 INFO connection accepted host=good.example.com".to_string()],
            None,
            Some(&ok_flight),
            None,
            1_700_000_010,
        )
        .unwrap();
        assert_eq!(added0, 0);
        assert_eq!(loads0, 0);

        // Case 2: route(block) with explicit rule_set=[] and inline $important -> 0 compiled index loads
        let route_flight = json!({
            "entries": [{
                "id": "rs-1",
                "outbound": "block",
                "host": "ads.example.net",
                "rule": "rule_set=[adguard-block] => route(block)",
                "client_ip": "192.168.1.50"
            }, {
                "id": "imp-1",
                "outbound": "block",
                "host": "sub.imp.example.invalid",
                "rule": "adguard-block",
                "client_ip": "192.168.1.50"
            }]
        });
        let (added1, loads1) = ingest_core_telemetry_payloads_tracked_in(
            &rt_dir,
            &store,
            &[],
            None,
            Some(&route_flight),
            None,
            1_700_000_020,
        )
        .unwrap();
        assert_eq!(added1, 2);
        assert_eq!(loads1, 0);

        // Case 3: Unattributed block matching remote compiled list -> loads compiled index once
        let remote_flight = json!({
            "entries": [{
                "id": "rem-1",
                "outbound": "block",
                "host": "cdn.tracker.invalid",
                "rule": "adguard-block",
                "client_ip": "192.168.1.51"
            }, {
                "id": "rem-2",
                "outbound": "block",
                "host": "api.tracker.invalid",
                "rule": "adguard-block",
                "client_ip": "192.168.1.52"
            }]
        });
        let (added2, loads2) = ingest_core_telemetry_payloads_tracked_in(
            &rt_dir,
            &store,
            &[],
            None,
            Some(&remote_flight),
            None,
            1_700_000_030,
        )
        .unwrap();
        assert_eq!(added2, 2);
        assert_eq!(loads2, 1);

        let stats =
            query_dns_block_stats_in(&rt_dir, "24h", 1_700_000_040, &HashMap::new()).unwrap();
        assert_eq!(stats.total_blocked, 4);
        assert!(
            stats
                .top_lists
                .iter()
                .any(|l| l.list_source == "https://example.invalid/ads.txt" && l.count == 2)
        );

        // Repeated poll of already-seen events skips compiled index load completely (0 loads)
        let (added_repeat, loads_repeat) = ingest_core_telemetry_payloads_tracked_in(
            &rt_dir,
            &store,
            &[],
            None,
            Some(&remote_flight),
            None,
            1_700_000_050,
        )
        .unwrap();
        assert_eq!(added_repeat, 0);
        assert_eq!(loads_repeat, 0);

        let _ = std::fs::remove_dir_all(&rt_dir);
    }

    #[test]
    fn dedup_ring_bounds_capacity_with_fifo_eviction() {
        let mut sync = TelemetrySyncState::default();
        for i in 0..MAX_INGESTED_LOG_KEYS {
            assert!(mark_dedup_key(&mut sync, format!("k-{i}")));
        }
        assert_eq!(sync.seen_keys.len(), MAX_INGESTED_LOG_KEYS);
        assert!(!mark_dedup_key(&mut sync, "k-0".to_string()));

        assert!(mark_dedup_key(&mut sync, "k-new".to_string()));
        assert_eq!(sync.seen_keys.len(), MAX_INGESTED_LOG_KEYS);
        assert!(!sync.seen_keys.contains_key("k-0"));
        assert!(sync.seen_keys.contains_key("k-1"));
        assert!(sync.seen_keys.contains_key("k-new"));
    }

    #[test]
    fn dedup_intra_batch_fifo_eviction_matches_sequential_semantics() {
        let rt_dir = temp_rt_dir("fifo_intra_batch");
        let rt_dir_ref = temp_rt_dir("fifo_intra_batch_ref");
        let store = RouterStoreData::default();
        let iso_sync = Mutex::new(TelemetrySyncState::default());
        let mut ref_sync = TelemetrySyncState::default();

        // Prefill exactly MAX_INGESTED_LOG_KEYS (2048) keys
        let mut prefill_entries = Vec::with_capacity(MAX_INGESTED_LOG_KEYS);
        for i in 0..MAX_INGESTED_LOG_KEYS {
            prefill_entries.push(json!({
                "id": format!("fifo-pre-{i:04}"),
                "outbound": "block",
                "host": "fifo-pre.ads.invalid",
                "rule": "rule_set=[adguard-block] => route(block)",
                "client_ip": "192.168.1.90",
                "timestamp": 1_700_050_000i64 + (i as i64)
            }));
            mark_dedup_key(&mut ref_sync, format!("flight:fifo-pre-{i:04}"));
        }
        let prefill_flight = json!({ "entries": prefill_entries });
        let (pre_added, _) = ingest_core_telemetry_payloads_with_sync_in(
            &rt_dir,
            &store,
            &[],
            None,
            Some(&prefill_flight),
            None,
            1_700_060_000,
            &iso_sync,
        )
        .unwrap();
        assert_eq!(pre_added, MAX_INGESTED_LOG_KEYS);

        // Single mixed batch: 1 new key (evicts fifo-pre-0000), alive key fifo-pre-0500 (skipped),
        // just-evicted fifo-pre-0000 (accepted!), duplicate fifo-pre-0000 (skipped),
        // non-block entry (ignored), and >2048 overflow wrap testing 2x capacity.
        let mut mixed_entries = vec![
            json!({
                "id": "fifo-new-0",
                "outbound": "block",
                "host": "fifo-new.ads.invalid",
                "rule": "rule_set=[adguard-block] => route(block)",
                "client_ip": "192.168.1.91",
                "timestamp": 1_700_060_010i64
            }),
            json!({
                "id": "fifo-pre-0500",
                "outbound": "block",
                "host": "fifo-pre.ads.invalid",
                "rule": "rule_set=[adguard-block] => route(block)",
                "client_ip": "192.168.1.90",
                "timestamp": 1_700_050_500i64
            }),
            json!({
                "id": "non-block-ignored",
                "outbound": "direct",
                "host": "ok.example.org",
                "rule": "final",
                "client_ip": "192.168.1.92",
                "timestamp": 1_700_060_011i64
            }),
            json!({
                "id": "fifo-pre-0000",
                "outbound": "block",
                "host": "fifo-pre.ads.invalid",
                "rule": "rule_set=[adguard-block] => route(block)",
                "client_ip": "192.168.1.90",
                "timestamp": 1_700_050_000i64
            }),
            json!({
                "id": "fifo-pre-0000",
                "outbound": "block",
                "host": "fifo-pre.ads.invalid",
                "rule": "rule_set=[adguard-block] => route(block)",
                "client_ip": "192.168.1.90",
                "timestamp": 1_700_050_000i64
            }),
        ];
        // Reference sequential pass on first mixed batch
        let mut ref_keys_1 = Vec::new();
        for (idx, expected) in [
            ("flight:fifo-new-0", true),
            ("flight:fifo-pre-0500", false),
            ("flight:fifo-pre-0000", true),
            ("flight:fifo-pre-0000", false),
        ] {
            let got = mark_dedup_key(&mut ref_sync, idx.to_string());
            assert_eq!(got, expected);
            if got {
                ref_keys_1.push(idx);
            }
        }

        let mixed_batch = json!({ "entries": mixed_entries.clone() });
        let (added, _) = ingest_core_telemetry_payloads_with_sync_in(
            &rt_dir,
            &store,
            &[],
            None,
            Some(&mixed_batch),
            None,
            1_700_060_020,
            &iso_sync,
        )
        .unwrap();
        assert_eq!(
            added,
            ref_keys_1.len(),
            "exact parity with sequential FIFO dedup"
        );
        assert_eq!(
            iso_sync.lock().unwrap().seen_order,
            ref_sync.seen_order,
            "FIFO buffer contents must match sequentially bit-for-bit"
        );

        // Stress batch > 2x MAX_INGESTED_LOG_KEYS with repeating keys across multiple sources
        mixed_entries.clear();
        let mut expected_count = 0usize;
        for i in 0..(MAX_INGESTED_LOG_KEYS * 2 + 50) {
            let id = format!("wrap-{:04}", i % (MAX_INGESTED_LOG_KEYS + 10));
            let key = format!("conn:{id}");
            if mark_dedup_key(&mut ref_sync, key) {
                expected_count += 1;
            }
            mixed_entries.push(json!({
                "id": id,
                "outbound": "block",
                "host": "wrap.ads.invalid",
                "rule": "rule_set=[adguard-block] => route(block)",
                "client_ip": "192.168.1.93",
                "timestamp": 1_700_061_000i64 + (i as i64)
            }));
        }
        let wrap_conns = json!({ "connections": mixed_entries });
        let (wrap_added, _) = ingest_core_telemetry_payloads_with_sync_in(
            &rt_dir_ref,
            &store,
            &[],
            None,
            None,
            Some(&wrap_conns),
            1_700_062_000,
            &iso_sync,
        )
        .unwrap();
        assert_eq!(wrap_added, expected_count);
        assert_eq!(iso_sync.lock().unwrap().seen_order, ref_sync.seen_order);

        let _ = std::fs::remove_dir_all(&rt_dir);
        let _ = std::fs::remove_dir_all(&rt_dir_ref);
    }

    #[test]
    fn query_dns_block_stats_top_n_truncation_and_latest_rule_update() {
        let rt_dir = temp_rt_dir("stats_trunc");
        let now = 1_700_100_000i64;
        let mut events = Vec::new();
        for i in 0..80 {
            let domain = format!("dom-{i:03}.tracker.invalid");
            let repeats = if i < 5 { 3 } else { 1 };
            for r in 0..repeats {
                events.push(DnsBlockEvent {
                    timestamp_unix: now - 100 + (i as i64) + (r as i64 * 1000),
                    client_ip: format!("192.168.1.{}", 10 + (i % 4)),
                    client_name: String::new(),
                    domain: domain.clone(),
                    matched_rule: if r > 0 {
                        format!("||{domain}^$important")
                    } else {
                        format!("||{domain}^")
                    },
                    list_source: if i % 2 == 0 {
                        "list-a".into()
                    } else {
                        "list-b".into()
                    },
                });
            }
        }
        ingest_dns_block_events_in(&rt_dir, events).unwrap();
        let mut cnames = HashMap::new();
        cnames.insert("192.168.1.10".to_string(), "Desk".to_string());
        let stats = query_dns_block_stats_in(&rt_dir, "24h", now + 2_000, &cnames).unwrap();

        assert_eq!(stats.total_blocked, 90);
        assert_eq!(stats.unique_clients, 4);
        assert_eq!(stats.unique_domains, 80);
        assert_eq!(stats.top_domains.len(), 50);
        assert_eq!(stats.top_rules.len(), 50);
        assert_eq!(stats.top_domains[0].domain, "dom-000.tracker.invalid");
        assert_eq!(stats.top_domains[0].count, 3);
        assert_eq!(
            stats.top_domains[0].matched_rule,
            "||dom-000.tracker.invalid^$important"
        );
        let desk = stats
            .clients
            .iter()
            .find(|c| c.client_ip == "192.168.1.10")
            .unwrap();
        assert_eq!(desk.client_name, "Desk");
        assert_eq!(desk.top_domains.len(), 20);

        let _ = std::fs::remove_dir_all(&rt_dir);
    }

    #[test]
    fn compacts_verbose_rule_set_matched_rule_and_writes_compact_json() {
        let rt_dir = temp_rt_dir("compact_stats");
        let now = 1_700_100_000i64;
        let long_rule = "rule_set=[trs-ads_hagezi_pro trs-win_spy trs-xiaomi_smarttv_ads trs-phishing_malware_block trs-telemetry_mobile_block trs-android_ads_block trs-gambling_block]";
        assert!(long_rule.len() > 96);
        ingest_dns_block_events_in(
            &rt_dir,
            vec![DnsBlockEvent {
                timestamp_unix: now,
                client_ip: "192.168.1.10".into(),
                client_name: String::new(),
                domain: "ads.example.org".into(),
                matched_rule: long_rule.into(),
                list_source: "trs-ads_hagezi_pro".into(),
            }],
        )
        .unwrap();
        let raw = std::fs::read_to_string(rt_dir.join(DNS_BLOCK_STATS_FILE)).unwrap();
        assert!(!raw.contains('\n'), "stats JSON must be written compactly");
        let stats = query_dns_block_stats_in(&rt_dir, "24h", now + 10, &HashMap::new()).unwrap();
        assert_eq!(
            stats.top_domains[0].matched_rule,
            "rule_set=[trs-ads_hagezi_pro +6]"
        );
        let _ = std::fs::remove_dir_all(&rt_dir);
    }

    #[test]
    fn test_bug007_sinkhole_ipv6_loopback_and_ntp_clock_rollback() {
        assert!(is_sinkhole_ip(&std::net::IpAddr::V6(
            std::net::Ipv6Addr::LOCALHOST
        )));

        let rt_dir = temp_rt_dir("bug007_clock_rollback");
        let store = RouterStoreData::default();
        // Simulate pre-NTP clock jump into the future when user cleared stats
        clear_dns_block_stats_at_in(&rt_dir, 2_000_000_000).unwrap();
        // Simulate clearing again after NTP stepped clock back to normal time
        clear_dns_block_stats_at_in(&rt_dir, 1_700_000_000).unwrap();

        let flight_json = json!({
            "entries": [
                {
                    "id": 9001,
                    "timestamp_ms": 1_700_000_005_i64 * 1000,
                    "source": "192.168.1.55:50000",
                    "host": "ads.example.org",
                    "destination": "0.0.0.0:443",
                    "outbound": "block",
                    "error_detail": "blocked",
                    "rule": "rule_set=[trs-ads_hagezi_pro] => route(block)"
                }
            ]
        });
        let added = ingest_core_telemetry_payloads_in(
            &rt_dir,
            &store,
            &[],
            None,
            Some(&flight_json),
            None,
            1_700_000_010,
        )
        .unwrap();
        assert_eq!(added, 1, "clock rollback must not latch future cutoff");
        let _ = std::fs::remove_dir_all(&rt_dir);
    }

    #[test]
    fn test_should_trigger_hosts_update_initial_fetch_even_without_schedule() {
        assert!(!should_trigger_hosts_update(false, Some(3600), 0, 1000, 0));
        assert!(should_trigger_hosts_update(true, None, 0, 1000, 0));
        assert!(!should_trigger_hosts_update(true, None, 1000, 2000, 0));
        assert!(!should_trigger_hosts_update(true, None, 0, 1020, 1060));
        assert!(should_trigger_hosts_update(true, None, 0, 1060, 1060));
        assert!(should_trigger_hosts_update(true, Some(3600), 1000, 4600, 0));
    }

    #[test]
    fn test_dns_flight_recorder_block_entry_increments_adguard_stats() {
        let rt_dir = temp_rt_dir("flight_dns_adguard_stats");
        let mut store = RouterStoreData::default();
        store.settings.block_doh = true;
        assert!(has_active_adguard_or_hosts_config(&store, &[], &rt_dir));

        let now = 1_700_000_500_i64;
        let flight_json = json!({
            "entries": [
                {
                    "id": 9101,
                    "timestamp_ms": now * 1000,
                    "network": "dns",
                    "inbound": "dns-in",
                    "source": "192.168.1.42",
                    "host": "ads.tracker.example",
                    "destination": "ads.tracker.example:53",
                    "outbound": "reject",
                    "status": "rejected",
                    "rule": "rule_set=[adguard-block] => dns(reject)",
                    "error_detail": "predefined NXDOMAIN"
                }
            ]
        });

        let added = ingest_core_telemetry_payloads_in(
            &rt_dir,
            &store,
            &[],
            None,
            Some(&flight_json),
            None,
            now + 5,
        )
        .unwrap();
        assert_eq!(added, 1);

        let stats = query_dns_block_stats_in(&rt_dir, "24h", now + 5, &HashMap::new()).unwrap();
        assert_eq!(stats.total_blocked, 1);
        assert_eq!(stats.top_domains.len(), 1);
        assert_eq!(stats.top_domains[0].domain, "ads.tracker.example");
        assert_eq!(stats.clients.len(), 1);
        assert_eq!(stats.clients[0].client_ip, "192.168.1.42");
        assert_eq!(stats.clients[0].blocked_count, 1);
        let _ = std::fs::remove_dir_all(&rt_dir);
    }

    #[test]
    fn test_quic_udp_443_reject_excluded_from_adblock_stats() {
        let rt_dir = std::env::temp_dir().join(format!(
            "tachyon-adg-quic-{}-{}",
            std::process::id(),
            unix_now_secs()
        ));
        let _ = std::fs::remove_dir_all(&rt_dir);
        let now = unix_now_secs();
        let store = RouterStoreData::default();
        let flight_json = json!({
            "entries": [
                {
                    "timestamp_ms": (now + 1) * 1000,
                    "network": "udp",
                    "src_ip": "192.168.1.50",
                    "host": "video.example",
                    "dst_port": 443,
                    "outbound": "block",
                    "rule": "network=udp port=443 => route(block)",
                    "error": "blocked by outbound block"
                },
                {
                    "timestamp_ms": (now + 2) * 1000,
                    "network": "udp",
                    "src_ip": "192.168.1.50",
                    "host": "ads.explicit.example",
                    "dst_port": 53,
                    "rule": "rule_set=adguard-block => dns(reject)",
                    "rcode": "NXDOMAIN"
                }
            ]
        });

        let added = ingest_core_telemetry_payloads_in(
            &rt_dir,
            &store,
            &[],
            None,
            Some(&flight_json),
            None,
            now + 5,
        )
        .unwrap();
        assert_eq!(added, 1);

        let stats = query_dns_block_stats_in(&rt_dir, "24h", now + 5, &HashMap::new()).unwrap();
        assert_eq!(stats.total_blocked, 1);
        assert_eq!(stats.top_domains[0].domain, "ads.explicit.example");
        let _ = std::fs::remove_dir_all(&rt_dir);
    }

    #[test]
    fn test_block_doh_does_not_prevent_orphan_adguard_cleanup() {
        let rt_dir = std::env::temp_dir().join(format!(
            "tachyon_adguard_orphan_doh_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        std::fs::create_dir_all(&rt_dir).expect("mkdir");
        let orphan_trs = rt_dir.join(format!("{TAG_BLOCK}.trs"));
        let orphan_json = rt_dir.join(format!("{TAG_BLOCK}.json"));
        std::fs::write(&orphan_trs, b"TSRS").expect("write trs");
        std::fs::write(&orphan_json, b"{}").expect("write json");

        let mut store = RouterStoreData::default();
        store.settings.block_doh = true;
        let active_urls = collect_active_hosts_list_urls(&store);
        let has_hosts_secs = has_active_hosts_sections(&store);
        assert!(active_urls.is_empty());
        assert!(!has_hosts_secs);
        assert!(cleanup_orphan_adguard_files_in(&rt_dir));
        assert!(!orphan_trs.exists());
        assert!(!orphan_json.exists());
        let _ = std::fs::remove_dir_all(&rt_dir);
    }

    #[test]
    fn test_adguard_hosts_retry_delay_backoff_and_cap() {
        assert_eq!(adguard_hosts_retry_delay_secs(0), 0);
        assert_eq!(adguard_hosts_retry_delay_secs(1), 60);
        assert_eq!(adguard_hosts_retry_delay_secs(2), 180);
        assert_eq!(adguard_hosts_retry_delay_secs(3), 600);
        assert_eq!(adguard_hosts_retry_delay_secs(4), 1800);
        assert_eq!(adguard_hosts_retry_delay_secs(5), 3600);
        assert_eq!(adguard_hosts_retry_delay_secs(100), 3600);
    }

    #[test]
    fn test_should_trigger_hosts_update_honors_retry_deadline_before_schedule() {
        let now = 10_000;
        let last_ts = now - 60;
        let daily = Some(86_400);
        assert!(!should_trigger_hosts_update(true, daily, last_ts, now, 0));
        assert!(!should_trigger_hosts_update(
            true,
            daily,
            last_ts,
            now,
            now + 10
        ));
        assert!(should_trigger_hosts_update(
            true,
            daily,
            last_ts,
            now,
            now - 1
        ));
        assert!(should_trigger_hosts_update(true, daily, last_ts, now, now));
        assert!(!should_trigger_hosts_update(
            false,
            daily,
            last_ts,
            now,
            now - 1
        ));
    }

    #[test]
    fn test_read_hosts_list_has_failures_in_detects_partial_and_error() {
        let rt_dir = temp_rt_dir("partial-status");
        assert!(!read_hosts_list_has_failures_in(&rt_dir));

        std::fs::write(
            rt_dir.join(HOSTS_LIST_STATUS_FILE),
            r#"{"ok":true,"status":"completed","sources":[{"ok":true}]}"#,
        )
        .unwrap();
        assert!(!read_hosts_list_has_failures_in(&rt_dir));

        std::fs::write(
            rt_dir.join(HOSTS_LIST_STATUS_FILE),
            r#"{"ok":false,"status":"partial","sources":[{"ok":true},{"ok":false}]}"#,
        )
        .unwrap();
        assert!(read_hosts_list_has_failures_in(&rt_dir));

        std::fs::write(
            rt_dir.join(HOSTS_LIST_STATUS_FILE),
            r#"{"ok":true,"status":"completed","sources":[{"ok":false}]}"#,
        )
        .unwrap();
        assert!(read_hosts_list_has_failures_in(&rt_dir));

        let _ = std::fs::remove_dir_all(&rt_dir);
    }
}
