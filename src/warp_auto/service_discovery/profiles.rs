//! Service check profiles: bundled curated definitions, TRS catalog extractor, and custom profiles.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

use crate::crypto_gen::{sha256_bytes_hex, write_bytes_with_mode_if_changed};

use super::super::policy::{
    is_forbidden_hostname, is_forbidden_ip, is_obfuscated_ip_host, validate_custom_probe_url,
};
use super::super::types::read_bounded_non_symlink_text;
use super::{
    JSON_LIST_BASE_URL, MAX_CUSTOM_PROFILES_BYTES, MAX_DOMAINS_EXTRACT, MAX_JSON_RULESET_BYTES,
    MAX_RULES_SCAN, NOISE_DOMAIN_TOKENS, TIER_GENERIC_TRS, TIER_SERVICE_APP,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeKind {
    Https,
    WssUpgrade,
    MtprotoReqPq,
    TcpConnect,
}

impl ProbeKind {
    pub(crate) fn as_str(&self) -> &'static str {
        match self {
            Self::Https => "Https",
            Self::WssUpgrade => "WssUpgrade",
            Self::MtprotoReqPq => "MtprotoReqPq",
            Self::TcpConnect => "TcpConnect",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ServiceProbeTarget {
    pub check_id: String,
    pub kind: ProbeKind,
    pub url_or_host: String,
    pub port: u16,
    pub expected_codes: Vec<u16>,
    pub body_substring: &'static str,
    pub forbidden_substring: &'static str,
    pub validate_googlevideo: bool,
    pub min_bytes: usize,
    pub required: bool,
    pub requires_auth_for_full: bool,
    pub advisory: bool,
    pub estimated_bytes: usize,
    pub confidence: &'static str,
}

#[derive(Debug, Clone)]
pub struct ServiceProfileDef {
    pub service_id: String,
    pub title: String,
    pub source: &'static str,
    pub profile_version: String,
    pub profile_tier: &'static str,
    pub confidence: &'static str,
    pub auth_limitation_note: String,
    pub targets: Vec<ServiceProbeTarget>,
}

pub fn curated_service_profile(service_id: &str) -> Option<ServiceProfileDef> {
    match service_id.trim().to_ascii_lowercase().as_str() {
        "telegram" => Some(ServiceProfileDef {
            service_id: "telegram".to_string(),
            title: "Telegram".to_string(),
            source: "curated",
            profile_version: "curated-tg-v3".to_string(),
            profile_tier: TIER_SERVICE_APP,
            confidence: "high",
            auth_limitation_note: "5-DC MTProto Intermediate req_pq_multi (incl. DC5 91.108.*) + Web + Bot API HTTPS verified; calls/auth need session".to_string(),
            targets: vec![
                mtproto_target("tg_dc1_mtproto", "149.154.175.53", true),
                mtproto_target("tg_dc2_mtproto", "149.154.167.51", true),
                mtproto_target("tg_dc4_mtproto", "149.154.167.91", true),
                mtproto_target("tg_dc3_mtproto", "149.154.175.100", false),
                mtproto_target("tg_dc5_mtproto", "91.108.56.130", false),
                https_target(
                    "tg_web_https",
                    "https://web.telegram.org/",
                    vec![200, 301, 302],
                    "",
                    512,
                    true,
                    false,
                    4_096,
                ),
                https_target(
                    "tg_api_bot",
                    "https://api.telegram.org/bot0:invalid/getMe",
                    vec![401, 404],
                    "\"ok\":false",
                    20,
                    false,
                    false,
                    4_096,
                ),
            ],
        }),
        "discord" => Some(ServiceProfileDef {
            service_id: "discord".to_string(),
            title: "Discord".to_string(),
            source: "curated",
            profile_version: "curated-dc-v3".to_string(),
            profile_tier: TIER_SERVICE_APP,
            confidence: "limited_auth",
            auth_limitation_note: "REST API + WSS 101 Upgrade + Gateway op:10 Hello + CDN verified; Voice UDP requires auth session".to_string(),
            targets: vec![
                https_target(
                    "discord_rest_gateway",
                    "https://discord.com/api/v10/gateway",
                    vec![200],
                    "gateway.discord.gg",
                    20,
                    true,
                    false,
                    4_096,
                ),
                ServiceProbeTarget {
                    check_id: "discord_wss_upgrade".to_string(),
                    kind: ProbeKind::WssUpgrade,
                    url_or_host: "https://gateway.discord.gg/?v=10&encoding=json".to_string(),
                    port: 443,
                    expected_codes: vec![101],
                    body_substring: "",
                    forbidden_substring: "",
                    validate_googlevideo: false,
                    min_bytes: 0,
                    required: true,
                    requires_auth_for_full: false,
                    advisory: false,
                    estimated_bytes: 2_048,
                    confidence: "high",
                },
                https_target(
                    "discord_cdn_media",
                    "https://cdn.discordapp.com/favicon.ico",
                    vec![200, 204, 403, 404],
                    "",
                    0,
                    false,
                    true,
                    8_192,
                ),
            ],
        }),
        "youtube" => Some(ServiceProfileDef {
            service_id: "youtube".to_string(),
            title: "YouTube".to_string(),
            source: "curated",
            profile_version: "curated-yt-v3".to_string(),
            profile_tier: TIER_SERVICE_APP,
            confidence: "limited_auth",
            auth_limitation_note: "Control-plane (/robots.txt, /generate_204) & googlevideo report_mapping verified; signed videoplayback requires interactive session / PoToken (playback_unverified)".to_string(),
            targets: vec![
                https_target(
                    "youtube_robots",
                    "https://www.youtube.com/robots.txt",
                    vec![200],
                    "User-agent",
                    50,
                    true,
                    false,
                    8_192,
                ),
                https_target(
                    "youtube_innertube_204",
                    "https://youtubei.googleapis.com/generate_204",
                    vec![200, 204],
                    "",
                    0,
                    true,
                    false,
                    1_024,
                ),
                ServiceProbeTarget {
                    check_id: "googlevideo_mapping".to_string(),
                    kind: ProbeKind::Https,
                    url_or_host: "https://redirector.googlevideo.com/report_mapping".to_string(),
                    port: 443,
                    expected_codes: vec![200],
                    body_substring: "",
                    forbidden_substring: "",
                    validate_googlevideo: true,
                    min_bytes: 8,
                    required: true,
                    requires_auth_for_full: true,
                    advisory: false,
                    estimated_bytes: 8_192,
                    confidence: "limited_auth",
                },
                https_target(
                    "ytimg_thumb",
                    "https://i.ytimg.com/generate_204",
                    vec![200, 204],
                    "",
                    0,
                    false,
                    false,
                    1_024,
                ),
            ],
        }),
        "openai" => Some(ServiceProfileDef {
            service_id: "openai".to_string(),
            title: "OpenAI / ChatGPT".to_string(),
            source: "curated",
            profile_version: "curated-oai-v2".to_string(),
            profile_tier: TIER_SERVICE_APP,
            confidence: "high",
            auth_limitation_note: "Checks geo/WAF acceptance (HTTP 401/200 accepted; 403 unsupported_country fails)".to_string(),
            targets: vec![
                ServiceProbeTarget {
                    check_id: "openai_api_models".to_string(),
                    kind: ProbeKind::Https,
                    url_or_host: "https://api.openai.com/v1/models".to_string(),
                    port: 443,
                    expected_codes: vec![200, 401],
                    body_substring: "",
                    forbidden_substring: "unsupported_country",
                    validate_googlevideo: false,
                    min_bytes: 0,
                    required: true,
                    requires_auth_for_full: false,
                    advisory: false,
                    estimated_bytes: 4_096,
                    confidence: "high",
                },
                https_target(
                    "chatgpt_robots",
                    "https://chatgpt.com/robots.txt",
                    vec![200],
                    "",
                    10,
                    true,
                    false,
                    4_096,
                ),
            ],
        }),
        "github" => Some(ServiceProfileDef {
            service_id: "github".to_string(),
            title: "GitHub".to_string(),
            source: "curated",
            profile_version: "curated-gh-v1".to_string(),
            profile_tier: TIER_SERVICE_APP,
            confidence: "high",
            auth_limitation_note: String::new(),
            targets: vec![
                https_target(
                    "github_api_zen",
                    "https://api.github.com/zen",
                    vec![200],
                    "",
                    4,
                    true,
                    false,
                    2_048,
                ),
                https_target(
                    "github_robots",
                    "https://github.com/robots.txt",
                    vec![200],
                    "User-agent",
                    20,
                    false,
                    false,
                    4_096,
                ),
            ],
        }),
        "whatsapp" => Some(ServiceProfileDef {
            service_id: "whatsapp".to_string(),
            title: "WhatsApp".to_string(),
            source: "curated",
            profile_version: "curated-wa-v1".to_string(),
            profile_tier: TIER_SERVICE_APP,
            confidence: "medium",
            auth_limitation_note: "HTTPS web/link reachability verified; end-to-end call media requires registered client".to_string(),
            targets: vec![
                https_target(
                    "whatsapp_web",
                    "https://web.whatsapp.com/",
                    vec![200, 301, 302],
                    "",
                    128,
                    true,
                    false,
                    16_384,
                ),
                https_target(
                    "whatsapp_link",
                    "https://wa.me/",
                    vec![200, 301, 302],
                    "",
                    0,
                    false,
                    false,
                    4_096,
                ),
            ],
        }),
        "reddit" => Some(ServiceProfileDef {
            service_id: "reddit".to_string(),
            title: "Reddit".to_string(),
            source: "curated",
            profile_version: "curated-rd-v1".to_string(),
            profile_tier: TIER_SERVICE_APP,
            confidence: "medium",
            auth_limitation_note: "Public robots & OAuth endpoint 401 verified (rejects 403 IP blocks)".to_string(),
            targets: vec![
                https_target(
                    "reddit_robots",
                    "https://www.reddit.com/robots.txt",
                    vec![200],
                    "",
                    10,
                    true,
                    false,
                    4_096,
                ),
                https_target(
                    "reddit_oauth_me",
                    "https://oauth.reddit.com/api/v1/me",
                    vec![200, 401],
                    "",
                    0,
                    false,
                    false,
                    4_096,
                ),
            ],
        }),
        _ => None,
    }
}

fn mtproto_target(id: &str, dc_ip: &str, required: bool) -> ServiceProbeTarget {
    ServiceProbeTarget {
        check_id: id.to_string(),
        kind: ProbeKind::MtprotoReqPq,
        url_or_host: dc_ip.to_string(),
        port: 443,
        expected_codes: Vec::new(),
        body_substring: "",
        forbidden_substring: "",
        validate_googlevideo: false,
        min_bytes: 0,
        required,
        requires_auth_for_full: false,
        advisory: false,
        estimated_bytes: 128,
        confidence: "high",
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn https_target(
    id: &str,
    url: &str,
    expected_codes: Vec<u16>,
    body_substring: &'static str,
    min_bytes: usize,
    required: bool,
    advisory: bool,
    estimated_bytes: usize,
) -> ServiceProbeTarget {
    ServiceProbeTarget {
        check_id: id.to_string(),
        kind: ProbeKind::Https,
        url_or_host: url.to_string(),
        port: 443,
        expected_codes,
        body_substring,
        forbidden_substring: "",
        validate_googlevideo: false,
        min_bytes,
        required,
        requires_auth_for_full: false,
        advisory,
        estimated_bytes,
        confidence: "high",
    }
}

pub fn curated_catalog_entries() -> Vec<Value> {
    [
        "telegram", "discord", "youtube", "openai", "github", "whatsapp", "reddit",
    ]
    .into_iter()
    .filter_map(curated_service_profile)
    .map(|p| {
        json!({
            "id": p.service_id,
            "title": p.title,
            "source": p.source,
            "group": "curated",
            "tier": p.profile_tier,
            "confidence": p.confidence,
            "has_deep_probes": true,
            "advisory_note": p.auth_limitation_note,
        })
    })
    .collect()
}

pub fn is_excluded_regional_catalog_item(id: &str, group: &str) -> bool {
    let lid = id.trim().to_ascii_lowercase();
    let lgrp = group.trim().to_ascii_lowercase();
    matches!(lgrp.as_str(), "regional" | "block" | "ads" | "routing")
        || lid.starts_with("ru-")
        || lid.starts_with("russia")
        || lid.contains("_ru_")
        || lid == "antifilter"
        || lid == "reestr"
}

pub fn parse_catalog_services_json(raw: &str) -> Vec<Value> {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let mut by_id: HashMap<String, Value> = HashMap::new();
    for c in curated_catalog_entries() {
        if let Some(id) = c.get("id").and_then(Value::as_str) {
            by_id.insert(id.to_string(), c);
        }
    }
    if let Some(lists) = val.get("lists").and_then(Value::as_array) {
        for item in lists {
            let id = item
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let group = item
                .get("group")
                .and_then(Value::as_str)
                .unwrap_or("trs")
                .trim()
                .to_string();
            if id.is_empty() || is_excluded_regional_catalog_item(&id, &group) {
                continue;
            }
            if by_id.contains_key(&id) {
                continue;
            }
            let title = item
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or(&id)
                .trim()
                .to_string();
            by_id.insert(
                id.clone(),
                json!({
                    "id": id,
                    "title": title,
                    "group": group,
                    "tier": TIER_GENERIC_TRS,
                    "confidence": "limited_generic",
                    "has_deep_probes": false,
                    "advisory_note": "Extracted from TRS domain ruleset (HTTPS HEAD/GET check only; service-specific L7 semantics unverified)",
                }),
            );
        }
    }
    let mut out: Vec<Value> = by_id.into_values().collect();
    out.sort_by(|a, b| {
        let a_cur = a.get("has_deep_probes").and_then(Value::as_bool) == Some(true);
        let b_cur = b.get("has_deep_probes").and_then(Value::as_bool) == Some(true);
        b_cur.cmp(&a_cur).then_with(|| {
            a.get("id")
                .and_then(Value::as_str)
                .cmp(&b.get("id").and_then(Value::as_str))
        })
    });
    out
}

fn normalize_trs_candidate_host(raw: &str) -> Option<String> {
    let clean = raw
        .trim()
        .trim_start_matches("*.")
        .trim_start_matches('.')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if clean.is_empty()
        || !clean.contains('.')
        || clean.contains('*')
        || clean.contains(' ')
        || clean.contains('/')
        || is_forbidden_hostname(&clean)
        || is_obfuscated_ip_host(&clean)
    {
        return None;
    }
    if let Ok(ip) = clean.parse::<IpAddr>()
        && is_forbidden_ip(ip)
    {
        return None;
    }
    if NOISE_DOMAIN_TOKENS
        .iter()
        .any(|n| clean == *n || clean.ends_with(&format!(".{n}")))
    {
        return None;
    }
    let url = format!("https://{clean}/");
    validate_custom_probe_url(&url).ok()?;
    Some(clean)
}

fn parse_trs_public_ip_fallback(raw: &str) -> Option<String> {
    let clean = raw.trim();
    if let Ok(ip) = clean.parse::<IpAddr>() {
        return (!is_forbidden_ip(ip)).then(|| ip.to_string());
    }
    if let Some((ip_s, pfx_s)) = clean.split_once('/')
        && let (Ok(IpAddr::V4(v4)), Ok(pfx)) = (ip_s.parse::<IpAddr>(), pfx_s.parse::<u8>())
        && (24..=32).contains(&pfx)
    {
        let base = u32::from(v4);
        let probe_v4 = if pfx == 32 {
            v4
        } else {
            let mask = (!0u32).checked_shl(u32::from(32 - pfx)).unwrap_or(0);
            Ipv4Addr::from((base & mask) + 1)
        };
        let ip = IpAddr::V4(probe_v4);
        if !is_forbidden_ip(ip) {
            return Some(probe_v4.to_string());
        }
    }
    None
}

pub fn extract_bounded_trs_profile(service_id: &str, rules_raw: &str) -> Option<ServiceProfileDef> {
    if rules_raw.len() > MAX_JSON_RULESET_BYTES {
        return None;
    }
    let val = serde_json::from_str::<Value>(rules_raw).ok()?;
    let rules = val.get("rules").and_then(Value::as_array)?;
    let mut hosts: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut cidrs: Vec<String> = Vec::new();
    let mut seen_ip: HashSet<String> = HashSet::new();

    for rule in rules.iter().take(MAX_RULES_SCAN) {
        for field in ["domain", "domain_suffix"] {
            if let Some(arr) = rule.get(field).and_then(Value::as_array) {
                for item in arr {
                    if hosts.len() >= MAX_DOMAINS_EXTRACT {
                        break;
                    }
                    if let Some(s) = item.as_str()
                        && let Some(h) = normalize_trs_candidate_host(s)
                        && seen.insert(h.clone())
                    {
                        hosts.push(h);
                    }
                }
            }
        }
        if hosts.is_empty()
            && cidrs.len() < 8
            && let Some(arr) = rule.get("ip_cidr").and_then(Value::as_array)
        {
            for item in arr {
                if cidrs.len() >= 8 {
                    break;
                }
                if let Some(s) = item.as_str()
                    && let Some(ip_str) = parse_trs_public_ip_fallback(s)
                    && seen_ip.insert(ip_str.clone())
                {
                    cidrs.push(ip_str);
                }
            }
        }
    }

    let profile_version = format!("trs-{}", &sha256_bytes_hex(rules_raw.as_bytes())[..12]);
    if hosts.is_empty() {
        if cidrs.is_empty() {
            return None;
        }
        let targets: Vec<ServiceProbeTarget> = cidrs
            .into_iter()
            .take(2)
            .enumerate()
            .map(|(i, ip)| ServiceProbeTarget {
                check_id: format!("trs_{service_id}_ip_{i}"),
                kind: ProbeKind::TcpConnect,
                url_or_host: ip,
                port: 443,
                expected_codes: Vec::new(),
                body_substring: "",
                forbidden_substring: "",
                validate_googlevideo: false,
                min_bytes: 0,
                required: i == 0,
                requires_auth_for_full: false,
                advisory: i > 0,
                estimated_bytes: 256,
                confidence: "limited_generic",
            })
            .collect();
        return Some(ServiceProfileDef {
            service_id: service_id.to_string(),
            title: service_id.to_string(),
            source: "tachyon_lists_json",
            profile_version,
            profile_tier: TIER_GENERIC_TRS,
            confidence: "limited_generic",
            auth_limitation_note:
                "Generic TRS TCP IP-CIDR reachability only (HTTP/app-layer semantics unverified)"
                    .to_string(),
            targets,
        });
    }

    let brand_tok = service_id
        .split('_')
        .next()
        .unwrap_or(service_id)
        .to_ascii_lowercase();
    hosts.sort_by_key(|h| {
        let first_lbl = h.split('.').next().unwrap_or("");
        let lbl_cnt = h.split('.').count();
        let exact_brand_apex = if !brand_tok.is_empty() && lbl_cnt == 2 && first_lbl == brand_tok {
            0usize
        } else {
            1
        };
        let exact_match = if h.contains(service_id) { 0usize } else { 1 };
        (exact_brand_apex, exact_match, lbl_cnt, h.len())
    });
    let targets = hosts
        .into_iter()
        .take(2)
        .enumerate()
        .map(|(i, h)| ServiceProbeTarget {
            check_id: format!("trs_{service_id}_{i}"),
            kind: ProbeKind::Https,
            url_or_host: format!("https://{h}/"),
            port: 443,
            // Do not blindly treat HTTP 403 WAF/geo-blocks as generic reachability.
            expected_codes: vec![200, 204, 301, 302, 304, 307, 308],
            body_substring: "",
            forbidden_substring: "",
            validate_googlevideo: false,
            min_bytes: 0,
            required: i == 0,
            requires_auth_for_full: false,
            advisory: i > 0,
            estimated_bytes: 8_192,
            confidence: "limited_generic",
        })
        .collect();
    Some(ServiceProfileDef {
        service_id: service_id.to_string(),
        title: service_id.to_string(),
        source: "tachyon_lists_json",
        profile_version,
        profile_tier: TIER_GENERIC_TRS,
        confidence: "limited_generic",
        auth_limitation_note:
            "Generic TRS reachability check only (app-layer auth/media semantics unverified)"
                .to_string(),
        targets,
    })
}

pub(super) async fn direct_curl_fetch_bounded(
    url: &str,
    max_bytes: usize,
    timeout_secs: u64,
) -> Option<String> {
    let mut cmd = Command::new("curl");
    cmd.args([
        "-sfS",
        "--proto",
        "=https",
        "--max-redirs",
        "0",
        "--max-filesize",
        &max_bytes.to_string(),
        "--connect-timeout",
        "4",
        "--max-time",
        &timeout_secs.to_string(),
        "--",
        url,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .kill_on_drop(true);
    let mut child = cmd.spawn().ok()?;
    let stdout = child.stdout.take()?;
    let cap = max_bytes.saturating_add(1);
    let read_res = tokio::time::timeout(Duration::from_secs(timeout_secs + 1), async move {
        let mut buf = Vec::with_capacity(max_bytes.min(65_536));
        let _ = stdout.take(cap as u64).read_to_end(&mut buf).await;
        buf
    })
    .await;
    let Ok(buf) = read_res else {
        let _ = child.kill().await;
        let _ = child.wait().await;
        return None;
    };
    if buf.len() > max_bytes {
        let _ = child.kill().await;
        let _ = child.wait().await;
        return None;
    }
    let status = match tokio::time::timeout(Duration::from_secs(1), child.wait()).await {
        Ok(Ok(s)) => Some(s),
        _ => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            None
        }
    };
    if !status.is_some_and(|s| s.success()) {
        return None;
    }
    String::from_utf8(buf).ok()
}

pub(super) fn load_custom_service_profile_from_file(
    warp_auto_dir: &Path,
    clean_id: &str,
) -> Option<ServiceProfileDef> {
    let custom_path = warp_auto_dir.join("custom_profiles.json");
    let raw = read_bounded_non_symlink_text(&custom_path, MAX_CUSTOM_PROFILES_BYTES)?;
    let val = serde_json::from_str::<Value>(&raw).ok()?;
    let item = val
        .get("profiles")
        .and_then(|p| p.get(clean_id))
        .or_else(|| val.get(clean_id))?;
    let raw_urls = item.get("urls").and_then(Value::as_array)?;
    let mut targets = Vec::new();
    for (idx, u) in raw_urls.iter().take(4).enumerate() {
        if let Some(url_s) = u.as_str()
            && let Ok(valid) = validate_custom_probe_url(url_s)
        {
            targets.push(https_target(
                &format!("custom_{clean_id}_{idx}"),
                &valid,
                vec![200, 204, 301, 302],
                "",
                0,
                idx == 0,
                idx > 0,
                16_384,
            ));
        }
    }
    if targets.is_empty() {
        return None;
    }
    let raw_title = item
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or(clean_id);
    let title_clean: String = raw_title
        .chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect();
    let title = if title_clean.trim().is_empty() {
        clean_id.to_string()
    } else {
        title_clean.trim().to_string()
    };
    Some(ServiceProfileDef {
        service_id: clean_id.to_string(),
        title,
        source: "custom_profiles_file",
        profile_version: format!("customfile-{}", &sha256_bytes_hex(raw.as_bytes())[..10]),
        profile_tier: TIER_SERVICE_APP,
        confidence: "medium",
        auth_limitation_note: "User-defined custom profile".to_string(),
        targets,
    })
}

pub async fn resolve_service_profile_with_context(
    data_dir: &Path,
    extra_rulesets_dir: Option<&Path>,
    service_id: &str,
    custom_url: &str,
) -> Option<ServiceProfileDef> {
    let clean = service_id.trim().to_ascii_lowercase();
    if clean == "custom" {
        if let Ok(valid) = validate_custom_probe_url(custom_url) {
            return Some(ServiceProfileDef {
                service_id: "custom".to_string(),
                title: "Custom URL".to_string(),
                source: "custom",
                profile_version: format!("custom-{}", &sha256_bytes_hex(valid.as_bytes())[..10]),
                profile_tier: TIER_SERVICE_APP,
                confidence: "high",
                auth_limitation_note: String::new(),
                targets: vec![https_target(
                    "custom_url",
                    &valid,
                    vec![200, 204],
                    "",
                    0,
                    true,
                    false,
                    16_384,
                )],
            });
        }
        return None;
    }
    let wa_dir = super::super::types::warp_auto_dir_from_data_dir(data_dir);
    if let Some(custom_prof) = load_custom_service_profile_from_file(&wa_dir, &clean) {
        return Some(custom_prof);
    }
    if let Some(curated) = curated_service_profile(&clean) {
        return Some(curated);
    }
    let safe_id = super::super::types::sanitize_source_id(&clean);
    if safe_id != clean || clean.is_empty() {
        return None;
    }

    let mut candidate_dirs = Vec::new();
    if let Some(rdir) = extra_rulesets_dir {
        candidate_dirs.push(rdir.to_path_buf());
    }
    candidate_dirs.push(data_dir.join("rulesets"));
    let tmpfs_trs_dir = super::runtime_trs_json_dir();
    if let Some(ref cache_dir) = tmpfs_trs_dir {
        candidate_dirs.push(cache_dir.clone());
    }

    let mut local_fallback: Option<ServiceProfileDef> = None;
    for dir in candidate_dirs {
        let p = dir.join(format!("{safe_id}.json"));
        if let Some(raw) = read_bounded_non_symlink_text(&p, MAX_JSON_RULESET_BYTES)
            && let Some(prof) = extract_bounded_trs_profile(&clean, &raw)
        {
            local_fallback = Some(prof);
            break;
        }
    }
    if let Some(prof) = local_fallback {
        return Some(prof);
    }

    let url = format!("{JSON_LIST_BASE_URL}/{clean}.json");
    if let Some(raw) = direct_curl_fetch_bounded(&url, MAX_JSON_RULESET_BYTES, 6).await
        && let Some(p) = extract_bounded_trs_profile(&clean, &raw)
    {
        if let Some(ref cache_dir) = tmpfs_trs_dir {
            let _ = std::fs::create_dir_all(cache_dir);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(cache_dir, std::fs::Permissions::from_mode(0o700));
            }
            let target = cache_dir.join(format!("{safe_id}.json"));
            let is_sym =
                std::fs::symlink_metadata(&target).is_ok_and(|m| m.file_type().is_symlink());
            if !is_sym {
                let _ = write_bytes_with_mode_if_changed(&target, raw.as_bytes(), 0o600);
            }
        }
        return Some(p);
    }
    None
}
