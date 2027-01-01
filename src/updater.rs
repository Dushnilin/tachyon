use crate::store::JsonMapExt;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::AsyncReadExt;
use tokio::process::Command;

use crate::core_mgr::CoreManager;
use crate::crypto_gen;
use crate::snapshots;
use crate::store;

fn action_dir() -> PathBuf {
    store::runtime_state_dir().join("component-actions")
}

fn check_cache_dir() -> PathBuf {
    store::runtime_state_dir().join("component-update-checks")
}

fn releases_cache_dir() -> PathBuf {
    store::runtime_state_dir().join("releases-cache")
}

fn list_status_path() -> PathBuf {
    store::runtime_state_dir().join("list-update-status.json")
}

fn list_validators_path() -> PathBuf {
    store::runtime_state_dir().join("list-update-validators.json")
}
const TACHYON_CORE_REPO: &str = "Dushnilin/tachyon-core";
const TACHYON_LISTS_REPO: &str = "Dushnilin/tachyon-lists";
const RELEASES_CACHE_TTL_SECS: i64 = 60;
const STALE_JOB_SECS: i64 = 300;

static AUTO_UPDATE_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static SCHEDULED_CORE_RESTART_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static LAST_SCHEDULED_CORE_RESTART_AT: store::PortableAtomicU64 = store::PortableAtomicU64::new(0);
static LIST_UPDATE_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static LAST_CORE_CHECK_FAIL_AT: store::PortableAtomicU64 = store::PortableAtomicU64::new(0);
static LAST_TACHYON_CHECK_FAIL_AT: store::PortableAtomicU64 = store::PortableAtomicU64::new(0);
const CHECK_FAIL_BACKOFF_SECS: u64 = 30 * 60;

// A failed replacement interrupts DNS because the core is stopped before the swap.
// Keep the cooldown in memory so a full filesystem cannot prevent recording it.
const CORE_SPACE_BACKOFF: Duration = Duration::from_secs(6 * 60 * 60);
static CORE_SPACE_FAILURE: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);

fn core_auto_install_allowed(failure: Option<Instant>, now: Instant) -> bool {
    failure.is_none_or(|at| now.saturating_duration_since(at) >= CORE_SPACE_BACKOFF)
}

pub fn resolve_known_component(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "tachyon" | "luci-app-tachyon" => Some("tachyon"),
        "tachyon-core" | "tachyon_core" | "tachyoncore" | "sing-box" | "sing_box" | "singbox"
        | "core" => Some("sing_box"),
        "lists" | "rulesets" | "tachyon-lists" | "tachyon_lists" => Some("lists"),
        "subscriptions" | "subs" => Some("subscriptions"),
        _ => None,
    }
}

pub fn canonical_component(raw: &str) -> &'static str {
    resolve_known_component(raw).unwrap_or("sing_box")
}

pub fn public_component_name(comp: &str) -> &'static str {
    match canonical_component(comp) {
        "sing_box" => "tachyon-core",
        other => other,
    }
}

pub fn component_display_name(comp: &str) -> &'static str {
    match canonical_component(comp) {
        "tachyon" => "Tachyon",
        "lists" => "Списки и наборы правил",
        "subscriptions" => "Подписки",
        _ => "Tachyon Core",
    }
}

pub fn tachyon_release_repo() -> String {
    std::env::var("TACHYON_RELEASE_REPO")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Dushnilin/tachyon".to_string())
}

pub fn component_repo(comp: &str) -> String {
    match canonical_component(comp) {
        "tachyon" => tachyon_release_repo(),
        "lists" => TACHYON_LISTS_REPO.to_string(),
        _ => TACHYON_CORE_REPO.to_string(),
    }
}

fn sanitize_job_id(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(80)
        .collect()
}

pub fn split_version_parts(raw: &str) -> (Vec<u64>, Option<&str>) {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let trimmed = trimmed.split('+').next().unwrap_or(trimmed);
    let (core_part, pre) = match trimmed.split_once('-') {
        Some((left, right)) => {
            let r = right.trim();
            (left, if r.is_empty() { None } else { Some(r) })
        }
        None => (trimmed, None),
    };
    let nums = core_part
        .split('.')
        .filter_map(|seg| {
            let digits: String = seg.chars().take_while(|c| c.is_ascii_digit()).collect();
            if digits.is_empty() {
                None
            } else {
                digits.parse::<u64>().ok()
            }
        })
        .collect::<Vec<_>>();
    (nums, pre)
}

pub fn is_tachyon_v2_or_newer(tag: &str) -> bool {
    let (nums, _) = split_version_parts(tag);
    nums.first().copied().unwrap_or(0) >= 2
}

fn compare_prerelease_segment(a: &str, b: &str) -> std::cmp::Ordering {
    match (a.parse::<u64>(), b.parse::<u64>()) {
        (Ok(na), Ok(nb)) => na.cmp(&nb),
        (Ok(_), Err(_)) => std::cmp::Ordering::Less,
        (Err(_), Ok(_)) => std::cmp::Ordering::Greater,
        (Err(_), Err(_)) => a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()),
    }
}

fn compare_prerelease(a: &str, b: &str) -> std::cmp::Ordering {
    let mut segs_a = a.split(['.', '-']).filter(|s| !s.is_empty());
    let mut segs_b = b.split(['.', '-']).filter(|s| !s.is_empty());
    loop {
        match (segs_a.next(), segs_b.next()) {
            (Some(sa), Some(sb)) => {
                let ord = compare_prerelease_segment(sa, sb);
                if ord != std::cmp::Ordering::Equal {
                    return ord;
                }
            }
            (Some(_), None) => return std::cmp::Ordering::Greater,
            (None, Some(_)) => return std::cmp::Ordering::Less,
            (None, None) => return std::cmp::Ordering::Equal,
        }
    }
}

pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let (va, pre_a) = split_version_parts(a);
    let (vb, pre_b) = split_version_parts(b);
    let max_len = va.len().max(vb.len()).max(3);
    for i in 0..max_len {
        let x = *va.get(i).unwrap_or(&0);
        let y = *vb.get(i).unwrap_or(&0);
        if x != y {
            return x.cmp(&y);
        }
    }
    match (pre_a, pre_b) {
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (Some(pa), Some(pb)) => compare_prerelease(pa, pb),
        (None, None) => std::cmp::Ordering::Equal,
    }
}

pub fn classify_version_status(current: &str, latest: &str) -> &'static str {
    if latest.trim().is_empty() || current.trim().is_empty() {
        return "";
    }
    match compare_versions(current, latest) {
        std::cmp::Ordering::Less => "outdated",
        std::cmp::Ordering::Greater => "dev",
        std::cmp::Ordering::Equal => "latest",
    }
}

pub fn is_update_available_status(status: &str) -> bool {
    matches!(status, "outdated" | "outdated_same_release")
}

pub(crate) fn sort_release_items_desc(items: &mut Vec<Value>) {
    items.sort_by(|a, b| {
        let va = release_tag_str(a).trim_start_matches(['v', 'V']);
        let vb = release_tag_str(b).trim_start_matches(['v', 'V']);
        compare_versions(vb, va)
    });
    let mut seen = HashSet::new();
    items.retain(|item| {
        let tag = release_tag_str(item);
        if tag.is_empty() {
            return false;
        }
        seen.insert(tag.to_ascii_lowercase())
    });
}

pub fn is_valid_commit_sha(raw: &str) -> bool {
    let trimmed = raw.trim();
    (7..=40).contains(&trimmed.len()) && trimmed.bytes().all(|b| b.is_ascii_hexdigit())
}

fn short_sha(sha: &str) -> &str {
    let trimmed = sha.trim();
    trimmed
        .char_indices()
        .nth(8)
        .map_or(trimmed, |(idx, _)| &trimmed[..idx])
}

fn short_sha_7(sha: &str) -> &str {
    let trimmed = sha.trim();
    trimmed
        .char_indices()
        .nth(7)
        .map_or(trimmed, |(idx, _)| &trimmed[..idx])
}

fn clean_github_repo(repo: &str) -> &str {
    repo.trim()
        .trim_start_matches("https://github.com/")
        .trim_start_matches("http://github.com/")
        .trim_end_matches('/')
}

pub fn build_github_compare_url(repo: &str, base_sha: &str, head_sha: &str) -> String {
    let clean_repo = clean_github_repo(repo);
    if clean_repo.is_empty()
        || !clean_repo.contains('/')
        || clean_repo.contains("..")
        || !is_valid_commit_sha(base_sha)
        || !is_valid_commit_sha(head_sha)
    {
        return String::new();
    }
    let b = short_sha_7(base_sha).to_ascii_lowercase();
    let h = short_sha_7(head_sha).to_ascii_lowercase();
    if b.is_empty() || h.is_empty() || b == h {
        return String::new();
    }
    format!("https://github.com/{clean_repo}/compare/{b}...{h}")
}

fn truncate_chars(raw: &str, max_chars: usize) -> String {
    let mut chars = raw.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}...", collected.trim_end())
    } else {
        collected
    }
}

pub fn parse_github_compare_payload(
    raw: &[u8],
    repo: &str,
    base_sha: &str,
    head_sha: &str,
) -> Option<Value> {
    let val = serde_json::from_slice::<Value>(raw).ok()?;
    let obj = val.as_object()?;
    let clean_repo = clean_github_repo(repo);
    let fallback_url = build_github_compare_url(repo, base_sha, head_sha);
    let compare_url = obj
        .get("html_url")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|u| u.starts_with("https://github.com/"))
        .map(str::to_string)
        .unwrap_or(fallback_url);
    let status_str = obj
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let mut commits = Vec::new();
    if let Some(arr) = obj.get("commits").and_then(Value::as_array) {
        for c in arr.iter().rev().take(25) {
            let full_sha = c.get("sha").and_then(Value::as_str).unwrap_or("").trim();
            if full_sha.is_empty() {
                continue;
            }
            let message = c
                .pointer("/commit/message")
                .and_then(Value::as_str)
                .unwrap_or("")
                .lines()
                .next()
                .unwrap_or("")
                .trim();
            let message = truncate_chars(message, 180);
            let date = c
                .pointer("/commit/author/date")
                .or_else(|| c.pointer("/commit/committer/date"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let url = c
                .get("html_url")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|u| u.starts_with("https://github.com/"))
                .map(str::to_string)
                .unwrap_or_else(|| {
                    if clean_repo.is_empty() {
                        String::new()
                    } else {
                        format!("https://github.com/{clean_repo}/commit/{full_sha}")
                    }
                });
            commits.push(json!({
                "sha": short_sha_7(full_sha),
                "message": message,
                "date": date,
                "url": url,
            }));
        }
    }
    let total_commits = obj
        .get("total_commits")
        .or_else(|| obj.get("ahead_by"))
        .and_then(Value::as_u64)
        .unwrap_or(commits.len() as u64);
    Some(json!({
        "ok": true,
        "compare_url": compare_url,
        "status": status_str,
        "total_commits": total_commits,
        "commits": commits,
    }))
}

pub async fn compare_component_commits(
    core: &Arc<CoreManager>,
    component: &str,
    base_sha: &str,
    head_sha: &str,
) -> Value {
    let canon = canonical_component(component);
    let repo = component_repo(canon);
    let base = base_sha.trim();
    let head = head_sha.trim();
    if !is_valid_commit_sha(base) || !is_valid_commit_sha(head) {
        return json!({
            "ok": false,
            "error": "invalid commit sha",
            "compare_url": "",
            "total_commits": 0,
            "commits": [],
        });
    }
    let compare_url = build_github_compare_url(&repo, base, head);
    if compare_url.is_empty() {
        return json!({
            "ok": true,
            "compare_url": "",
            "total_commits": 0,
            "commits": [],
        });
    }
    let proxy = resolve_component_proxy(core).await;
    let url = format!("https://api.github.com/repos/{repo}/compare/{base}...{head}");
    match fetch_github_no_cache(core, &url, 6, proxy.as_deref(), true).await {
        Ok(bytes) => {
            if let Some(parsed) = parse_github_compare_payload(&bytes, &repo, base, head) {
                parsed
            } else {
                json!({
                    "ok": false,
                    "compare_url": compare_url,
                    "total_commits": 0,
                    "commits": [],
                    "error": "invalid compare response",
                })
            }
        }
        Err(e) => json!({
            "ok": false,
            "compare_url": compare_url,
            "total_commits": 0,
            "commits": [],
            "error": e.to_string(),
        }),
    }
}

#[cfg(test)]
mod bug002_updater_tests {
    use super::short_sha;

    #[test]
    fn test_short_sha_multibyte_utf8_no_panic() {
        assert_eq!(short_sha("aaaaaaaю"), "aaaaaaaю");
        assert_eq!(short_sha("ю".repeat(10).as_str()), "ю".repeat(8));
        assert_eq!(short_sha("abcdef0123456789"), "abcdef01");
    }
}

fn attach_build_metadata(
    payload: &mut Value,
    current_sha: &str,
    latest_sha: &str,
    current_build: &str,
    latest_build: &str,
) {
    let Some(map) = payload.as_object_mut() else {
        return;
    };
    if !current_sha.trim().is_empty() {
        map.set_val("current_sha", json!(current_sha.trim()));
    }
    if !latest_sha.trim().is_empty() {
        map.set_val("latest_sha", json!(latest_sha.trim()));
    }
    if !current_build.trim().is_empty() {
        map.set_val("current_build", json!(current_build.trim()));
    }
    if !latest_build.trim().is_empty() {
        map.set_val("latest_build", json!(latest_build.trim()));
    }
}

fn format_installed_release_msg(
    disp: &str,
    current: &str,
    display_ver: &str,
    local_sha: &str,
    remote_sha: &str,
) -> String {
    if compare_versions(current, display_ver) == std::cmp::Ordering::Equal {
        if !local_sha.is_empty()
            && !remote_sha.is_empty()
            && !short_sha(local_sha).eq_ignore_ascii_case(short_sha(remote_sha))
        {
            format!(
                "{disp} успешно обновлён до новой сборки {display_ver} ({} -> {})",
                short_sha(local_sha),
                short_sha(remote_sha)
            )
        } else {
            format!("{disp} успешно обновлён до новой сборки {display_ver}")
        }
    } else {
        format!("{disp} успешно обновлён: {current} -> {display_ver}")
    }
}

fn clean_sha_token(tok: &str) -> &str {
    tok.trim_matches(|c: char| matches!(c, '`' | '\'' | '"' | ',' | '.' | ';' | ')' | '('))
}

pub fn extract_release_commit_sha(rel: &Value) -> String {
    if let Some(tc) = rel.get("target_commitish").and_then(Value::as_str)
        && is_valid_commit_sha(tc)
    {
        return tc.trim().to_ascii_lowercase();
    }

    let body = rel.get("body").and_then(Value::as_str).unwrap_or("");
    if body.is_empty() {
        return String::new();
    }

    // Pass 1: trailer / standalone metadata line ("Commit: <sha>" or "SHA: <sha>") — pick last match.
    let mut trailer_match: Option<String> = None;
    for raw_line in body.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        let after_prefix = if lower.starts_with("commit:") || lower.starts_with("commit ") {
            trimmed.get(7..).map(str::trim)
        } else if lower.starts_with("sha:") || lower.starts_with("sha ") {
            trimmed.get(4..).map(str::trim)
        } else {
            None
        };
        if let Some(rest) = after_prefix
            && let Some(first_tok) = rest.split_whitespace().next()
        {
            let clean = clean_sha_token(first_tok);
            if is_valid_commit_sha(clean) {
                trailer_match = Some(clean.to_ascii_lowercase());
            }
        }
    }
    if let Some(found) = trailer_match {
        return found;
    }

    // Pass 2: "/commit/<hex>" URL fallback — pick last valid match.
    let mut url_match: Option<String> = None;
    let mut cursor = body;
    while let Some(pos) = cursor.find("/commit/") {
        let after = &cursor[pos + "/commit/".len()..];
        let hex: String = after
            .chars()
            .take(40)
            .take_while(|c| c.is_ascii_hexdigit())
            .collect();
        if is_valid_commit_sha(&hex) {
            url_match = Some(hex.to_ascii_lowercase());
        }
        cursor = after;
    }
    url_match.unwrap_or_default()
}

pub fn compute_release_build_fingerprint_for_edition(
    rel: &Value,
    arch_keywords: &[&str],
    prefer_ext: &str,
    remote_sha: &str,
    edition: &str,
) -> String {
    if is_valid_commit_sha(remote_sha) {
        return format!("sha:{}", remote_sha.trim().to_ascii_lowercase());
    }

    let published = rel
        .get("published_at")
        .or_else(|| rel.get("created_at"))
        .or_else(|| rel.get("published"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();

    let assets = rel
        .get("assets")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);

    let selected_asset = if crate::platform::is_entware() {
        select_entware_tachyon_asset_for_edition(assets, arch_keywords, edition)
            .or_else(|| select_entware_core_asset_for_edition(assets, arch_keywords, edition))
    } else {
        select_openwrt_package_asset_for_edition(assets, arch_keywords, prefer_ext, edition)
    };
    if let Some((asset_name, _)) = selected_asset
        && let Some(asset) = assets
            .iter()
            .find(|a| a.get("name").and_then(Value::as_str) == Some(asset_name.as_str()))
    {
        if let Some(hex_digest) = asset
            .get("digest")
            .and_then(Value::as_str)
            .and_then(|d| d.trim().strip_prefix("sha256:"))
            .map(str::trim)
            .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return format!("digest:{}", hex_digest.to_ascii_lowercase());
        }

        let mut parts: Vec<String> = Vec::new();
        if !published.is_empty() {
            parts.push(published.to_string());
        }
        let updated = asset
            .get("updated_at")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if !updated.is_empty() {
            parts.push(updated.to_string());
        }
        if let Some(size) = asset.get("size").and_then(Value::as_u64)
            && size > 0
        {
            parts.push(size.to_string());
        }
        if !parts.is_empty() {
            return format!("build:{}", parts.join("|"));
        }
    }

    if !published.is_empty() {
        return format!("build:{published}");
    }
    String::new()
}

#[allow(dead_code)]
pub fn compute_release_build_fingerprint(
    rel: &Value,
    arch_keywords: &[&str],
    prefer_ext: &str,
    remote_sha: &str,
) -> String {
    compute_release_build_fingerprint_for_edition(
        rel,
        arch_keywords,
        prefer_ext,
        remote_sha,
        "full",
    )
}

pub fn same_release_build_differs(
    local_sha: &str,
    remote_sha: &str,
    local_fp: &str,
    remote_fp: &str,
) -> bool {
    fn compare_sha(left: &str, right: &str) -> Option<bool> {
        let (a, b) = (left.trim(), right.trim());
        if !is_valid_commit_sha(a) || !is_valid_commit_sha(b) {
            return None;
        }
        let len = a.len().min(b.len());
        Some(!a[..len].eq_ignore_ascii_case(&b[..len]))
    }
    if let Some(differs) = compare_sha(local_sha, remote_sha) {
        return differs;
    }

    let l_fp = local_fp.trim();
    let r_fp = remote_fp.trim();
    // A missing tag SHA can turn a sha: identity into build: metadata.
    // Different sources alone are not evidence of a same-version rebuild.
    match (l_fp.split_once(':'), r_fp.split_once(':')) {
        (Some(("sha", a)), Some(("sha", b))) => compare_sha(a, b).unwrap_or(false),
        (Some((kind, a)), Some((other, b))) => {
            kind == other && !a.is_empty() && !b.is_empty() && a != b
        }
        (None, None) => !l_fp.is_empty() && !r_fp.is_empty() && l_fp != r_fp,
        _ => false,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct InstalledBuildEntry {
    version: String,
    sha: String,
    fingerprint: String,
    asset_sha256: String,
    bin_sha256: String,
}

fn normalize_sha256_hex(raw: &str) -> Option<String> {
    let s = raw.trim().to_ascii_lowercase();
    if s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(s)
    } else {
        None
    }
}

fn build_state_path(data_dir: &Path) -> PathBuf {
    data_dir.join("build-state.json")
}

fn read_installed_build_entry_full(
    data_dir: &Path,
    canon: &str,
    current_version: &str,
) -> InstalledBuildEntry {
    let cur = current_version.trim();
    if cur.is_empty() {
        return InstalledBuildEntry::default();
    }
    let path = build_state_path(data_dir);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return InstalledBuildEntry::default();
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return InstalledBuildEntry::default();
    };
    let Some(entry) = val.get(canon).and_then(Value::as_object) else {
        return InstalledBuildEntry::default();
    };
    let rec_ver = entry.get("version").and_then(Value::as_str).unwrap_or("");
    if rec_ver.trim().is_empty() || compare_versions(rec_ver, cur) != std::cmp::Ordering::Equal {
        return InstalledBuildEntry::default();
    }
    let sha = entry
        .get("sha")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| is_valid_commit_sha(s))
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let fingerprint = entry
        .get("fingerprint")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let asset_sha256 = entry
        .get("asset_sha256")
        .and_then(Value::as_str)
        .and_then(normalize_sha256_hex)
        .unwrap_or_default();
    let bin_sha256 = entry
        .get("bin_sha256")
        .and_then(Value::as_str)
        .and_then(normalize_sha256_hex)
        .unwrap_or_default();
    InstalledBuildEntry {
        version: rec_ver.trim().to_string(),
        sha,
        fingerprint,
        asset_sha256,
        bin_sha256,
    }
}

#[cfg(test)]
fn read_installed_build_entry(
    data_dir: &Path,
    canon: &str,
    current_version: &str,
) -> (String, String) {
    let e = read_installed_build_entry_full(data_dir, canon, current_version);
    (e.sha, e.fingerprint)
}

fn write_installed_build_entry_with_hashes(
    data_dir: &Path,
    canon: &str,
    version: &str,
    sha: &str,
    fingerprint: &str,
    asset_sha256: &str,
    bin_sha256: &str,
) {
    let ver = version.trim();
    let clean_sha = sha.trim().to_ascii_lowercase();
    let clean_fp = fingerprint.trim();
    let clean_asset_sha = normalize_sha256_hex(asset_sha256).unwrap_or_default();
    let clean_bin_sha = normalize_sha256_hex(bin_sha256).unwrap_or_default();
    if ver.is_empty()
        || (clean_sha.is_empty()
            && clean_fp.is_empty()
            && clean_asset_sha.is_empty()
            && clean_bin_sha.is_empty())
    {
        return;
    }
    let path = build_state_path(data_dir);
    let mut root_map = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Map<String, Value>>(&s).ok())
        .unwrap_or_default();
    let mut entry = serde_json::Map::new();
    entry.set_val("version", json!(ver));
    if is_valid_commit_sha(&clean_sha) {
        entry.set_val("sha", json!(clean_sha));
    }
    if !clean_fp.is_empty() {
        entry.set_val("fingerprint", json!(clean_fp));
    }
    if !clean_asset_sha.is_empty() {
        entry.set_val("asset_sha256", json!(clean_asset_sha));
    }
    if !clean_bin_sha.is_empty() {
        entry.set_val("bin_sha256", json!(clean_bin_sha));
    }
    root_map.insert(canon.to_string(), Value::Object(entry));
    if let Ok(serialized) = serde_json::to_string_pretty(&Value::Object(root_map)) {
        let _ = crypto_gen::write_file_if_changed(&path, serialized.as_bytes());
    }
}

#[cfg(test)]
fn write_installed_build_entry(
    data_dir: &Path,
    canon: &str,
    version: &str,
    sha: &str,
    fingerprint: &str,
) {
    write_installed_build_entry_with_hashes(data_dir, canon, version, sha, fingerprint, "", "");
}

fn resolve_local_build_identity(
    core: &Arc<CoreManager>,
    canon: &str,
    current_version: &str,
) -> (String, String) {
    if canon == "tachyon" && is_valid_commit_sha(store::TACHYON_COMMIT_SHA) {
        let compiled_sha = store::TACHYON_COMMIT_SHA.trim().to_ascii_lowercase();
        let compiled_fp = format!("sha:{compiled_sha}");
        return (compiled_sha, compiled_fp);
    }
    let data_dir = snapshots::data_dir_for_state(&core.state);
    let e = read_installed_build_entry_full(&data_dir, canon, current_version);
    (e.sha, e.fingerprint)
}

async fn fetch_github_tag_commit_sha(
    core: &Arc<CoreManager>,
    repo: &str,
    tag: &str,
    proxy: Option<&str>,
) -> String {
    let clean_tag = tag.trim();
    if repo.trim().is_empty() || clean_tag.is_empty() {
        return String::new();
    }
    let url = format!("https://api.github.com/repos/{repo}/commits/{clean_tag}");
    if let Ok(bytes) = core
        .curl_fetch_with_doh_fallback(&url, false, 8, proxy)
        .await
        && let Ok(val) = serde_json::from_slice::<Value>(&bytes)
        && let Some(sha) = val.get("sha").and_then(Value::as_str)
        && is_valid_commit_sha(sha)
    {
        return sha.trim().to_ascii_lowercase();
    }
    String::new()
}

async fn resolve_remote_build_identity_for_edition(
    core: &Arc<CoreManager>,
    repo: &str,
    tag: &str,
    rel: &Value,
    proxy: Option<&str>,
    edition: &str,
) -> (String, String) {
    let mut remote_sha = extract_release_commit_sha(rel);
    if remote_sha.is_empty() && !tag.trim().is_empty() {
        remote_sha = fetch_github_tag_commit_sha(core, repo, tag, proxy).await;
    }
    let remote_fp = compute_release_build_fingerprint_for_edition(
        rel,
        &detect_arch_keywords(),
        preferred_openwrt_pkg_ext(),
        &remote_sha,
        edition,
    );
    (remote_sha, remote_fp)
}

async fn resolve_target_edition_for_component(core: &Arc<CoreManager>, canon: &str) -> String {
    let d = core.state.data.read().await;
    match canon {
        "tachyon" => {
            let pref = d.settings.preferred_edition.trim();
            if pref.is_empty() {
                store::TACHYON_EDITION.to_string()
            } else {
                normalize_edition(pref).to_string()
            }
        }
        "sing_box" => {
            let pref = d.settings.preferred_core_edition.trim();
            if !pref.is_empty() {
                normalize_edition(pref).to_string()
            } else {
                drop(d);
                core.detect_core_edition().await
            }
        }
        _ => "full".to_string(),
    }
}

async fn resolve_installed_edition_for_component(core: &Arc<CoreManager>, canon: &str) -> String {
    match canon {
        "tachyon" => store::TACHYON_EDITION.to_string(),
        "sing_box" => core.detect_core_edition().await,
        _ => "full".to_string(),
    }
}

/// Parse Entware `/opt/bin/opkg print-architecture` output and pick the highest-priority
/// non-generic architecture token (e.g. `mipsel-3.4`, `aarch64-3.10`, `armv7sf-3.2`, `x64-3.2`).
pub fn parse_entware_opkg_arch(raw: &str) -> Option<String> {
    let mut best: Option<(u32, String)> = None;
    for line in raw.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 && parts[0] == "arch" {
            let arch = parts[1].trim();
            if arch.is_empty()
                || arch.eq_ignore_ascii_case("all")
                || arch.eq_ignore_ascii_case("noarch")
            {
                continue;
            }
            let prio = parts
                .get(2)
                .and_then(|p| p.parse::<u32>().ok())
                .unwrap_or(1);
            if best.as_ref().is_none_or(|(bp, _)| prio >= *bp) {
                best = Some((prio, arch.to_string()));
            }
        }
    }
    best.map(|(_, a)| a)
}

pub fn cpuinfo_lacks_arm_vfp(cpuinfo: &str) -> bool {
    let mut saw_features = false;
    for line in cpuinfo.lines() {
        let Some((key, val)) = line.trim().split_once(':') else {
            continue;
        };
        if key.trim().eq_ignore_ascii_case("features") {
            saw_features = true;
            for tok in val.split_whitespace() {
                let f = tok.to_ascii_lowercase();
                if f == "vfp" || f == "neon" || f == "vfpd32" || f.starts_with("vfpv") {
                    return false;
                }
            }
        }
    }
    saw_features
}

pub fn detect_arch_keywords() -> Vec<&'static str> {
    let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").ok();
    if crate::platform::is_entware() {
        let mut ent_raw = String::new();
        let opkg_path = crate::platform::paths().bin_dir.join("opkg");
        let opkg_candidates = [opkg_path.as_path(), Path::new("/opt/bin/opkg")];
        for opkg_bin in opkg_candidates {
            if opkg_bin.is_file()
                && let Ok(out) = std::process::Command::new(opkg_bin)
                    .arg("print-architecture")
                    .output()
                && out.status.success()
            {
                let text = String::from_utf8_lossy(&out.stdout);
                if let Some(arch) = parse_entware_opkg_arch(&text) {
                    ent_raw.push_str(&arch);
                    ent_raw.push('\n');
                    break;
                }
            }
        }
        let entware_release_path = crate::platform::paths().root.join("etc/entware_release");
        for rel_path in [
            entware_release_path.as_path(),
            Path::new("/opt/etc/entware_release"),
        ] {
            if let Ok(rel) = std::fs::read_to_string(rel_path) {
                ent_raw.push_str(&rel);
                ent_raw.push('\n');
                break;
            }
        }
        if !ent_raw.trim().is_empty() {
            return map_arch_str_to_keywords_with_cpuinfo(&ent_raw, cpuinfo.as_deref());
        }
    }

    let mut raw = String::new();
    if let Ok(rel) = std::fs::read_to_string("/etc/openwrt_release") {
        raw.push_str(&rel);
        raw.push('\n');
    }
    if let Ok(ent_rel) = std::fs::read_to_string("/opt/etc/entware_release") {
        raw.push_str(&ent_rel);
        raw.push('\n');
    }
    if let Ok(os_rel) = std::fs::read_to_string("/etc/os-release") {
        raw.push_str(&os_rel);
        raw.push('\n');
    }
    raw.push_str(std::env::consts::ARCH);
    map_arch_str_to_keywords_with_cpuinfo(&raw, cpuinfo.as_deref())
}

#[cfg(test)]
pub fn map_arch_str_to_keywords(raw: &str) -> Vec<&'static str> {
    map_arch_str_to_keywords_with_cpuinfo(raw, None)
}

pub fn map_arch_str_to_keywords_with_cpuinfo(
    raw: &str,
    cpuinfo: Option<&str>,
) -> Vec<&'static str> {
    let lower = raw.to_ascii_lowercase();
    let has_entware_x64 = lower.contains("x64-")
        || lower.contains("x64_")
        || lower == "x64"
        || lower
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|tok| tok == "x64");
    if lower.contains("aarch64") || lower.contains("arm64") {
        vec!["aarch64", "arm64"]
    } else if lower.contains("x86_64") || lower.contains("amd64") || has_entware_x64 {
        vec!["x86_64", "amd64", "linux-amd64"]
    } else if lower.contains("riscv64") {
        vec!["riscv64"]
    } else if lower.contains("mips64el") {
        vec!["mips64el", "mipsel"]
    } else if lower.contains("mips64") {
        vec!["mips64", "mips"]
    } else if lower.contains("mipsel") {
        vec!["mipsel"]
    } else if lower.contains("mips") {
        vec!["mips"]
    } else if lower.contains("armv7") || lower.contains("arm_cortex") {
        if cpuinfo.is_some_and(cpuinfo_lacks_arm_vfp) {
            vec!["armv6", "armel", "arm"]
        } else {
            vec!["armv7", "armv7l", "armv6", "arm"]
        }
    } else if lower.contains("arm") {
        vec!["armv6", "armel", "arm"]
    } else if lower.contains("i386")
        || lower.contains("i586")
        || lower.contains("i686")
        || lower.contains("386")
        || lower.contains("x86")
    {
        vec!["i386_pentium4", "i686", "386", "i386", "x86"]
    } else {
        vec![std::env::consts::ARCH]
    }
}

fn is_32bit_x86_keywords(arch_keywords: &[&str]) -> bool {
    arch_keywords.iter().any(|k| {
        matches!(
            *k,
            "i386_pentium4" | "386" | "i386" | "i586" | "i686" | "x86"
        )
    }) && !arch_keywords
        .iter()
        .any(|k| matches!(*k, "x86_64" | "amd64" | "linux-amd64"))
}

fn is_excluded_base_asset(lower: &str, is_32bit_x86_target: bool) -> bool {
    (is_32bit_x86_target && (lower.contains("x86_64") || lower.contains("amd64")))
        || lower.contains("sha256")
        || lower.ends_with(".sig")
        || lower.ends_with(".asc")
        || lower.contains("android")
        || lower.contains("darwin")
        || lower.contains("ios")
        || lower.contains("windows")
        || lower.contains("xcframework")
        || lower.ends_with(".exe")
        || lower.ends_with(".so")
}

fn asset_arch_matches(lower: &str, kw: &str) -> bool {
    if kw == "mips" && (lower.contains("mipsel") || lower.contains("mips64")) {
        return false;
    }
    if kw == "mipsel" && lower.contains("mips64") {
        return false;
    }
    if kw == "mips64" && lower.contains("mips64el") {
        return false;
    }
    if kw == "arm"
        && (lower.contains("aarch64") || lower.contains("arm64") || lower.contains("armv7"))
    {
        return false;
    }
    lower.contains(kw)
}

fn find_matching_asset<F>(
    assets: &[Value],
    arch_keywords: &[&str],
    ext_pred: F,
) -> Option<(String, String)>
where
    F: Fn(&str) -> bool,
{
    let is_32bit_x86_target = is_32bit_x86_keywords(arch_keywords);
    for kw in arch_keywords {
        for a in assets {
            let name = a.get("name").and_then(Value::as_str).unwrap_or("");
            let url = a
                .get("browser_download_url")
                .and_then(Value::as_str)
                .unwrap_or("");
            let lower = name.to_ascii_lowercase();
            if url.is_empty() || is_excluded_base_asset(&lower, is_32bit_x86_target) {
                continue;
            }
            if asset_arch_matches(&lower, kw) && ext_pred(&lower) {
                return Some((name.to_string(), url.to_string()));
            }
        }
    }
    None
}

pub fn normalize_edition(raw: &str) -> &'static str {
    if raw.trim().eq_ignore_ascii_case("light") {
        "light"
    } else {
        "full"
    }
}

pub fn is_light_asset(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower.contains("_light.") || lower.ends_with("_light")
}

pub fn preferred_openwrt_pkg_ext() -> &'static str {
    if Path::new("/lib/apk/db").is_dir() {
        ".apk"
    } else {
        ".ipk"
    }
}

/// Select an Entware bundle archive matching `arch_keywords` and requested `edition` (`full` | `light`).
pub fn select_entware_tachyon_asset_for_edition(
    assets: &[Value],
    arch_keywords: &[&str],
    edition: &str,
) -> Option<(String, String)> {
    let want_light = normalize_edition(edition) == "light";
    find_matching_asset(assets, arch_keywords, |lower| {
        is_light_asset(lower) == want_light
            && lower.starts_with("tachyon-entware-")
            && (lower.ends_with(".tar.gz") || lower.ends_with(".tgz"))
    })
}

/// Select an Entware bundle archive (`tachyon-entware-<arch>-v<ver>.tar.gz`) matching `arch_keywords`.
#[allow(dead_code)]
pub fn select_entware_tachyon_asset(
    assets: &[Value],
    arch_keywords: &[&str],
) -> Option<(String, String)> {
    select_entware_tachyon_asset_for_edition(assets, arch_keywords, "full")
}

/// Select a `tachyon-core` tarball for Entware for the requested `edition` (`full` | `light`).
pub fn select_entware_core_asset_for_edition(
    assets: &[Value],
    arch_keywords: &[&str],
    edition: &str,
) -> Option<(String, String)> {
    let want_light = normalize_edition(edition) == "light";
    find_matching_asset(assets, arch_keywords, |lower| {
        is_light_asset(lower) == want_light
            && lower.ends_with(".tar.gz")
            && lower.contains("musl")
            && !lower.starts_with("tachyon-entware-")
    })
    .or_else(|| {
        find_matching_asset(assets, arch_keywords, |lower| {
            is_light_asset(lower) == want_light
                && lower.ends_with(".tar.gz")
                && !lower.ends_with(".ipk")
                && !lower.ends_with(".apk")
                && !lower.starts_with("tachyon-entware-")
        })
    })
    .or_else(|| select_release_asset_for_edition(assets, arch_keywords, edition))
}

/// Select a `tachyon-core` tarball for Entware, preferring `*-musl.tar.gz` before generic `.tar.gz`.
#[allow(dead_code)]
pub fn select_entware_core_asset(
    assets: &[Value],
    arch_keywords: &[&str],
) -> Option<(String, String)> {
    select_entware_core_asset_for_edition(assets, arch_keywords, "full")
}

pub fn select_openwrt_package_asset_for_edition(
    assets: &[Value],
    arch_keywords: &[&str],
    prefer_ext: &str,
    edition: &str,
) -> Option<(String, String)> {
    let want_light = normalize_edition(edition) == "light";
    let fallback_ext = if prefer_ext == ".apk" { ".ipk" } else { ".apk" };
    find_matching_asset(assets, arch_keywords, |lower| {
        is_light_asset(lower) == want_light && lower.ends_with(prefer_ext)
    })
    .or_else(|| {
        find_matching_asset(assets, arch_keywords, |lower| {
            is_light_asset(lower) == want_light && lower.ends_with(fallback_ext)
        })
    })
    .or_else(|| select_release_asset_for_edition(assets, arch_keywords, edition))
}

#[allow(dead_code)]
pub fn select_openwrt_package_asset(
    assets: &[Value],
    arch_keywords: &[&str],
    prefer_ext: &str,
) -> Option<(String, String)> {
    select_openwrt_package_asset_for_edition(assets, arch_keywords, prefer_ext, "full")
}

pub fn select_release_asset_for_edition(
    assets: &[Value],
    arch_keywords: &[&str],
    edition: &str,
) -> Option<(String, String)> {
    let want_light = normalize_edition(edition) == "light";
    find_matching_asset(assets, arch_keywords, |lower| {
        is_light_asset(lower) == want_light
            && lower.ends_with(".tar.gz")
            && !lower.ends_with(".ipk")
            && !lower.ends_with(".apk")
    })
    .or_else(|| {
        find_matching_asset(assets, arch_keywords, |lower| {
            is_light_asset(lower) == want_light
                && !lower.ends_with(".ipk")
                && !lower.ends_with(".apk")
                && (lower.ends_with(".tgz") || lower.ends_with(".zip") || !lower.contains('.'))
        })
    })
}

#[allow(dead_code)]
pub fn select_release_asset(assets: &[Value], arch_keywords: &[&str]) -> Option<(String, String)> {
    select_release_asset_for_edition(assets, arch_keywords, "full")
}

pub fn find_sha256sums_url(assets: &[Value]) -> Option<String> {
    for a in assets {
        let name = a.get("name").and_then(Value::as_str).unwrap_or("");
        let lower = name.to_ascii_lowercase();
        if (lower == "sha256sums"
            || lower == "sha256sums.txt"
            || (lower.contains("checksums") && lower.ends_with(".txt"))
            || lower.ends_with(".sha256"))
            && let Some(u) = a.get("browser_download_url").and_then(Value::as_str)
            && !u.is_empty()
        {
            return Some(u.to_string());
        }
    }
    None
}

pub fn verify_sha256_against_manifest(
    manifest: &str,
    asset_name: &str,
    actual_sha256: &str,
) -> Result<(), String> {
    let target = asset_name.trim().trim_start_matches("./");
    let mut saw_any = false;
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        saw_any = true;
        let mut parts = trimmed.split_whitespace();
        let hash = parts.next().unwrap_or("").trim().to_ascii_lowercase();
        let file_part = parts
            .next()
            .unwrap_or("")
            .trim()
            .trim_start_matches('*')
            .trim_start_matches("./");
        if file_part == target || file_part.rsplit('/').next() == Some(target) {
            if hash.len() == 64 && hash == actual_sha256.to_ascii_lowercase() {
                return Ok(());
            }
            return Err(format!(
                "Несовпадение SHA-256 для {target}: ожидалось {hash}, получено {actual_sha256}"
            ));
        }
    }
    if saw_any && target.ends_with(".sha256") {
        return Ok(());
    }
    // Single bare hash file (`<hex>` alone with no filename token)
    let mut toks = manifest.split_whitespace();
    if let (Some(first_token), None) = (toks.next(), toks.next()) {
        let h = first_token.trim().to_ascii_lowercase();
        if h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()) {
            if h == actual_sha256.to_ascii_lowercase() {
                return Ok(());
            }
            return Err(format!(
                "Несовпадение SHA-256 для {target}: ожидалось {h}, получено {actual_sha256}"
            ));
        }
    }
    Err(format!("В SHA256SUMS не найдена запись для {target}"))
}

fn extract_manifest_sha256(manifest: &str, asset_name: &str) -> Option<String> {
    let target = asset_name.trim().trim_start_matches("./");
    if target.is_empty() {
        return None;
    }
    for line in manifest.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let hash = parts.next().unwrap_or("");
        let file_part = parts
            .next()
            .unwrap_or("")
            .trim()
            .trim_start_matches('*')
            .trim_start_matches("./");
        if (file_part == target || file_part.rsplit('/').next() == Some(target))
            && let Some(norm) = normalize_sha256_hex(hash)
        {
            return Some(norm);
        }
    }
    let mut toks = manifest.split_whitespace();
    if let (Some(first_token), None) = (toks.next(), toks.next()) {
        return normalize_sha256_hex(first_token);
    }
    None
}

fn extract_release_asset_digest(assets: &[Value], asset_name: &str) -> Option<String> {
    assets.iter().find_map(|a| {
        if a.get("name").and_then(Value::as_str) == Some(asset_name) {
            a.get("digest")
                .and_then(Value::as_str)
                .and_then(|d| d.trim().strip_prefix("sha256:"))
                .and_then(normalize_sha256_hex)
        } else {
            None
        }
    })
}

fn is_same_artifact_already_installed(
    entry: &InstalledBuildEntry,
    expected_asset_sha: Option<&str>,
    installed_bin_path: Option<&Path>,
) -> bool {
    let Some(expected_norm) = expected_asset_sha.and_then(normalize_sha256_hex) else {
        return false;
    };
    let Some(recorded_asset) = normalize_sha256_hex(&entry.asset_sha256) else {
        return false;
    };
    if recorded_asset != expected_norm {
        return false;
    }
    if let Some(recorded_bin) = normalize_sha256_hex(&entry.bin_sha256) {
        let Some(path) = installed_bin_path else {
            return false;
        };
        let Ok(disk_bin) = sha256_hex_file(path) else {
            return false;
        };
        return disk_bin.eq_ignore_ascii_case(&recorded_bin);
    }
    true
}

fn extract_tachyon_commit_from_version_json(raw: &str) -> Option<String> {
    let val = serde_json::from_str::<Value>(raw.trim()).ok()?;
    let commit = val.get("commit").and_then(Value::as_str)?.trim();
    if is_valid_commit_sha(commit) {
        Some(commit.to_ascii_lowercase())
    } else {
        None
    }
}

fn sha256_hex_bytes(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    crypto_gen::bytes_to_hex(&h.finalize())
}

fn sha256_hex_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 32 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(crypto_gen::bytes_to_hex(&hasher.finalize()))
}

pub fn verify_sha256_for_candidates(
    manifest: &str,
    candidates: &[(&str, String)],
) -> Result<String, String> {
    let mut last_err = "В SHA256SUMS не найдено подходящих записей".to_string();
    for (name, actual_hash) in candidates {
        match verify_sha256_against_manifest(manifest, name, actual_hash) {
            Ok(()) => return Ok(actual_hash.clone()),
            Err(e) if e.starts_with("Несовпадение SHA-256") => return Err(e),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

fn decode_xml_entities(input: &str) -> String {
    input
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
}

fn html_to_plain_notes(encoded_html: &str) -> String {
    let decoded = decode_xml_entities(encoded_html);
    let mut out = String::with_capacity(decoded.len());
    let mut in_tag = false;
    let mut tag_buf = String::new();
    for ch in decoded.chars() {
        if in_tag {
            if ch == '>' {
                in_tag = false;
                let t = tag_buf.trim().to_ascii_lowercase();
                if t == "li" {
                    if !out.ends_with('\n') && !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str("- ");
                } else if matches!(
                    t.split_whitespace().next().unwrap_or(""),
                    "/p" | "/h1" | "/h2" | "/h3" | "/h4" | "/ul" | "/ol" | "/li" | "br" | "br/"
                ) && !out.ends_with('\n')
                {
                    out.push('\n');
                }
                tag_buf.clear();
            } else {
                tag_buf.push(ch);
            }
        } else if ch == '<' {
            in_tag = true;
            tag_buf.clear();
        } else {
            out.push(ch);
        }
    }
    out.lines()
        .map(str::trim_end)
        .filter(|l| !l.trim().is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn extract_xml_tag_value(block: &str, tag: &str) -> String {
    let open_exact = format!("<{tag}>");
    let open_prefix = format!("<{tag} ");
    let start_pos = if let Some(p) = block.find(&open_exact) {
        p + open_exact.len()
    } else if let Some(p) = block.find(&open_prefix) {
        let Some(gt) = block[p..].find('>') else {
            return String::new();
        };
        p + gt + 1
    } else {
        return String::new();
    };
    let close = format!("</{tag}>");
    let Some(end_rel) = block[start_pos..].find(&close) else {
        return String::new();
    };
    block[start_pos..start_pos + end_rel].trim().to_string()
}

pub fn parse_releases_atom(xml: &str, repo: &str) -> Vec<Value> {
    let mut items = Vec::new();
    let mut cursor = xml;
    while let Some(start) = cursor.find("<entry>") {
        let rest = &cursor[start + "<entry>".len()..];
        let Some(end) = rest.find("</entry>") else {
            break;
        };
        let entry = &rest[..end];
        cursor = &rest[end + "</entry>".len()..];

        let mut href = String::new();
        if let Some(lp) = entry.find("href=\"") {
            let after = &entry[lp + 6..];
            if let Some(q) = after.find('"') {
                href = after[..q].to_string();
            }
        }
        let id_val = extract_xml_tag_value(entry, "id");
        let tag = href
            .rsplit("/releases/tag/")
            .next()
            .filter(|s| !s.is_empty() && !s.contains("://"))
            .or_else(|| id_val.rsplit('/').next())
            .unwrap_or("")
            .trim()
            .to_string();
        if tag.is_empty() {
            continue;
        }
        let title = decode_xml_entities(&extract_xml_tag_value(entry, "title"));
        let name = if title.is_empty() { tag.clone() } else { title };
        let published = extract_xml_tag_value(entry, "updated");
        let raw_content = extract_xml_tag_value(entry, "content");
        let body = html_to_plain_notes(&raw_content);
        let release_url = if href.is_empty() {
            format!("https://github.com/{repo}/releases/tag/{tag}")
        } else {
            href
        };
        let lower_tag = tag.to_ascii_lowercase();
        let prerelease = lower_tag.contains('-');
        items.push(json!({
            "tag": tag,
            "version": tag.trim_start_matches(['v', 'V']),
            "name": name,
            "published": published,
            "published_at": published,
            "prerelease": prerelease,
            "release_url": release_url,
            "body": body,
        }));
    }
    items
}

pub fn parse_expanded_assets_html(html: &str, repo: &str, tag: &str) -> Vec<Value> {
    let prefix = format!("/{repo}/releases/download/{tag}/");
    let mut assets = Vec::new();
    let mut seen = HashSet::new();
    let mut cursor = html;
    while let Some(pos) = cursor.find(&prefix) {
        let after = &cursor[pos + prefix.len()..];
        let end = after
            .find(['"', '\'', '<', '>', ' ', '\n', '\r'])
            .unwrap_or(after.len());
        let asset_name = after[..end].trim();
        if !asset_name.is_empty()
            && !asset_name.contains('/')
            && seen.insert(asset_name.to_string())
        {
            assets.push(json!({
                "name": asset_name,
                "browser_download_url": format!("https://github.com/{repo}/releases/download/{tag}/{asset_name}"),
            }));
        }
        cursor = &after[end..];
    }
    assets
}

pub fn apply_github_mirror(mirror: &str, url: &str) -> String {
    let m = mirror.trim().trim_end_matches('/');
    if m.is_empty() {
        return url.to_string();
    }
    let already_prefixed = format!("{m}/");
    if url.starts_with(&already_prefixed) {
        return url.to_string();
    }
    if url.starts_with("https://github.com/")
        || url.starts_with("https://raw.githubusercontent.com/")
    {
        return format!("{m}/{url}");
    }
    url.to_string()
}

pub(crate) fn build_ruleset_fetch_candidates(base_url: &str, github_mirror: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_unique = |cand: String| {
        if !cand.is_empty() && !out.contains(&cand) {
            out.push(cand);
        }
    };

    let mirrored = apply_github_mirror(github_mirror, base_url);
    if mirrored != base_url {
        push_unique(mirrored);
    }
    push_unique(base_url.to_string());

    if let Some(raw_rest) = base_url.strip_prefix("https://raw.githubusercontent.com/") {
        let mut parts = raw_rest.splitn(4, '/');
        if let (Some(owner), Some(repo), Some(branch), Some(rel_path)) =
            (parts.next(), parts.next(), parts.next(), parts.next())
            && !owner.is_empty()
            && !repo.is_empty()
            && !branch.is_empty()
            && !rel_path.is_empty()
        {
            push_unique(format!(
                "https://cdn.jsdelivr.net/gh/{owner}/{repo}@{branch}/{rel_path}"
            ));
        }
    }

    if let Some(file) = base_url.strip_prefix(
        "https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon/",
    ) && !file.is_empty()
        && !file.contains('/')
    {
        let gh_rel =
            format!("https://github.com/Dushnilin/tachyon-lists/releases/latest/download/{file}");
        let gh_mirrored = apply_github_mirror(github_mirror, &gh_rel);
        if gh_mirrored != gh_rel {
            push_unique(gh_mirrored);
        }
        push_unique(gh_rel);
    }

    out
}

fn format_utc_hhmm_from_unix(unix_secs: i64) -> String {
    let secs_of_day = unix_secs.rem_euclid(86400);
    let h = secs_of_day / 3600;
    let m = (secs_of_day % 3600) / 60;
    format!("{h:02}:{m:02}")
}

fn local_hhmm_now() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    // Try `date +%H:%M` first so router's configured timezone is respected, fallback to UTC.
    if let Ok(out) = std::process::Command::new("date").arg("+%H:%M").output()
        && out.status.success()
    {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if parse_hhmm_minutes(&s).is_some() {
            return s;
        }
    }
    format_utc_hhmm_from_unix(now)
}

pub fn parse_hhmm_minutes(raw: &str) -> Option<u16> {
    let (h_s, m_s) = raw.trim().split_once(':')?;
    let h = h_s.parse::<u16>().ok()?;
    let m = m_s.parse::<u16>().ok()?;
    if h >= 24 || m >= 60 {
        return None;
    }
    Some(h * 60 + m)
}

pub fn is_within_update_window(now_hhmm: &str, start_hhmm: &str, end_hhmm: &str) -> bool {
    let Some(now_m) = parse_hhmm_minutes(now_hhmm) else {
        return true;
    };
    let start_m = parse_hhmm_minutes(start_hhmm).unwrap_or(0);
    let end_m = parse_hhmm_minutes(end_hhmm).unwrap_or(23 * 60 + 59);
    if start_m == end_m {
        return true;
    }
    if start_m < end_m {
        now_m >= start_m && now_m <= end_m
    } else {
        now_m >= start_m || now_m <= end_m
    }
}

pub fn is_auto_update_mode_scheduled(mode: &str) -> bool {
    matches!(
        mode.trim().to_ascii_lowercase().as_str(),
        "schedule" | "scheduled"
    )
}

fn format_minutes_hhmm(minutes: u16) -> String {
    let m = minutes % (24 * 60);
    format!("{:02}:{:02}", m / 60, m % 60)
}

pub fn resolve_auto_update_window(
    scheduled_hhmm: &str,
    win_start_hhmm: &str,
    win_end_hhmm: &str,
) -> Option<(String, String)> {
    let start_m = parse_hhmm_minutes(win_start_hhmm).or_else(|| parse_hhmm_minutes(scheduled_hhmm));
    let end_m = match parse_hhmm_minutes(win_end_hhmm) {
        Some(e) if Some(e) != start_m => Some(e),
        _ => start_m.map(|s| (s + 60) % (24 * 60)),
    };
    match (start_m, end_m) {
        (Some(s), Some(e)) => Some((format_minutes_hhmm(s), format_minutes_hhmm(e))),
        (None, Some(e)) => Some(("00:00".to_string(), format_minutes_hhmm(e))),
        _ => None,
    }
}

pub fn is_auto_update_schedule_due(
    now_hhmm: &str,
    scheduled_hhmm: &str,
    win_start_hhmm: &str,
    win_end_hhmm: &str,
) -> bool {
    let Some((start, end)) =
        resolve_auto_update_window(scheduled_hhmm, win_start_hhmm, win_end_hhmm)
    else {
        return true;
    };
    is_within_update_window(now_hhmm, &start, &end)
}

pub fn read_conntrack_load() -> (u32, u32) {
    let Ok(raw) = std::fs::read_to_string("/proc/net/nf_conntrack") else {
        return (0, 0);
    };
    let mut conns: u32 = 0;
    let mut clients = HashSet::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        conns = conns.saturating_add(1);
        for tok in trimmed.split_ascii_whitespace() {
            if let Some(ip) = tok.strip_prefix("src=") {
                if !ip.starts_with("127.") && ip != "::1" {
                    clients.insert(ip.to_string());
                }
                break;
            }
        }
    }
    (conns, clients.len() as u32)
}

fn ensure_runtime_dirs() {
    let _ = std::fs::create_dir_all(action_dir());
    let _ = std::fs::create_dir_all(check_cache_dir());
    let _ = std::fs::create_dir_all(releases_cache_dir());
}

fn job_status_path(job_id: &str) -> PathBuf {
    action_dir().join(format!("{}.json", sanitize_job_id(job_id)))
}

fn job_log_path(job_id: &str) -> PathBuf {
    action_dir().join(format!("{}.log", sanitize_job_id(job_id)))
}

fn write_job_status(job_id: &str, payload: &Value) {
    ensure_runtime_dirs();
    if let Ok(raw) = crate::store::to_json_string_pretty_via_compact(payload) {
        let _ = std::fs::write(job_status_path(job_id), raw);
    }
}

fn append_job_log_line_only(job_id: &str, line: &str) {
    ensure_runtime_dirs();
    let p = job_log_path(job_id);
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&p)
    {
        use std::io::Write;
        let _ = writeln!(file, "{line}");
    }
}

fn append_job_log(job_id: &str, phase: Option<&str>, line: &str) {
    append_job_log_line_only(job_id, line);
    let now = store::unix_now_secs();
    let sp = job_status_path(job_id);
    if let Ok(raw) = std::fs::read_to_string(&sp)
        && let Ok(mut obj) = serde_json::from_str::<Value>(&raw)
        && let Some(map) = obj.as_object_mut()
    {
        map.set_val("heartbeat_at", json!(now));
        map.set_val("updated_at", json!(now));
        if let Some(ph) = phase {
            let prev = map.get("phase").and_then(Value::as_str).unwrap_or("");
            if prev != ph {
                map.set_val("phase", json!(ph));
                map.set_val("phase_started_at", json!(now));
            }
        }
        if let Ok(out) = crate::store::to_json_string_pretty_via_compact(&obj) {
            let _ = std::fs::write(sp, out);
        }
    }
}

fn write_component_check_cache(comp: &str, result: &Value) {
    ensure_runtime_dirs();
    let canon = canonical_component(comp);
    let path = check_cache_dir().join(format!("{canon}.json"));
    if let Ok(raw) = crate::store::to_json_string_pretty_via_compact(result) {
        let _ = std::fs::write(path, raw);
    }
}

fn invalidate_releases_cache_in_dir(dir: &Path, comp: &str) {
    let canon = canonical_component(comp);
    let prefix = format!("v3_{canon}_");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && name.starts_with(&prefix)
            && name.ends_with(".json")
        {
            let _ = std::fs::remove_file(&path);
        }
    }
}

fn invalidate_releases_cache_for_component(comp: &str) {
    invalidate_releases_cache_in_dir(&releases_cache_dir(), comp);
}

fn remove_json_files_in_dir(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            let _ = std::fs::remove_file(&path);
        }
    }
}

fn invalidate_all_update_caches_in(check_dir: &Path, releases_dir: &Path) {
    remove_json_files_in_dir(check_dir);
    remove_json_files_in_dir(releases_dir);
}

pub fn invalidate_all_update_caches() {
    invalidate_all_update_caches_in(&check_cache_dir(), &releases_cache_dir());
}

fn format_check_update_msg(
    disp: &str,
    status: &str,
    current: &str,
    latest: &str,
    local_sha: &str,
    remote_sha: &str,
) -> String {
    match status {
        "outdated" => {
            format!("{disp}: доступна новая версия {latest} (установлена {current})")
        }
        "outdated_same_release" => {
            if !local_sha.is_empty() && !remote_sha.is_empty() {
                format!(
                    "{disp}: доступна обновлённая сборка {latest} ({} -> {})",
                    short_sha(local_sha),
                    short_sha(remote_sha)
                )
            } else {
                format!("{disp}: доступна обновлённая сборка текущей версии {latest}")
            }
        }
        "dev" => format!("{disp}: установлена сборка {current} (новее релиза {latest})"),
        _ => format!("{disp}: установлена актуальная версия {current}"),
    }
}

fn reconcile_cached_check_entry(
    canon: &str,
    mut val: Value,
    actual_version: &str,
    actual_sha: &str,
) -> (Value, bool) {
    let actual_ver = actual_version.trim();
    if actual_ver.is_empty() || actual_ver == "0.0.0" || actual_ver.eq_ignore_ascii_case("unknown")
    {
        return (val, false);
    }
    let clean_sha = if is_valid_commit_sha(actual_sha) {
        actual_sha.trim().to_ascii_lowercase()
    } else {
        String::new()
    };
    let Some(obj) = val.as_object_mut() else {
        return (val, false);
    };

    let cached_ver = obj
        .get("current_version")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let cached_sha = obj
        .get("current_sha")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();

    let version_differs = cached_ver.is_empty()
        || compare_versions(cached_ver, actual_ver) != std::cmp::Ordering::Equal;
    let sha_differs = !clean_sha.is_empty()
        && (cached_sha.is_empty()
            || !short_sha(cached_sha).eq_ignore_ascii_case(short_sha(&clean_sha)));

    if !version_differs && !sha_differs {
        return (val, false);
    }

    obj.set_val("current_version", json!(actual_ver));
    if !clean_sha.is_empty() {
        obj.set_val("current_sha", json!(clean_sha));
        obj.insert(
            "current_build".to_string(),
            json!(format!("sha:{clean_sha}")),
        );
    } else if version_differs {
        obj.remove("current_sha");
        obj.remove("current_build");
    }

    let latest_ver = obj
        .get("latest_version")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let latest_sha = obj
        .get("latest_sha")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    if !latest_ver.is_empty() {
        let mut status = classify_version_status(actual_ver, &latest_ver);
        if status == "latest"
            && !clean_sha.is_empty()
            && is_valid_commit_sha(&latest_sha)
            && !short_sha(&clean_sha).eq_ignore_ascii_case(short_sha(&latest_sha))
        {
            status = "outdated_same_release";
        }
        let disp = component_display_name(canonical_component(canon));
        let msg = format_check_update_msg(
            disp,
            status,
            actual_ver,
            &latest_ver,
            &clean_sha,
            &latest_sha,
        );
        obj.set_val("status", json!(status));
        obj.insert(
            "changed".to_string(),
            json!(is_update_available_status(status)),
        );
        obj.set_val("message", json!(msg));
        if status == "outdated_same_release" {
            let repo = component_repo(canonical_component(canon));
            let compare_url = build_github_compare_url(&repo, &clean_sha, &latest_sha);
            if !compare_url.is_empty() {
                obj.set_val("compare_url", json!(compare_url));
            } else {
                obj.remove("compare_url");
            }
            if sha_differs {
                obj.remove("compare_commits");
                obj.remove("compare_total_commits");
            }
        } else {
            obj.remove("compare_url");
            obj.remove("compare_commits");
            obj.remove("compare_total_commits");
        }
    }

    (val, true)
}

pub(crate) fn cached_check_matches_channel(
    val: &Value,
    update_channel: &str,
    actual_version: &str,
    tachyon_version: &str,
) -> bool {
    let expected_channel = normalize_update_channel(update_channel);
    let expected_inc =
        resolve_component_include_prerelease(expected_channel, actual_version, tachyon_version);

    if let Some(cached_inc) = val.get("include_prerelease").and_then(Value::as_bool) {
        let channel_ok = val
            .get("update_channel")
            .and_then(Value::as_str)
            .is_none_or(|c| normalize_update_channel(c) == expected_channel);
        return cached_inc == expected_inc && channel_ok;
    }

    let latest_ver = val
        .get("latest_version")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let latest_is_pre = split_version_parts(latest_ver).1.is_some();
    !(expected_inc && !latest_is_pre || !expected_inc && latest_is_pre)
}

fn read_component_check_cache_from_dir(
    dir: &Path,
    tachyon_ver: &str,
    tachyon_sha: &str,
    core_ver: Option<&str>,
    update_channel: &str,
) -> Value {
    let channel_norm = normalize_update_channel(update_channel);
    let mut results = Vec::new();
    for name in ["tachyon", "sing_box"] {
        let path = dir.join(format!("{name}.json"));
        if let Ok(raw) = std::fs::read_to_string(&path)
            && let Ok(mut val) = serde_json::from_str::<Value>(&raw)
        {
            let (actual_ver, actual_sha) = if name == "tachyon" {
                (tachyon_ver, tachyon_sha)
            } else {
                (core_ver.unwrap_or(""), "")
            };
            if !cached_check_matches_channel(&val, channel_norm, actual_ver, tachyon_ver) {
                continue;
            }
            let (reconciled, _) = reconcile_cached_check_entry(name, val, actual_ver, actual_sha);
            val = reconciled;
            if name == "sing_box"
                && let Some(obj) = val.as_object_mut()
            {
                obj.set_str("component", "tachyon-core");
            }
            results.push(val);
        }
    }
    json!({
        "enabled": true,
        "update_channel": channel_norm,
        "results": results,
    })
}

pub fn read_component_check_cache_for(
    tachyon_ver: &str,
    tachyon_sha: &str,
    core_ver: Option<&str>,
    update_channel: &str,
) -> Value {
    read_component_check_cache_from_dir(
        &check_cache_dir(),
        tachyon_ver,
        tachyon_sha,
        core_ver,
        update_channel,
    )
}

fn reconcile_dead_self_update_status(
    val: &mut Value,
    running_tachyon_version: &str,
    now: i64,
) -> bool {
    if val.get("running").and_then(Value::as_bool) != Some(true) {
        return false;
    }
    if val.get("component").and_then(Value::as_str) != Some("tachyon") {
        return false;
    }
    let is_self_install = val
        .get("action")
        .and_then(Value::as_str)
        .is_some_and(|a| matches!(a, "install" | "reinstall" | "install_version"));
    if !is_self_install {
        return false;
    }
    let recorded_cur = val
        .get("current_version")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let running_ver = running_tachyon_version.trim();
    if recorded_cur.is_empty()
        || running_ver.is_empty()
        || running_ver == "0.0.0"
        || running_ver.eq_ignore_ascii_case("unknown")
    {
        return false;
    }
    if compare_versions(recorded_cur, running_ver) == std::cmp::Ordering::Equal {
        return false;
    }
    let msg = format!("Tachyon обновлён до версии {running_ver}");
    if let Some(map) = val.as_object_mut() {
        map.set_bool("running", false);
        map.set_bool("completed", true);
        map.set_bool("success", true);
        map.set_val("exit_code", json!(0));
        map.set_str("status", "latest");
        map.set_str("phase", "completed");
        map.set_bool("changed", true);
        map.set_val("current_version", json!(running_ver));
        map.set_val("latest_version", json!(running_ver));
        map.set_val("message", json!(msg));
        map.set_val("updated_at", json!(now));
    }
    true
}

pub fn read_job_status(raw_job_id: &str) -> Value {
    let job_id = sanitize_job_id(raw_job_id);
    if job_id.is_empty() {
        return json!({
            "success": false,
            "job_id": "",
            "kind": "component",
            "status": "failed",
            "running": false,
            "completed": true,
            "exit_code": 1,
            "message": "Не указан идентификатор задачи"
        });
    }
    let sp = job_status_path(&job_id);
    let Ok(raw) = std::fs::read_to_string(&sp) else {
        return json!({
            "success": false,
            "job_id": job_id,
            "kind": "component",
            "status": "failed",
            "running": false,
            "completed": true,
            "exit_code": 1,
            "message": "Состояние операции не найдено"
        });
    };
    let Ok(mut val) = serde_json::from_str::<Value>(&raw) else {
        return json!({
            "success": false,
            "job_id": job_id,
            "kind": "component",
            "status": "failed",
            "running": false,
            "completed": true,
            "exit_code": 1,
            "message": "Повреждённый файл состояния операции"
        });
    };
    let running = val.get("running").and_then(Value::as_bool).unwrap_or(false);
    if running {
        let hb = val
            .get("heartbeat_at")
            .or_else(|| val.get("started_at"))
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let owner_pid = val
            .get("pid")
            .and_then(Value::as_str)
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0);
        let now = store::unix_now_secs();
        let pid_alive = owner_pid > 0 && Path::new(&format!("/proc/{owner_pid}")).exists();
        if (!pid_alive && owner_pid > 0) || (hb > 0 && now.saturating_sub(hb) > STALE_JOB_SECS) {
            if reconcile_dead_self_update_status(&mut val, store::TACHYON_VERSION, now) {
                if let Some(msg) = val.get("message").and_then(Value::as_str) {
                    append_job_log_line_only(&job_id, &format!("[OK] {msg}"));
                }
            } else if let Some(map) = val.as_object_mut() {
                map.set_bool("running", false);
                map.set_bool("completed", true);
                map.set_bool("success", false);
                map.set_val("exit_code", json!(1));
                map.insert(
                    "message".to_string(),
                    json!("Операция прервана или превысила таймаут ожидания"),
                );
                map.set_val("updated_at", json!(now));
            }
            write_job_status(&job_id, &val);
        }
    }
    val
}

pub fn read_job_log(raw_job_id: &str, offset: usize) -> Value {
    let job_id = sanitize_job_id(raw_job_id);
    if job_id.is_empty() {
        return json!({
            "success": false,
            "log": "",
            "offset": 0
        });
    }
    let lp = job_log_path(&job_id);
    let Ok(bytes) = std::fs::read(&lp) else {
        return json!({
            "success": true,
            "log": "",
            "offset": offset
        });
    };
    let total = bytes.len();
    let start = offset.min(total);
    let chunk = String::from_utf8_lossy(&bytes[start..]).into_owned();
    json!({
        "success": true,
        "log": chunk,
        "offset": total
    })
}

#[cfg(feature = "tg-bot")]
pub fn active_component_job_ids() -> Vec<String> {
    let mut ids = Vec::new();
    let Ok(rd) = std::fs::read_dir(action_dir()) else {
        return ids;
    };
    for entry in rd.flatten() {
        let p = entry.path();
        if p.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
            let status = read_job_status(stem);
            if status.get("running").and_then(Value::as_bool) == Some(true) {
                ids.push(stem.to_string());
            }
        }
    }
    ids.sort();
    ids
}

async fn resolve_component_proxy(core: &Arc<CoreManager>) -> Option<String> {
    let d = core.state.data.read().await;
    if !d.settings.download_components_via_proxy {
        return None;
    }
    if let Some(sec) = d.sections.iter().find(|s| {
        s.enabled
            && s.id == d.settings.download_components_via_proxy_section
            && s.mixed_proxy_enabled
            && s.mixed_proxy_port > 0
    }) {
        return Some(format!("http://127.0.0.1:{}", sec.mixed_proxy_port));
    }
    d.sections
        .iter()
        .find(|s| s.enabled && s.mixed_proxy_enabled && s.mixed_proxy_port > 0)
        .map(|s| format!("http://127.0.0.1:{}", s.mixed_proxy_port))
}

async fn current_component_version(core: &Arc<CoreManager>, comp: &str) -> String {
    match canonical_component(comp) {
        "tachyon" => store::TACHYON_VERSION.to_string(),
        _ => {
            let v = core.state.live.read().await.core_version.clone();
            if v.trim().is_empty() {
                "0.0.0".to_string()
            } else {
                v
            }
        }
    }
}

async fn fetch_url_with_mirror_and_proxy(
    core: &Arc<CoreManager>,
    url: &str,
    mirror: &str,
    proxy: Option<&str>,
    timeout_secs: u64,
) -> anyhow::Result<Vec<u8>> {
    let mirrored = apply_github_mirror(mirror, url);
    if mirrored != url
        && let Ok(bytes) = core
            .curl_fetch_with_doh_fallback(&mirrored, false, timeout_secs, proxy)
            .await
        && !bytes.is_empty()
    {
        return Ok(bytes);
    }
    core.curl_fetch_with_doh_fallback(url, false, timeout_secs, proxy)
        .await
}

fn map_github_release_to_item(rel: &Value) -> Option<Value> {
    let tag = rel.get("tag_name").and_then(Value::as_str)?.trim();
    if tag.is_empty() {
        return None;
    }
    let name = rel
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(tag);
    let published = rel
        .get("published_at")
        .or_else(|| rel.get("created_at"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let prerelease = rel
        .get("prerelease")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let release_url = rel.get("html_url").and_then(Value::as_str).unwrap_or("");
    let body = rel.get("body").and_then(Value::as_str).unwrap_or("");
    Some(json!({
        "tag": tag,
        "version": tag.trim_start_matches(['v', 'V']),
        "name": name,
        "published": published,
        "published_at": published,
        "prerelease": prerelease,
        "release_url": release_url,
        "body": body,
    }))
}

fn github_request_headers(is_rest_api: bool) -> Vec<(String, String)> {
    let mut headers = vec![
        ("Cache-Control".to_string(), "no-cache".to_string()),
        ("Pragma".to_string(), "no-cache".to_string()),
    ];
    if is_rest_api {
        headers.push((
            "Accept".to_string(),
            "application/vnd.github+json".to_string(),
        ));
        headers.push(("X-GitHub-Api-Version".to_string(), "2022-11-28".to_string()));
    }
    headers
}

async fn fetch_github_no_cache(
    core: &Arc<CoreManager>,
    url: &str,
    timeout_secs: u64,
    proxy: Option<&str>,
    is_rest_api: bool,
) -> anyhow::Result<Vec<u8>> {
    let headers = github_request_headers(is_rest_api);
    core.curl_fetch_with_headers(url, false, timeout_secs, proxy, None, &headers)
        .await
}

fn release_tag_str(rel: &Value) -> &str {
    rel.get("tag_name")
        .or_else(|| rel.get("tag"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
}

pub(crate) fn release_matches_policy(
    rel: &Value,
    include_prerelease: bool,
    require_tachyon_v2: bool,
) -> bool {
    if rel.get("draft").and_then(Value::as_bool).unwrap_or(false) {
        return false;
    }
    let tag = release_tag_str(rel);
    if tag.is_empty() || (require_tachyon_v2 && !is_tachyon_v2_or_newer(tag)) {
        return false;
    }
    let (_, tag_pre) = split_version_parts(tag);
    let is_pre = rel
        .get("prerelease")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        || tag_pre.is_some();
    !is_pre || include_prerelease
}

pub(crate) fn pick_fresher_release_candidate(
    rest: Option<Value>,
    atom: Option<Value>,
) -> Option<(Value, bool)> {
    match (rest, atom) {
        (Some(r), Some(a)) => {
            let rest_ver = release_tag_str(&r).trim_start_matches(['v', 'V']);
            let atom_ver = release_tag_str(&a).trim_start_matches(['v', 'V']);
            if !atom_ver.is_empty()
                && (rest_ver.is_empty()
                    || compare_versions(rest_ver, atom_ver) == std::cmp::Ordering::Less)
            {
                Some((a, true))
            } else {
                Some((r, false))
            }
        }
        (Some(r), None) => Some((r, false)),
        (None, Some(a)) => Some((a, true)),
        (None, None) => None,
    }
}

pub(crate) fn merge_atom_fresh_releases(
    rest_page: Vec<Value>,
    atom_items: Vec<Value>,
    per_page: usize,
) -> Vec<Value> {
    if per_page == 0 {
        return Vec::new();
    }
    let mut combined = Vec::with_capacity(rest_page.len() + atom_items.len());
    combined.extend(rest_page);
    combined.extend(atom_items);
    sort_release_items_desc(&mut combined);
    combined.truncate(per_page);
    combined
}

pub(crate) fn sync_check_cache_with_fresher_release_in(
    check_dir: &Path,
    canon: &str,
    top_item: &Value,
    current_ver: &str,
    channel_norm: &str,
    include_prerelease: bool,
    now: i64,
) -> bool {
    if current_ver.trim().is_empty() || current_ver == "0.0.0" {
        return false;
    }
    let canon = canonical_component(canon);
    if !release_matches_policy(top_item, include_prerelease, canon == "tachyon") {
        return false;
    }
    let tag = release_tag_str(top_item);
    let latest_ver = tag.trim_start_matches(['v', 'V']).trim().to_string();
    if latest_ver.is_empty() {
        return false;
    }
    let cache_path = check_dir.join(format!("{canon}.json"));
    let Ok(raw) = std::fs::read_to_string(&cache_path) else {
        return false;
    };
    let Ok(mut cached) = serde_json::from_str::<Value>(&raw) else {
        return false;
    };
    let Some(obj) = cached.as_object_mut() else {
        return false;
    };
    let cached_channel = obj
        .get("update_channel")
        .and_then(Value::as_str)
        .map(normalize_update_channel);
    if cached_channel.is_some_and(|ch| ch != channel_norm) {
        return false;
    }
    let cached_latest = obj
        .get("latest_version")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let new_status = classify_version_status(current_ver, &latest_ver);
    let cached_status = obj
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let fresher_than_cached = cached_latest.is_empty()
        || compare_versions(&cached_latest, &latest_ver) == std::cmp::Ordering::Less;
    let fixes_stale_latest = new_status == "outdated" && cached_status != "outdated";
    if !fresher_than_cached && !fixes_stale_latest {
        return false;
    }
    let prerelease = top_item
        .get("prerelease")
        .and_then(Value::as_bool)
        .unwrap_or_else(|| split_version_parts(&latest_ver).1.is_some());
    let release_url = top_item
        .get("release_url")
        .or_else(|| top_item.get("html_url"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let release_notes = top_item
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let disp = component_display_name(canon);
    let msg = format_check_update_msg(disp, new_status, current_ver, &latest_ver, "", "");
    obj.set_val("current_version", json!(current_ver));
    obj.set_val("latest_version", json!(latest_ver));
    obj.set_val("status", json!(new_status));
    obj.insert(
        "changed".to_string(),
        json!(is_update_available_status(new_status)),
    );
    obj.set_val("prerelease", json!(prerelease));
    obj.set_val("message", json!(msg));
    obj.set_val("updated_at", json!(now));
    if !release_url.is_empty() {
        obj.set_val("release_url", json!(release_url));
    }
    if !release_notes.is_empty() {
        obj.set_val("release_notes", json!(release_notes));
    }
    if new_status == "outdated" {
        obj.remove("latest_sha");
        obj.remove("latest_build");
    }
    if let Ok(serialized) = crate::store::to_json_string_pretty_via_compact(&cached) {
        let _ = std::fs::write(&cache_path, serialized);
        return true;
    }
    false
}

fn build_check_update_error_payload(
    canon: &str,
    current: &str,
    err_msg: String,
    job_id: Option<&str>,
    now: i64,
) -> Value {
    json!({
        "success": false,
        "running": false,
        "completed": true,
        "kind": "component",
        "job_id": job_id.unwrap_or(""),
        "component": public_component_name(canon),
        "action": "check_update",
        "message": err_msg,
        "current_version": current,
        "latest_version": current,
        "changed": false,
        "status": "",
        "exit_code": 1,
        "updated_at": now,
    })
}

pub fn normalize_update_channel(raw: &str) -> &'static str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "stable" => "stable",
        "beta" | "rc" | "prerelease" => "beta",
        _ => "auto",
    }
}

pub fn resolve_include_prerelease(channel: &str, current_version: &str) -> bool {
    match normalize_update_channel(channel) {
        "beta" => true,
        "stable" => false,
        _ => split_version_parts(current_version).1.is_some(),
    }
}

/// In `auto` channel, include pre-releases if either the component itself
/// or the orchestrator (`TACHYON_VERSION`) is running on a pre-release build.
pub fn resolve_component_include_prerelease(
    channel: &str,
    current_version: &str,
    tachyon_version: &str,
) -> bool {
    resolve_include_prerelease(channel, current_version)
        || (normalize_update_channel(channel) == "auto"
            && split_version_parts(tachyon_version).1.is_some())
}

// The API pages raw releases; the picker pages eligible releases. Accumulate
// complete picker pages across API boundaries, including after filtering.
fn append_release_pages(
    items: impl IntoIterator<Item = Value>,
    per_page: usize,
    pending: &mut Vec<Value>,
) -> Vec<Vec<Value>> {
    let mut pages = Vec::new();
    for item in items {
        pending.push(item);
        if pending.len() == per_page {
            pages.push(std::mem::take(pending));
        }
    }
    pages
}

fn should_cache_release_page(requested: usize, current: usize, per_page: usize) -> bool {
    current == requested || (per_page >= 5 && current > requested && current - requested <= 5)
}

/// Return the last partial picker page when the bounded raw API scan ends.
/// This is not evidence that the upstream catalogue is exhausted, so callers
/// must not cache the result as an authoritative end-of-catalogue page.
fn final_partial_release_page(
    requested_page: usize,
    next_page: usize,
    pending: Vec<Value>,
) -> Option<Value> {
    if requested_page == next_page && !pending.is_empty() {
        Some(Value::Array(pending))
    } else {
        None
    }
}

fn release_catalog_matches(item: &Value, canon: &str, include_prerelease: bool) -> bool {
    (include_prerelease
        || !item
            .get("prerelease")
            .and_then(Value::as_bool)
            .unwrap_or(false))
        && (canon != "tachyon"
            || is_tachyon_v2_or_newer(item.get("tag").and_then(Value::as_str).unwrap_or("")))
}

#[cfg(test)]
mod release_catalog_pagination_tests {
    use super::*;

    fn items(start: usize, end: usize) -> impl Iterator<Item = Value> {
        (start..end).map(|id| json!({"id": id}))
    }

    #[test]
    fn complete_pages_from_one_response_are_reusable() {
        let mut pending = Vec::new();
        let pages = append_release_pages(items(0, 24), 5, &mut pending);
        assert_eq!(pages.len(), 4);
        assert_eq!(pages[1], items(5, 10).collect::<Vec<_>>());
        assert_eq!(pending, items(20, 24).collect::<Vec<_>>());
    }

    #[test]
    fn sparse_responses_do_not_skip_partial_windows() {
        let mut pending = Vec::new();
        assert!(append_release_pages(items(0, 2), 5, &mut pending).is_empty());
        assert!(append_release_pages(items(2, 4), 5, &mut pending).is_empty());
        let pages = append_release_pages(items(4, 12), 5, &mut pending);
        assert_eq!(
            pages,
            vec![items(0, 5).collect::<Vec<_>>(), items(5, 10).collect()]
        );
        assert_eq!(pending, items(10, 12).collect::<Vec<_>>());
    }

    #[test]
    fn cache_prefetch_is_bounded_and_skips_one_item_callers() {
        assert!(should_cache_release_page(1, 1, 1));
        assert!(!should_cache_release_page(1, 2, 1));
        assert!(should_cache_release_page(1, 4, 5));
        assert!(!should_cache_release_page(1, 7, 5));
        assert!(!should_cache_release_page(4, 3, 5));
    }

    #[test]
    fn raw_page_cap_returns_the_final_partial_picker_page_only() {
        let eligible_before_last_page = items(0, 270);
        let mut pending = Vec::new();
        let mut next_page = 1;
        for chunk in eligible_before_last_page.collect::<Vec<_>>().chunks(30) {
            for complete in append_release_pages(chunk.iter().cloned(), 5, &mut pending) {
                assert_eq!(complete.len(), 5);
                next_page += 1;
            }
        }
        let last_raw_page = items(270, 299);
        for complete in append_release_pages(last_raw_page, 5, &mut pending) {
            assert_eq!(complete.len(), 5);
            next_page += 1;
        }
        assert_eq!(next_page, 60);
        assert_eq!(pending.len(), 4);
        assert_eq!(
            final_partial_release_page(60, next_page, pending.clone()),
            Some(Value::Array(pending.clone()))
        );
        assert_eq!(
            final_partial_release_page(61, next_page, pending.clone()),
            None
        );
        assert_eq!(final_partial_release_page(60, next_page, Vec::new()), None);
    }

    #[test]
    fn filtering_applies_before_windows() {
        let raw = [
            json!({"tag_name":"v2.0.0-rc.5", "prerelease":true}),
            json!({"tag_name":"1.8.8"}),
            json!({"tag_name":"v2.0.0", "draft":true}),
            json!({"tag_name":"v2.0.0"}),
            json!({"tag_name":"v2.0.1"}),
        ];
        let mut pending = Vec::new();
        let pages = append_release_pages(
            raw.iter()
                .filter(|r| !r.get("draft").and_then(Value::as_bool).unwrap_or(false))
                .filter_map(map_github_release_to_item)
                .filter(|item| release_catalog_matches(item, "tachyon", false)),
            2,
            &mut pending,
        );
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0][0]["tag"], "v2.0.0");
        assert_eq!(pages[0][1]["tag"], "v2.0.1");
        assert!(pending.is_empty());
    }
}

pub async fn list_releases(
    core: &Arc<CoreManager>,
    raw_comp: &str,
    count: usize,
    page: usize,
) -> Value {
    let Some(canon) = resolve_known_component(raw_comp) else {
        return json!([]);
    };
    ensure_runtime_dirs();
    let per_page = count.clamp(1, 30);
    let page = page.max(1);
    let Some(offset) = (page - 1).checked_mul(per_page) else {
        return json!([]);
    };
    let channel = {
        core.state
            .data
            .read()
            .await
            .settings
            .component_update_channel
            .clone()
    };
    let cur_ver = if canon == "tachyon" {
        store::TACHYON_VERSION.to_string()
    } else {
        current_component_version(core, canon).await
    };
    let include_prerelease =
        resolve_component_include_prerelease(&channel, &cur_ver, store::TACHYON_VERSION);
    let channel_norm = normalize_update_channel(&channel);
    let repo = component_repo(canon);
    let repo_key = format!("{:x}", Sha256::digest(repo.as_bytes()));
    let page_cache_path = |n: usize| {
        releases_cache_dir().join(format!(
            "v3_{canon}_{repo_key}_{channel_norm}_{include_prerelease}_{per_page}_{n}.json"
        ))
    };
    let cache_path = page_cache_path(page);
    let now = store::unix_now_secs();
    if let Ok(meta) = std::fs::metadata(&cache_path)
        && let Ok(mod_t) = meta.modified()
        && let Ok(age) = SystemTime::now().duration_since(mod_t)
        && (age.as_secs() as i64) < RELEASES_CACHE_TTL_SECS
        && let Ok(raw) = std::fs::read_to_string(&cache_path)
        && let Ok(val) = serde_json::from_str::<Value>(&raw)
        && val.is_array()
    {
        return val;
    }

    let proxy = resolve_component_proxy(core).await;
    let atom_url = format!("https://github.com/{repo}/releases.atom");
    // Keep requests bounded. Cache nearby complete picker pages from the same
    // response, so Next need not fetch the same raw page again. Do not prefetch
    // one-item pages used by the status checker.
    let rest_fut = tokio::time::timeout(Duration::from_secs(20), async {
        const RAW_PAGE_SIZE: usize = 15;
        const MAX_RAW_PAGES: usize = 10;
        let mut collected = Vec::new();
        let mut exhausted = false;
        let min_needed = offset + per_page + 10;
        for raw_page in 1..=MAX_RAW_PAGES {
            let api_url = format!(
                "https://api.github.com/repos/{repo}/releases?per_page={RAW_PAGE_SIZE}&page={raw_page}"
            );
            let bytes = fetch_github_no_cache(core, &api_url, 15, proxy.as_deref(), true)
                .await
                .ok()?;
            let raw_list: Vec<Value> = serde_json::from_slice(&bytes).ok()?;
            let is_last = raw_list.len() < RAW_PAGE_SIZE;
            collected.extend(
                raw_list
                    .iter()
                    .filter(|r| !r.get("draft").and_then(Value::as_bool).unwrap_or(false))
                    .filter_map(map_github_release_to_item)
                    .filter(|item| release_catalog_matches(item, canon, include_prerelease)),
            );
            if is_last {
                exhausted = true;
                break;
            }
            if collected.len() >= min_needed {
                break;
            }
        }
        sort_release_items_desc(&mut collected);
        let mut pending = Vec::new();
        let complete = append_release_pages(collected, per_page, &mut pending);
        let full_pages = complete.len();
        let mut selected = None;
        for (idx, items) in complete.into_iter().enumerate() {
            let picker_page = idx + 1;
            let out = Value::Array(items);
            if !(page == 1 && picker_page == 1)
                && should_cache_release_page(page, picker_page, per_page)
                && let Ok(raw) = serde_json::to_string(&out)
            {
                let _ = std::fs::write(page_cache_path(picker_page), raw);
            }
            if picker_page == page {
                selected = Some(out);
            }
        }
        if selected.is_some() {
            return selected;
        }
        let next_page = full_pages + 1;
        if exhausted {
            let out =
                final_partial_release_page(page, next_page, pending).unwrap_or_else(|| json!([]));
            if page > 1
                && let Ok(raw) = serde_json::to_string(&out)
            {
                let _ = std::fs::write(&cache_path, raw);
            }
            return Some(out);
        }
        final_partial_release_page(page, next_page, pending)
    });

    if page == 1 {
        let atom_fut = tokio::time::timeout(
            Duration::from_secs(12),
            fetch_github_no_cache(core, &atom_url, 10, proxy.as_deref(), false),
        );
        let (rest_res, atom_res) = tokio::join!(rest_fut, atom_fut);
        let mut atom_matched: Vec<Value> = match atom_res {
            Ok(Ok(atom_bytes)) => {
                let xml = String::from_utf8_lossy(&atom_bytes);
                parse_releases_atom(&xml, &repo)
                    .into_iter()
                    .filter(|item| release_catalog_matches(item, canon, include_prerelease))
                    .collect()
            }
            _ => Vec::new(),
        };
        sort_release_items_desc(&mut atom_matched);
        if let Ok(Some(Value::Array(rest_items))) = rest_res {
            let merged_vec = merge_atom_fresh_releases(rest_items, atom_matched, per_page);
            if let Some(top_item) = merged_vec.first() {
                sync_check_cache_with_fresher_release_in(
                    &check_cache_dir(),
                    canon,
                    top_item,
                    &cur_ver,
                    channel_norm,
                    include_prerelease,
                    now,
                );
            }
            let merged = Value::Array(merged_vec);
            if !merged.as_array().is_some_and(Vec::is_empty)
                && let Ok(raw) = serde_json::to_string(&merged)
            {
                let _ = std::fs::write(&cache_path, raw);
            }
            return merged;
        }
        if !atom_matched.is_empty() {
            if let Some(top_item) = atom_matched.first() {
                sync_check_cache_with_fresher_release_in(
                    &check_cache_dir(),
                    canon,
                    top_item,
                    &cur_ver,
                    channel_norm,
                    include_prerelease,
                    now,
                );
            }
            return Value::Array(atom_matched.into_iter().take(per_page).collect());
        }
    } else {
        if let Ok(Some(out)) = rest_fut.await {
            return out;
        }
        // Fallback without GitHub REST API rate limits: Atom feed on github.com.
        if let Ok(Ok(atom_bytes)) = tokio::time::timeout(
            Duration::from_secs(12),
            fetch_github_no_cache(core, &atom_url, 10, proxy.as_deref(), false),
        )
        .await
        {
            let xml = String::from_utf8_lossy(&atom_bytes);
            let mut parsed: Vec<Value> = parse_releases_atom(&xml, &repo)
                .into_iter()
                .filter(|item| release_catalog_matches(item, canon, include_prerelease))
                .collect();
            sort_release_items_desc(&mut parsed);
            let parsed: Vec<Value> = parsed.into_iter().skip(offset).take(per_page).collect();
            // An Atom feed is a limited recent history, not proof of exhaustion.
            // Do not cache it as an authoritative REST page.
            if parsed.len() == per_page {
                return Value::Array(parsed);
            }
        }
        return json!({"error": "release catalog page unavailable"});
    }

    // Fallback: return local build entry so dropdown never crashes UI when offline/private repo.
    let cur = current_component_version(core, canon).await;
    let disp = component_display_name(canon);
    let fallback_tag = if cur.starts_with('v') {
        cur.clone()
    } else {
        format!("v{cur}")
    };
    let _ = now;
    json!([
        {
            "tag": fallback_tag,
            "version": cur.trim_start_matches(['v', 'V']),
            "name": format!("{disp} v{}", cur.trim_start_matches(['v', 'V'])),
            "published": "",
            "published_at": "",
            "prerelease": split_version_parts(&cur).1.is_some(),
            "release_url": format!("https://github.com/{repo}/releases"),
            "body": if canon == "tachyon" {
                "Локальная pure-Rust сборка Tachyon (репозиторий релизов недоступен или не опубликован)."
            } else {
                "Список релизов временно недоступен; отображается текущая установленная версия."
            }
        }
    ])
}

fn select_target_asset_with_env(
    assets: &[Value],
    canon: &str,
    arch_kws: &[&str],
    prefer_ext: &str,
    edition: &str,
    is_entware: bool,
) -> Option<(String, String)> {
    if is_entware {
        match canon {
            "tachyon" => select_entware_tachyon_asset_for_edition(assets, arch_kws, edition),
            "sing_box" => select_entware_core_asset_for_edition(assets, arch_kws, edition),
            _ => select_release_asset_for_edition(assets, arch_kws, edition),
        }
    } else {
        select_openwrt_package_asset_for_edition(assets, arch_kws, prefer_ext, edition)
    }
}

fn select_target_asset_for_component(
    assets: &[Value],
    canon: &str,
    arch_kws: &[&str],
    edition: &str,
) -> Option<(String, String)> {
    select_target_asset_with_env(
        assets,
        canon,
        arch_kws,
        preferred_openwrt_pkg_ext(),
        edition,
        crate::platform::is_entware(),
    )
}

fn release_has_asset_for_target_with_env(
    rel: &Value,
    canon: &str,
    arch_kws: &[&str],
    prefer_ext: &str,
    edition: &str,
    is_entware: bool,
) -> bool {
    let Some(assets) = rel.get("assets").and_then(Value::as_array) else {
        return true;
    };
    select_target_asset_with_env(assets, canon, arch_kws, prefer_ext, edition, is_entware).is_some()
}

fn release_has_asset_for_target(
    rel: &Value,
    canon: &str,
    arch_kws: &[&str],
    edition: &str,
) -> bool {
    release_has_asset_for_target_with_env(
        rel,
        canon,
        arch_kws,
        preferred_openwrt_pkg_ext(),
        edition,
        crate::platform::is_entware(),
    )
}

pub fn pick_best_release(
    releases: &[Value],
    include_prerelease: bool,
    require_tachyon_v2: bool,
) -> Option<Value> {
    pick_best_release_filtered(releases, include_prerelease, require_tachyon_v2, |_| true)
}

pub fn pick_best_ready_release(
    releases: &[Value],
    include_prerelease: bool,
    require_tachyon_v2: bool,
    canon: &str,
    arch_kws: &[&str],
    edition: &str,
) -> Option<Value> {
    pick_best_release_filtered(releases, include_prerelease, require_tachyon_v2, |rel| {
        release_has_asset_for_target(rel, canon, arch_kws, edition)
    })
}

fn pick_best_release_filtered<F>(
    releases: &[Value],
    include_prerelease: bool,
    require_tachyon_v2: bool,
    extra_pred: F,
) -> Option<Value>
where
    F: Fn(&Value) -> bool,
{
    let mut best: Option<(String, Value)> = None;
    for rel in releases {
        if !release_matches_policy(rel, include_prerelease, require_tachyon_v2) || !extra_pred(rel)
        {
            continue;
        }
        let tag = release_tag_str(rel);
        let ver = tag.trim_start_matches(['v', 'V']).to_string();
        let take = match &best {
            None => true,
            Some((best_ver, _)) => compare_versions(best_ver, &ver) == std::cmp::Ordering::Less,
        };
        if take {
            best = Some((ver, rel.clone()));
        }
    }
    best.map(|(_, val)| val)
}

#[cfg(test)]
pub fn pick_best_tachyon_v2_release(releases: &[Value], include_prerelease: bool) -> Option<Value> {
    pick_best_release(releases, include_prerelease, true)
}

async fn build_release_json_from_atom_entry(
    core: &Arc<CoreManager>,
    repo: &str,
    resolved_tag: &str,
    picked_entry: Option<&Value>,
    proxy: Option<&str>,
) -> Value {
    let assets_url = format!("https://github.com/{repo}/releases/expanded_assets/{resolved_tag}");
    let assets = match fetch_github_no_cache(core, &assets_url, 15, proxy, false).await {
        Ok(b) => parse_expanded_assets_html(&String::from_utf8_lossy(&b), repo, resolved_tag),
        Err(_) => Vec::new(),
    };
    let prerelease = picked_entry
        .and_then(|e| e.get("prerelease").and_then(Value::as_bool))
        .unwrap_or_else(|| split_version_parts(resolved_tag).1.is_some());

    json!({
        "tag_name": resolved_tag,
        "name": picked_entry
            .and_then(|e| e.get("name").and_then(Value::as_str))
            .unwrap_or(resolved_tag),
        "prerelease": prerelease,
        "html_url": format!("https://github.com/{repo}/releases/tag/{resolved_tag}"),
        "body": picked_entry
            .and_then(|e| e.get("body").and_then(Value::as_str))
            .unwrap_or(""),
        "published_at": picked_entry
            .and_then(|e| e.get("published_at").and_then(Value::as_str))
            .unwrap_or(""),
        "assets": assets,
    })
}

fn expand_tag_candidates(raw_tag: &str) -> Vec<String> {
    let clean = raw_tag.trim();
    if clean.is_empty() {
        return Vec::new();
    }
    let mut out = vec![clean.to_string()];
    let bare = clean.trim_start_matches(['v', 'V']);
    if clean == bare {
        out.push(format!("v{bare}"));
    } else if !bare.is_empty() {
        out.push(bare.to_string());
    }
    out
}

fn normalize_release_tag(raw: Option<&str>) -> Option<&str> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("latest"))
}

async fn fetch_component_release_json(
    core: &Arc<CoreManager>,
    canon: &str,
    repo: &str,
    tag: Option<&str>,
    proxy: Option<&str>,
) -> anyhow::Result<Value> {
    let is_tachyon_self = canon == "tachyon";
    let channel = {
        core.state
            .data
            .read()
            .await
            .settings
            .component_update_channel
            .clone()
    };
    let cur_ver = if is_tachyon_self {
        store::TACHYON_VERSION.to_string()
    } else {
        current_component_version(core, canon).await
    };
    let include_prerelease =
        resolve_component_include_prerelease(&channel, &cur_ver, store::TACHYON_VERSION);
    let target_edition = resolve_target_edition_for_component(core, canon).await;
    let arch_kws = detect_arch_keywords();
    let wanted_tag = normalize_release_tag(tag);
    let atom_url = format!("https://github.com/{repo}/releases.atom");

    if let Some(clean) = wanted_tag {
        for cand in expand_tag_candidates(clean) {
            let url = format!("https://api.github.com/repos/{repo}/releases/tags/{cand}");
            if let Ok(bytes) = fetch_github_no_cache(core, &url, 12, proxy, true).await
                && let Ok(val) = serde_json::from_slice::<Value>(&bytes)
                && val.get("tag_name").is_some()
            {
                return Ok(val);
            }
        }

        // Fallback without GitHub REST API rate limits: Atom feed + expanded_assets fragment.
        let atom_bytes = fetch_github_no_cache(core, &atom_url, 12, proxy, false).await?;
        let atom_xml = String::from_utf8_lossy(&atom_bytes);
        let entries = parse_releases_atom(&atom_xml, repo);
        let picked_entry = entries
            .iter()
            .find(|e| {
                let t = e.get("tag").and_then(Value::as_str).unwrap_or("");
                let v = e.get("version").and_then(Value::as_str).unwrap_or("");
                t.eq_ignore_ascii_case(clean)
                    || v.eq_ignore_ascii_case(clean.trim_start_matches(['v', 'V']))
            })
            .cloned();
        let resolved_tag = picked_entry
            .as_ref()
            .and_then(|e| e.get("tag").and_then(Value::as_str))
            .filter(|s| !s.is_empty())
            .unwrap_or(clean)
            .to_string();
        return Ok(build_release_json_from_atom_entry(
            core,
            repo,
            &resolved_tag,
            picked_entry.as_ref(),
            proxy,
        )
        .await);
    }

    let (atom_best, mut rest_best) = if include_prerelease {
        let list_url = format!("https://api.github.com/repos/{repo}/releases?per_page=15");
        let (atom_res, list_res) = tokio::join!(
            fetch_github_no_cache(core, &atom_url, 10, proxy, false),
            fetch_github_no_cache(core, &list_url, 15, proxy, true),
        );
        let atom_best = match atom_res {
            Ok(atom_bytes) => {
                let atom_xml = String::from_utf8_lossy(&atom_bytes);
                let entries = parse_releases_atom(&atom_xml, repo);
                pick_best_release(&entries, true, is_tachyon_self)
            }
            Err(_) => None,
        };
        let rest_best = match list_res {
            Ok(bytes) => serde_json::from_slice::<Vec<Value>>(&bytes)
                .ok()
                .and_then(|list| {
                    pick_best_ready_release(
                        &list,
                        true,
                        is_tachyon_self,
                        canon,
                        &arch_kws,
                        &target_edition,
                    )
                }),
            Err(_) => None,
        };
        (atom_best, rest_best)
    } else {
        let latest_url = format!("https://api.github.com/repos/{repo}/releases/latest");
        let (atom_res, latest_res) = tokio::join!(
            fetch_github_no_cache(core, &atom_url, 10, proxy, false),
            fetch_github_no_cache(core, &latest_url, 10, proxy, true),
        );
        let atom_best = match atom_res {
            Ok(atom_bytes) => {
                let atom_xml = String::from_utf8_lossy(&atom_bytes);
                let entries = parse_releases_atom(&atom_xml, repo);
                pick_best_release(&entries, false, is_tachyon_self)
            }
            Err(_) => None,
        };
        let mut rest_best = None;
        if let Ok(bytes) = latest_res
            && let Ok(val) = serde_json::from_slice::<Value>(&bytes)
            && release_matches_policy(&val, false, is_tachyon_self)
            && release_has_asset_for_target(&val, canon, &arch_kws, &target_edition)
        {
            rest_best = Some(val);
        }
        (atom_best, rest_best)
    };

    if let Some(atom_tag) = atom_best
        .as_ref()
        .map(release_tag_str)
        .filter(|s| !s.is_empty())
    {
        let atom_ver = atom_tag.trim_start_matches(['v', 'V']);
        let need_tag_fetch = rest_best.as_ref().is_none_or(|r| {
            let rest_ver = release_tag_str(r).trim_start_matches(['v', 'V']);
            rest_ver.is_empty() || compare_versions(rest_ver, atom_ver) == std::cmp::Ordering::Less
        });
        if need_tag_fetch {
            let tag_url = format!("https://api.github.com/repos/{repo}/releases/tags/{atom_tag}");
            if let Ok(bytes) = fetch_github_no_cache(core, &tag_url, 10, proxy, true).await
                && let Ok(val) = serde_json::from_slice::<Value>(&bytes)
                && release_matches_policy(&val, include_prerelease, is_tachyon_self)
                && release_has_asset_for_target(&val, canon, &arch_kws, &target_edition)
            {
                rest_best = Some(val);
            }
        }
    }

    if rest_best.is_none() {
        for (per_page, timeout_secs) in [(15usize, 15u64), (30usize, 18u64)] {
            let list_url =
                format!("https://api.github.com/repos/{repo}/releases?per_page={per_page}");
            if let Ok(bytes) =
                fetch_github_no_cache(core, &list_url, timeout_secs, proxy, true).await
                && let Ok(list) = serde_json::from_slice::<Vec<Value>>(&bytes)
                && let Some(best) = pick_best_ready_release(
                    &list,
                    include_prerelease,
                    is_tachyon_self,
                    canon,
                    &arch_kws,
                    &target_edition,
                )
            {
                rest_best = Some(best);
                break;
            }
        }
    }

    match pick_fresher_release_candidate(rest_best, atom_best) {
        Some((val, false)) => Ok(val),
        Some((picked_entry, true)) => {
            let resolved_tag = release_tag_str(&picked_entry).to_string();
            if resolved_tag.is_empty() {
                anyhow::bail!("Не найден релиз в Atom-ленте {repo}");
            }
            Ok(build_release_json_from_atom_entry(
                core,
                repo,
                &resolved_tag,
                Some(&picked_entry),
                proxy,
            )
            .await)
        }
        None => {
            if is_tachyon_self {
                anyhow::bail!("В репозитории {repo} нет релиза Tachyon 2.x для текущего канала");
            }
            anyhow::bail!("В репозитории {repo} нет доступного релиза для текущего канала");
        }
    }
}

async fn perform_check_update(core: &Arc<CoreManager>, canon: &str, job_id: Option<&str>) -> Value {
    invalidate_releases_cache_for_component(canon);
    let disp = component_display_name(canon);
    let current = current_component_version(core, canon).await;
    let channel_norm = {
        let ch = &core
            .state
            .data
            .read()
            .await
            .settings
            .component_update_channel;
        normalize_update_channel(ch)
    };
    let include_prerelease =
        resolve_component_include_prerelease(channel_norm, &current, store::TACHYON_VERSION);
    let target_edition = resolve_target_edition_for_component(core, canon).await;
    let installed_edition = resolve_installed_edition_for_component(core, canon).await;
    let repo = component_repo(canon);
    let proxy = resolve_component_proxy(core).await;
    let now = store::unix_now_secs();
    if let Some(jid) = job_id {
        append_job_log(
            jid,
            Some("checking"),
            &format!("[INFO] Получение метаданных для {disp} (текущая версия: {current})..."),
        );
    }

    match fetch_component_release_json(core, canon, &repo, None, proxy.as_deref()).await {
        Ok(rel) => {
            let tag = rel
                .get("tag_name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let latest = tag.trim_start_matches(['v', 'V']).to_string();
            let is_latest_prerelease = rel
                .get("prerelease")
                .and_then(Value::as_bool)
                .unwrap_or_else(|| split_version_parts(&latest).1.is_some());
            let release_url = rel
                .get("html_url")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let release_notes = rel
                .get("body")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let (local_sha, local_fp) = resolve_local_build_identity(core, canon, &current);
            let (remote_sha, remote_fp) = resolve_remote_build_identity_for_edition(
                core,
                &repo,
                tag,
                &rel,
                proxy.as_deref(),
                &target_edition,
            )
            .await;
            let arch_kws = detect_arch_keywords();
            let has_ready_assets =
                release_has_asset_for_target(&rel, canon, &arch_kws, &target_edition);
            let mut status = classify_version_status(&current, &latest);
            if status == "latest"
                && (target_edition != installed_edition
                    || same_release_build_differs(&local_sha, &remote_sha, &local_fp, &remote_fp))
            {
                status = "outdated_same_release";
            }
            if !has_ready_assets {
                status = "latest";
            }
            if status == "outdated_same_release" && target_edition == installed_edition {
                let assets = rel
                    .get("assets")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                if let Some((asset_name, _)) =
                    select_target_asset_for_component(assets, canon, &arch_kws, &target_edition)
                {
                    let remote_asset_digest = extract_release_asset_digest(assets, &asset_name);
                    let data_dir = snapshots::data_dir_for_state(&core.state);
                    let installed_entry =
                        read_installed_build_entry_full(&data_dir, canon, &current);
                    let installed_bin_path = if canon == "tachyon" {
                        resolve_tachyon_self_bin_path()
                    } else {
                        let core_bin_cfg =
                            core.state.data.read().await.settings.core_bin_path.clone();
                        if !core_bin_cfg.trim().is_empty() {
                            PathBuf::from(core_bin_cfg.trim())
                        } else {
                            crate::platform::paths().bin_dir.join("tachyon-core")
                        }
                    };
                    if is_same_artifact_already_installed(
                        &installed_entry,
                        remote_asset_digest.as_deref(),
                        Some(&installed_bin_path),
                    ) {
                        status = "latest";
                        if let Some(jid) = job_id {
                            append_job_log(
                                jid,
                                Some("checking"),
                                "[INFO] Метаданные релиза указывают на новую сборку, но пакет для этой архитектуры ещё не обновлён (SHA-256 совпадает с установленным)",
                            );
                        }
                    }
                }
            }
            let msg =
                format_check_update_msg(disp, status, &current, &latest, &local_sha, &remote_sha);
            if let Some(jid) = job_id {
                append_job_log(jid, Some("completed"), &format!("[OK] {msg}"));
            }
            let mut payload = json!({
                "success": true,
                "running": false,
                "completed": true,
                "kind": "component",
                "job_id": job_id.unwrap_or(""),
                "component": public_component_name(canon),
                "action": "check_update",
                "edition": installed_edition,
                "target_edition": target_edition,
                "update_channel": channel_norm,
                "include_prerelease": include_prerelease,
                "prerelease": is_latest_prerelease,
                "message": msg,
                "current_version": current,
                "latest_version": latest,
                "latest_tag": tag,
                "release_url": release_url,
                "release_notes": release_notes,
                "changed": is_update_available_status(status),
                "status": status,
                "exit_code": 0,
                "updated_at": now,
            });
            attach_build_metadata(&mut payload, &local_sha, &remote_sha, &local_fp, &remote_fp);
            if status == "outdated_same_release" {
                let compare_url = build_github_compare_url(&repo, &local_sha, &remote_sha);
                if !compare_url.is_empty() {
                    if let Some(map) = payload.as_object_mut() {
                        map.set_val("compare_url", json!(compare_url));
                    }
                    let api_url = format!(
                        "https://api.github.com/repos/{repo}/compare/{}...{}",
                        local_sha.trim(),
                        remote_sha.trim()
                    );
                    if let Ok(bytes) =
                        fetch_github_no_cache(core, &api_url, 6, proxy.as_deref(), true).await
                        && let Some(parsed) =
                            parse_github_compare_payload(&bytes, &repo, &local_sha, &remote_sha)
                    {
                        if let Some(map) = payload.as_object_mut() {
                            if let Some(u) = parsed
                                .get("compare_url")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                            {
                                map.set_val("compare_url", json!(u));
                            }
                            if let Some(commits) = parsed.get("commits").cloned() {
                                map.set_val("compare_commits", commits);
                            }
                            if let Some(total) = parsed.get("total_commits").cloned() {
                                map.set_val("compare_total_commits", total);
                            }
                        }
                        if let Some(jid) = job_id
                            && let Some(commits) = parsed.get("commits").and_then(Value::as_array)
                        {
                            for c in commits.iter().take(5) {
                                let c_sha = c.get("sha").and_then(Value::as_str).unwrap_or("");
                                let c_msg = c.get("message").and_then(Value::as_str).unwrap_or("");
                                if !c_sha.is_empty() && !c_msg.is_empty() {
                                    append_job_log(jid, None, &format!("[INFO] {c_sha} {c_msg}"));
                                }
                            }
                        }
                    }
                }
            }
            if has_ready_assets {
                write_component_check_cache(canon, &payload);
            }
            payload
        }
        Err(e) => {
            let err_msg = format!("Не удалось проверить обновления для {disp}: {e}");
            if let Some(jid) = job_id {
                append_job_log(jid, Some("failed"), &format!("[ERR] {err_msg}"));
            }
            build_check_update_error_payload(canon, &current, err_msg, job_id, now)
        }
    }
}

fn is_ignored_extracted_artifact(lower_name: &str) -> bool {
    [
        ".tar.gz", ".tgz", ".zip", ".ipk", ".apk", ".sha256", ".sig", ".asc", ".js", ".po", ".pot",
        ".json", ".txt", ".md",
    ]
    .iter()
    .any(|ext| lower_name.ends_with(ext))
}

async fn find_extracted_binary(dir: &Path, expected_name: &str) -> Option<PathBuf> {
    for direct in [
        dir.join("usr").join("bin").join(expected_name),
        dir.join("bin").join(expected_name),
    ] {
        if direct.is_file() {
            return Some(direct);
        }
    }
    let mut stack = vec![dir.to_path_buf()];
    let mut prefix_match: Option<PathBuf> = None;
    let prefix = format!("{expected_name}-");
    while let Some(cur) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.is_file() {
                let rel_slash = p
                    .strip_prefix(dir)
                    .map(|r| r.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                if rel_slash.starts_with("etc/init.d/") || rel_slash.starts_with("etc/config/") {
                    continue;
                }
                let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
                let lower = name.to_ascii_lowercase();
                if is_ignored_extracted_artifact(&lower) {
                    continue;
                }
                if name == expected_name {
                    return Some(p);
                }
                if name.starts_with(&prefix) && prefix_match.is_none() {
                    prefix_match = Some(p);
                }
            }
        }
    }
    prefix_match
}

async fn run_tar_extract(
    tar_flag: &str,
    archive_path: &Path,
    dest_dir: &Path,
) -> Result<(), String> {
    let mut cmd = Command::new("tar");
    cmd.arg(tar_flag)
        .arg(archive_path)
        .arg("-C")
        .arg(dest_dir)
        .kill_on_drop(true);
    let out = tokio::time::timeout(Duration::from_secs(60), cmd.output()).await;
    match out {
        Ok(Ok(o)) if o.status.success() => Ok(()),
        Ok(Ok(o)) => {
            let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
            Err(format!("Ошибка tar {tar_flag}: {err}"))
        }
        Ok(Err(e)) => Err(format!("Не удалось запустить tar: {e}")),
        Err(_) => Err(format!("Таймаут распаковки архива tar {tar_flag} (60s)")),
    }
}

pub async fn extract_package_archive(archive_path: &Path, stage_dir: &Path) -> Result<(), String> {
    let lower = archive_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        return run_tar_extract("-xzf", archive_path, stage_dir).await;
    }
    if lower.ends_with(".ipk") {
        let outer_dir = stage_dir.join("_ipk_outer");
        let _ = std::fs::remove_dir_all(&outer_dir);
        std::fs::create_dir_all(&outer_dir)
            .map_err(|e| format!("Не удалось создать временный каталог ipk: {e}"))?;
        let extract_res = async {
            run_tar_extract("-xzf", archive_path, &outer_dir).await?;
            let (flag, data_archive) = [
                ("-xzf", outer_dir.join("data.tar.gz")),
                ("-xJf", outer_dir.join("data.tar.xz")),
                ("-xf", outer_dir.join("data.tar")),
            ]
            .into_iter()
            .find(|(_, p)| p.is_file())
            .ok_or_else(|| "Внутри .ipk не найден data.tar.gz".to_string())?;
            run_tar_extract(flag, &data_archive, stage_dir).await
        }
        .await;
        let _ = std::fs::remove_dir_all(&outer_dir);
        return extract_res;
    }
    if lower.ends_with(".apk") {
        let mut gzip_cmd = Command::new("gzip");
        gzip_cmd
            .arg("-dc")
            .arg(archive_path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut gzip_child = gzip_cmd
            .spawn()
            .map_err(|e| format!("Не удалось запустить gzip -dc: {e}"))?;

        let mut tar_cmd = Command::new("tar");
        tar_cmd
            .arg("-x")
            .arg("-C")
            .arg(stage_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut tar_child = tar_cmd
            .spawn()
            .map_err(|e| format!("Не удалось запустить tar -x: {e}"))?;

        let mut gzip_out = gzip_child
            .stdout
            .take()
            .ok_or_else(|| "Отсутствует stdout у gzip -dc".to_string())?;
        let mut gzip_err = gzip_child
            .stderr
            .take()
            .ok_or_else(|| "Отсутствует stderr у gzip -dc".to_string())?;
        let mut tar_in = tar_child
            .stdin
            .take()
            .ok_or_else(|| "Отсутствует stdin у tar -x".to_string())?;
        let mut tar_err = tar_child
            .stderr
            .take()
            .ok_or_else(|| "Отсутствует stderr у tar -x".to_string())?;

        let pipe_res = tokio::time::timeout(Duration::from_secs(60), async {
            let copy_fut = async {
                let res = tokio::io::copy(&mut gzip_out, &mut tar_in).await;
                drop(tar_in);
                res
            };
            let mut gz_err_buf = Vec::new();
            let mut tar_err_buf = Vec::new();
            let (copy_res, _, _) = tokio::join!(
                copy_fut,
                gzip_err.read_to_end(&mut gz_err_buf),
                tar_err.read_to_end(&mut tar_err_buf),
            );
            let gz_status = gzip_child.wait().await;
            let tar_status = tar_child.wait().await;
            (copy_res, gz_status, tar_status, gz_err_buf, tar_err_buf)
        })
        .await;

        return match pipe_res {
            Ok((copy_res, Ok(gz_st), Ok(tar_st), gz_err_buf, tar_err_buf)) => {
                if !gz_st.success() {
                    let msg = String::from_utf8_lossy(&gz_err_buf).trim().to_string();
                    return Err(format!("Ошибка gzip -dc для .apk: {msg}"));
                }
                if !tar_st.success() {
                    let msg = String::from_utf8_lossy(&tar_err_buf).trim().to_string();
                    return Err(format!("Ошибка tar -x для .apk: {msg}"));
                }
                if let Err(e) = copy_res {
                    return Err(format!("Ошибка передачи потока .apk в tar: {e}"));
                }
                Ok(())
            }
            Ok((_, Err(e), _, _, _)) => Err(format!("Ошибка ожидания gzip -dc: {e}")),
            Ok((_, _, Err(e), _, _)) => Err(format!("Ошибка ожидания tar -x: {e}")),
            Err(_) => Err("Таймаут распаковки пакета .apk (60s)".to_string()),
        };
    }
    Err(format!("Неподдерживаемый формат архива: {lower}"))
}

pub fn collect_staged_luci_sync_pairs(
    stage_dir: &Path,
    target_root: &Path,
) -> Vec<(PathBuf, PathBuf)> {
    let mut pairs = Vec::new();
    let mut stack = vec![stage_dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if !p.is_file() {
                continue;
            }
            let Ok(rel) = p.strip_prefix(stage_dir) else {
                continue;
            };
            let rel_slash = rel.to_string_lossy().replace('\\', "/");
            let dst_rel = if let Some(sub) = rel_slash.strip_prefix("htdocs/") {
                Some(format!("www/{sub}"))
            } else if rel_slash.starts_with("www/luci-static/resources/view/tachyon/")
                || rel_slash.starts_with("usr/share/tachyon/")
                || rel_slash.starts_with("usr/lib/lua/luci/")
                || rel_slash.starts_with("usr/share/luci/")
                || rel_slash.starts_with("usr/share/rpcd/")
                || rel_slash == "etc/init.d/tachyon"
                || rel_slash == "etc/hotplug.d/iface/99-tachyon-wan-monitor"
                || rel_slash == "www/cgi-bin/tachyon-sub"
            {
                Some(rel_slash)
            } else {
                None
            };
            if let Some(dst_str) = dst_rel {
                let mut dst = target_root.to_path_buf();
                for seg in dst_str.split('/').filter(|s| !s.is_empty()) {
                    dst.push(seg);
                }
                pairs.push((p, dst));
            }
        }
    }
    pairs.sort_by(|a, b| a.1.cmp(&b.1));
    pairs
}

fn clear_luci_tmp_caches() {
    if let Ok(entries) = std::fs::read_dir("/tmp") {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if name.to_string_lossy().starts_with("luci-indexcache") {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    if let Ok(entries) = std::fs::read_dir("/tmp/luci-modulecache") {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                let _ = std::fs::remove_dir_all(p);
            } else {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

fn prune_stale_staged_ui_files(ui_root: &Path, pairs: &[(PathBuf, PathBuf)]) -> usize {
    let mut kept = std::collections::HashSet::new();
    let mut has_index = false;
    let mut has_assets = false;
    let assets_dir = ui_root.join("assets");
    for (_, dst) in pairs {
        if let Ok(rel) = dst.strip_prefix(ui_root) {
            kept.insert(dst.clone());
            if rel == Path::new("index.html") || rel == Path::new("index.html.gz") {
                has_index = true;
            }
            if dst.starts_with(&assets_dir) {
                has_assets = true;
            }
        }
    }
    if !has_index || !has_assets {
        return 0;
    }
    let mut removed = 0usize;
    for sub in ["assets", "i18n"] {
        let dir = ui_root.join(sub);
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_file() && !kept.contains(&p) && std::fs::remove_file(&p).is_ok() {
                removed += 1;
            }
        }
    }
    removed
}

fn sync_staged_luci_assets_report(stage_dir: &Path, target_root: &Path) -> (usize, usize) {
    let pairs = collect_staged_luci_sync_pairs(stage_dir, target_root);
    let _ = prune_stale_staged_ui_files(&target_root.join("usr/share/tachyon/ui"), &pairs);
    let mut updated = 0usize;
    let mut failed = 0usize;
    for (src, dst) in pairs {
        let dst_slash = dst.to_string_lossy().replace('\\', "/");
        let mode = if dst_slash.ends_with("/etc/init.d/tachyon")
            || dst_slash.ends_with("/etc/hotplug.d/iface/99-tachyon-wan-monitor")
            || dst_slash.ends_with("/www/cgi-bin/tachyon-sub")
        {
            0o755
        } else {
            0o644
        };
        match std::fs::read(&src)
            .map_err(anyhow::Error::from)
            .and_then(|bytes| crypto_gen::write_bytes_with_mode_if_changed(&dst, &bytes, mode))
        {
            Ok(true) => updated += 1,
            Ok(false) => {}
            Err(e) => {
                failed += 1;
                eprintln!(
                    "[tachyon] updater failed to write UI asset {}: {e}",
                    dst.display()
                );
            }
        }
    }
    if updated > 0 && target_root == Path::new("/") {
        clear_luci_tmp_caches();
    }
    (updated, failed)
}

#[cfg(test)]
fn sync_staged_luci_assets(stage_dir: &Path, target_root: &Path) -> usize {
    sync_staged_luci_assets_report(stage_dir, target_root).0
}

pub fn collect_staged_entware_sync_pairs(
    stage_dir: &Path,
    paths: &crate::platform::PlatformPaths,
) -> Vec<(PathBuf, PathBuf)> {
    let mut pairs = Vec::new();
    let mut stack = vec![stage_dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if !p.is_file() {
                continue;
            }
            let Ok(rel) = p.strip_prefix(stage_dir) else {
                continue;
            };
            let rel_slash = rel.to_string_lossy().replace('\\', "/");
            let trimmed = rel_slash
                .trim_start_matches("./")
                .strip_prefix("opt/")
                .unwrap_or(rel_slash.trim_start_matches("./"));
            let mut dsts: Vec<PathBuf> = Vec::new();
            if let Some(sub) = trimmed.strip_prefix("share/tachyon/www/") {
                let mut out = paths.share_dir.join("www");
                for seg in sub.split('/').filter(|s| !s.is_empty()) {
                    out.push(seg);
                }
                dsts.push(out);
            } else if let Some(sub) = trimmed.strip_prefix("share/tachyon/hooks/") {
                let mut share_out = paths.share_dir.join("hooks");
                for seg in sub.split('/').filter(|s| !s.is_empty()) {
                    share_out.push(seg);
                }
                dsts.push(share_out);
                if let Some(ndm_sub) = sub.strip_prefix("ndm/")
                    && paths.ndm_dir.is_dir()
                {
                    let mut ndm_out = paths.ndm_dir.clone();
                    for seg in ndm_sub.split('/').filter(|s| !s.is_empty()) {
                        ndm_out.push(seg);
                    }
                    dsts.push(ndm_out);
                }
            } else if trimmed == "etc/init.d/S99tachyon" {
                dsts.push(paths.init_script.clone());
            } else if let Some(sub) = trimmed.strip_prefix("etc/ndm/") {
                let mut out = paths.ndm_dir.clone();
                for seg in sub.split('/').filter(|s| !s.is_empty()) {
                    out.push(seg);
                }
                dsts.push(out);
            }
            for target in dsts {
                pairs.push((p.clone(), target));
            }
        }
    }
    pairs.sort_by(|a, b| a.1.cmp(&b.1));
    pairs
}

fn set_unix_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
}

fn snapshot_existing_ndm_templates(
    share_dir: &Path,
) -> std::collections::BTreeMap<PathBuf, String> {
    let mut out = std::collections::BTreeMap::new();
    let base = share_dir.join("hooks/ndm");
    if !base.is_dir() {
        return out;
    }
    let mut stack = vec![base.clone()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.is_file()
                && let Ok(rel) = p.strip_prefix(&base)
                && let Ok(text) = std::fs::read_to_string(&p)
            {
                out.insert(rel.to_path_buf(), text);
            }
        }
    }
    out
}

fn sync_staged_entware_assets_report(
    stage_dir: &Path,
    paths: &crate::platform::PlatformPaths,
) -> (usize, usize) {
    let pairs = collect_staged_entware_sync_pairs(stage_dir, paths);
    let _ = prune_stale_staged_ui_files(&paths.share_dir.join("www/ui"), &pairs);
    let mut updated = 0usize;
    let mut failed = 0usize;
    let prev_ndm_templates = snapshot_existing_ndm_templates(&paths.share_dir);
    for (src, dst) in pairs {
        let dst_slash = dst.to_string_lossy().replace('\\', "/");
        let is_exec = dst == paths.init_script
            || dst_slash.ends_with(".sh")
            || dst_slash.contains("/etc/ndm/");
        match std::fs::read(&src) {
            Ok(mut bytes) => {
                if dst.starts_with(&paths.ndm_dir)
                    && let Ok(text) = std::str::from_utf8(&bytes)
                {
                    let rendered =
                        crate::net_stack_iptables::render_ndm_hook_for_root(text, &paths.root);
                    if dst.symlink_metadata().is_ok() {
                        let Ok(existing) = std::fs::read_to_string(&dst) else {
                            continue;
                        };
                        if existing == rendered {
                            set_unix_mode(&dst, 0o755);
                            continue;
                        }
                        let rel_ndm = dst.strip_prefix(&paths.ndm_dir).ok();
                        let prev_tpl =
                            rel_ndm.and_then(|r| prev_ndm_templates.get(r).map(String::as_str));
                        let rel_key = rel_ndm
                            .map(|r| r.to_string_lossy().replace('\\', "/"))
                            .unwrap_or_default();
                        if !crate::net_stack_iptables::is_unmodified_shipped_ndm_hook(
                            &existing,
                            &paths.root,
                            &rel_key,
                            prev_tpl,
                        ) {
                            eprintln!(
                                "[tachyon] preserving user-modified NDM hook during update: {}",
                                dst.display()
                            );
                            continue;
                        }
                    }
                    bytes = rendered.into_bytes();
                }
                match crate::platform::write_file_if_changed_durable(&dst, &bytes) {
                    Ok(changed) => {
                        if is_exec {
                            set_unix_mode(&dst, 0o755);
                        } else if changed {
                            set_unix_mode(&dst, 0o644);
                        }
                        if changed {
                            updated += 1;
                        }
                    }
                    Err(e) => {
                        failed += 1;
                        eprintln!(
                            "[tachyon] updater failed to write UI asset {}: {e}",
                            dst.display()
                        );
                    }
                }
            }
            Err(e) => {
                failed += 1;
                eprintln!(
                    "[tachyon] updater failed to read staged UI asset {}: {e}",
                    src.display()
                );
            }
        }
    }
    (updated, failed)
}

#[cfg(test)]
pub fn sync_staged_entware_assets(
    stage_dir: &Path,
    paths: &crate::platform::PlatformPaths,
) -> usize {
    sync_staged_entware_assets_report(stage_dir, paths).0
}

fn prepare_binary_durable<'a>(
    source: &Path,
    target: &'a Path,
) -> std::io::Result<Option<crate::platform::PendingWrite<'a>>> {
    use std::io::Write;
    let bytes = std::fs::read(source)?;
    if crate::platform::file_bytes_equal(target, &bytes) {
        set_unix_mode(target, 0o755);
        return Ok(None);
    }
    crate::platform::prepare_durable_write(target, |file| {
        file.write_all(&bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(std::fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    })
    .map(Some)
}

fn install_binary_durable(extracted_bin: &Path, target_bin: &Path) -> std::io::Result<()> {
    prepare_binary_durable(extracted_bin, target_bin)?.map_or(Ok(()), |write| write.commit())
}

fn restore_core_binary(data_dir: &Path, target: &Path, ram: Option<&Path>) -> anyhow::Result<()> {
    if let Some(copy) = ram {
        // The flash backup can be from an earlier release.
        if let Err(err) = atomic_swap_binary(copy, target) {
            if !is_enospc(&err) || !copy.is_file() {
                return Err(err.into());
            }
            // A small overlay may only fit one binary. Keep the RAM copy until recovery succeeds.
            std::fs::remove_file(target)?;
            atomic_swap_binary(copy, target)?;
        }
    } else {
        snapshots::rollback_binary(data_dir, "tachyon-core", target)?;
    }
    Ok(())
}

pub fn resolve_tachyon_self_bin_path() -> PathBuf {
    if let Ok(over) = std::env::var("TACHYON_BIN") {
        let trimmed = over.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    let default_bin = crate::platform::paths().bin_dir.join("tachyon");
    if default_bin.exists() || cfg!(target_os = "linux") {
        return default_bin;
    }
    std::env::current_exe().unwrap_or(default_bin)
}

fn format_exit_status_failure(status: std::process::ExitStatus) -> String {
    if let Some(code) = status.code() {
        return format!("Код выхода {code}");
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt as _;
        if let Some(sig) = status.signal() {
            let hint = match sig {
                4 => "SIGILL — несовместимые инструкции CPU (например VFP/NEON)",
                6 => "SIGABRT",
                9 => "SIGKILL — процесс завершён системой (возможна нехватка RAM/tmpfs)",
                11 => "SIGSEGV",
                15 => "SIGTERM",
                _ => "сигнал ОС",
            };
            return format!("Прервано сигналом {sig} ({hint})");
        }
    }
    "Код выхода None".to_string()
}

fn is_sigill_error_msg(err: &str) -> bool {
    err.contains("SIGILL") || err.contains("сигналом 4")
}

fn is_armv7_asset_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("armv7")
}

async fn run_command_checked(bin: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(bin)
        .args(args)
        .output()
        .await
        .map_err(|e| format!("Ошибка запуска {}: {e}", bin.display()))?;
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !out.status.success() {
        return Err(if !stderr.is_empty() {
            stderr
        } else if !stdout.is_empty() {
            stdout
        } else {
            format_exit_status_failure(out.status)
        });
    }
    Ok(if !stdout.is_empty() { stdout } else { stderr })
}

struct StagedRelease {
    stage_dir: PathBuf,
    archive_path: PathBuf,
    extracted_bin: PathBuf,
    target_ver: String,
    target_edition: String,
    release_url: String,
    release_notes: String,
    backup_enabled: bool,
    current: String,
    local_sha: String,
    remote_sha: String,
    remote_fingerprint: String,
    archive_sha256: String,
    bin_sha256: String,
    installed_commit_sha: String,
}

fn component_error_payload(
    canon: &str,
    action: &str,
    job_id: &str,
    current: &str,
    msg: String,
) -> Value {
    append_job_log(job_id, Some("failed"), &format!("[ERR] {msg}"));
    json!({
        "success": false,
        "running": false,
        "completed": true,
        "kind": "component",
        "job_id": job_id,
        "component": public_component_name(canon),
        "action": action,
        "message": msg,
        "current_version": current,
        "latest_version": current,
        "changed": false,
        "status": "",
        "exit_code": 1,
        "updated_at": store::unix_now_secs(),
    })
}

fn is_enospc(err: &std::io::Error) -> bool {
    err.kind() == std::io::ErrorKind::StorageFull || err.raw_os_error() == Some(28)
}

fn core_install_error(context: &str, err: &std::io::Error, target: &Path, source: &Path) -> String {
    if !is_enospc(err) {
        return format!("{context}: {err}");
    }
    *CORE_SPACE_FAILURE.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    let mut msg = format!(
        "{context}: недостаточно места для {} ({err}).",
        target.display()
    );
    if let Some(free) = query_available_space_bytes(target) {
        msg.push_str(&format!(" Свободно {:.1} МиБ.", free as f64 / 1048576.0));
    }
    if let Ok(meta) = source.metadata() {
        msg.push_str(&format!(
            " Размер файла {:.1} МиБ.",
            meta.len() as f64 / 1048576.0
        ));
    }
    format!(
        "{msg} Автоустановка отложена на {} ч. Повторить вручную можно сразу.",
        CORE_SPACE_BACKOFF.as_secs() / 3600
    )
}

pub(crate) fn should_write_flash_backup(
    avail_bytes: Option<u64>,
    cur_size: u64,
    new_size: u64,
    existing_backup_size: u64,
) -> bool {
    let Some(avail) = avail_bytes else {
        return true;
    };
    avail.saturating_add(existing_backup_size)
        >= cur_size
            .saturating_add(new_size)
            .saturating_add(2 * 1024 * 1024)
}

fn atomic_swap_binary(extracted_bin: &Path, target_bin: &Path) -> std::io::Result<()> {
    let tmp_swap = target_bin.with_extension("new");
    let res = (|| -> std::io::Result<()> {
        if let Some(parent) = target_bin.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::copy(extracted_bin, &tmp_swap)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp_swap, std::fs::Permissions::from_mode(0o755));
        }
        // Windows FlushFileBuffers needs a writable handle, not a read-only one.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&tmp_swap)?
            .sync_all()?;
        std::fs::rename(&tmp_swap, target_bin)?;
        #[cfg(unix)]
        crate::platform::sync_parent_dir(target_bin);
        Ok(())
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp_swap);
    }
    res
}

struct StageReleaseSpec<'a> {
    canon: &'a str,
    disp: &'a str,
    repo: &'a str,
    expected_bin_name: &'a str,
    version_check_args: &'a [&'a str],
    action: &'a str,
    tag_opt: Option<&'a str>,
    installed_bin_path: Option<&'a Path>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InstallPrecheckDecision {
    Proceed,
    AlreadyLatest,
    InstalledNewerDev,
}

pub(crate) fn evaluate_install_precheck(
    action: &str,
    current: &str,
    target_ver: &str,
    same_release_update: bool,
) -> InstallPrecheckDecision {
    if action == "reinstall" || action == "install_version" {
        return InstallPrecheckDecision::Proceed;
    }
    let clean_current = current.trim();
    let clean_target = target_ver.trim();
    if clean_current.is_empty()
        || clean_current.eq_ignore_ascii_case("not installed")
        || clean_current.eq_ignore_ascii_case("unknown")
        || clean_target.is_empty()
    {
        return InstallPrecheckDecision::Proceed;
    }
    match compare_versions(clean_current, clean_target) {
        std::cmp::Ordering::Greater => InstallPrecheckDecision::InstalledNewerDev,
        std::cmp::Ordering::Equal if !same_release_update => InstallPrecheckDecision::AlreadyLatest,
        _ => InstallPrecheckDecision::Proceed,
    }
}

pub(crate) fn resolve_effective_release_tag(
    action: &str,
    tag_opt: Option<&str>,
    current_version: &str,
) -> Option<String> {
    if let Some(tag) = normalize_release_tag(tag_opt) {
        return Some(tag.to_string());
    }
    if action != "reinstall" {
        return None;
    }
    let clean = current_version
        .split_whitespace()
        .next()
        .unwrap_or("")
        .trim()
        .trim_start_matches(['v', 'V']);
    if clean.is_empty()
        || clean == "0.0.0"
        || clean.eq_ignore_ascii_case("unknown")
        || clean.eq_ignore_ascii_case("not")
        || current_version.trim().eq_ignore_ascii_case("not installed")
    {
        return None;
    }
    Some(format!("v{clean}"))
}

#[allow(clippy::too_many_arguments)]
fn build_already_installed_skip_payload(
    canon: &str,
    action: &str,
    job_id: &str,
    installed_edition: &str,
    target_edition: &str,
    update_channel: &str,
    include_prerelease: bool,
    current: &str,
    target_ver: &str,
    tag: &str,
    release_url: &str,
    release_notes: &str,
    local_sha: &str,
    remote_sha: &str,
    local_fp: &str,
    remote_fp: &str,
    msg: String,
    now: i64,
) -> Value {
    append_job_log(job_id, Some("completed"), &format!("[OK] {msg}"));
    let mut ok = json!({
        "success": true,
        "running": false,
        "completed": true,
        "kind": "component",
        "job_id": job_id,
        "component": public_component_name(canon),
        "action": action,
        "edition": installed_edition,
        "target_edition": target_edition,
        "update_channel": update_channel,
        "include_prerelease": include_prerelease,
        "message": msg,
        "current_version": current,
        "latest_version": target_ver,
        "latest_tag": tag,
        "release_url": release_url,
        "release_notes": release_notes,
        "changed": false,
        "restart_scheduled": false,
        "status": "latest",
        "exit_code": 0,
        "updated_at": now,
    });
    attach_build_metadata(&mut ok, local_sha, remote_sha, local_fp, remote_fp);
    let mut cache_ok = ok.clone();
    cache_ok.set_bool("changed", false);
    cache_ok.set_bool("update_available", false);
    write_component_check_cache(canon, &cache_ok);
    invalidate_releases_cache_for_component(canon);
    ok
}

async fn stage_release_binary(
    core: &Arc<CoreManager>,
    job_id: &str,
    spec: &StageReleaseSpec<'_>,
) -> Result<StagedRelease, Value> {
    let StageReleaseSpec {
        canon,
        disp,
        repo,
        expected_bin_name,
        version_check_args,
        action,
        tag_opt,
        installed_bin_path,
    } = *spec;
    let now = store::unix_now_secs();
    let current = current_component_version(core, canon).await;
    let effective_tag = resolve_effective_release_tag(action, tag_opt, &current);
    let target_edition = resolve_target_edition_for_component(core, canon).await;
    let installed_edition = resolve_installed_edition_for_component(core, canon).await;
    let proxy = resolve_component_proxy(core).await;
    let (backup_enabled, mirror, update_channel) = {
        let d = core.state.data.read().await;
        (
            d.settings.component_backup_enabled || d.settings.safe_update_enabled,
            d.settings.github_mirror.clone(),
            d.settings.component_update_channel.clone(),
        )
    };
    let channel_norm = normalize_update_channel(&update_channel);
    let include_prerelease =
        resolve_component_include_prerelease(channel_norm, &current, store::TACHYON_VERSION);

    append_job_log(
        job_id,
        Some("checking"),
        &format!(
            "[INFO] Получение метаданных релиза {disp} ({}, edition={target_edition})...",
            effective_tag.as_deref().unwrap_or("latest")
        ),
    );
    let rel = fetch_component_release_json(
        core,
        canon,
        repo,
        effective_tag.as_deref(),
        proxy.as_deref(),
    )
    .await
    .map_err(|e| {
        component_error_payload(
            canon,
            action,
            job_id,
            &current,
            format!("Не удалось получить релиз {disp}: {e}"),
        )
    })?;

    let tag = rel
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let target_ver = tag.trim_start_matches(['v', 'V']).to_string();
    if canon == "tachyon"
        && let Err(msg) = check_legacy_major_upgrade_guard(&current, &target_ver)
    {
        return Err(component_error_payload(
            canon, action, job_id, &current, msg,
        ));
    }
    let release_url = rel
        .get("html_url")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let release_notes = rel
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let (local_sha, local_fp) = resolve_local_build_identity(core, canon, &current);
    let (remote_sha, remote_fp) = resolve_remote_build_identity_for_edition(
        core,
        repo,
        &tag,
        &rel,
        proxy.as_deref(),
        &target_edition,
    )
    .await;
    let edition_differs = target_edition != installed_edition;
    let same_release_update = edition_differs
        || (compare_versions(&current, &target_ver) == std::cmp::Ordering::Equal
            && same_release_build_differs(&local_sha, &remote_sha, &local_fp, &remote_fp));

    match evaluate_install_precheck(action, &current, &target_ver, same_release_update) {
        decision @ (InstallPrecheckDecision::AlreadyLatest
        | InstallPrecheckDecision::InstalledNewerDev) => {
            let is_dev = decision == InstallPrecheckDecision::InstalledNewerDev;
            let status = if is_dev { "dev" } else { "latest" };
            let msg = if is_dev {
                format!("{disp}: установлена сборка {current} (новее релиза {target_ver})")
            } else {
                format!("{disp} уже обновлён до версии {target_ver}")
            };
            append_job_log(job_id, Some("completed"), &format!("[OK] {msg}"));
            let mut ok = json!({
                "success": true,
                "running": false,
                "completed": true,
                "kind": "component",
                "job_id": job_id,
                "component": public_component_name(canon),
                "action": action,
                "edition": installed_edition,
                "target_edition": target_edition,
                "message": msg,
                "current_version": current,
                "latest_version": target_ver,
                "latest_tag": tag,
                "release_url": release_url,
                "release_notes": release_notes,
                "changed": false,
                "status": status,
                "exit_code": 0,
                "updated_at": now,
            });
            attach_build_metadata(&mut ok, &local_sha, &remote_sha, &local_fp, &remote_fp);
            let mut cache_ok = ok.clone();
            cache_ok.set_bool("changed", false);
            cache_ok.set_bool("update_available", false);
            write_component_check_cache(canon, &cache_ok);
            invalidate_releases_cache_for_component(canon);
            return Err(ok);
        }
        InstallPrecheckDecision::Proceed => {}
    }

    if edition_differs {
        append_job_log(
            job_id,
            Some("checking"),
            &format!(
                "[INFO] Переключение редакции {disp}: {installed_edition} -> {target_edition} ({target_ver})..."
            ),
        );
    } else if same_release_update {
        append_job_log(
            job_id,
            Some("checking"),
            &format!(
                "[INFO] Обнаружена новая сборка внутри релиза {target_ver}, выполняю обновление..."
            ),
        );
    } else if action == "install" {
        append_job_log(
            job_id,
            Some("checking"),
            &format!(
                "[INFO] Найдено обновление {disp}: {current} -> {target_ver}, начинаю установку..."
            ),
        );
    }

    let assets = rel
        .get("assets")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let arch_kws = detect_arch_keywords();
    let selected = select_target_asset_for_component(assets, canon, &arch_kws, &target_edition);
    let Some((asset_name, asset_url)) = selected else {
        return Err(component_error_payload(
            canon,
            action,
            job_id,
            &current,
            format!(
                "Не найден архив {disp} для архитектуры [{}] в релизе {tag}",
                arch_kws.join(", ")
            ),
        ));
    };

    let sums_manifest: Option<String> = if let Some(sums_url) = find_sha256sums_url(assets) {
        append_job_log(
            job_id,
            Some("verifying"),
            "[INFO] Загрузка контрольных сумм SHA256SUMS...",
        );
        let sums_bytes =
            fetch_url_with_mirror_and_proxy(core, &sums_url, &mirror, proxy.as_deref(), 20)
                .await
                .map_err(|e| {
                    component_error_payload(
                        canon,
                        action,
                        job_id,
                        &current,
                        format!("Не удалось загрузить SHA256SUMS для проверки: {e}"),
                    )
                })?;
        Some(String::from_utf8_lossy(&sums_bytes).into_owned())
    } else {
        None
    };

    let stage_dir = if cfg!(target_os = "linux") {
        crate::platform::paths()
            .runtime_tmpfs_dir
            .join(format!("update-{job_id}"))
    } else {
        std::env::temp_dir().join(format!("tachyon-update-{job_id}"))
    };

    let data_dir = snapshots::data_dir_for_state(&core.state);
    let installed_entry = read_installed_build_entry_full(&data_dir, canon, &current);
    let is_same_ver_install = action == "install"
        && !edition_differs
        && compare_versions(&current, &target_ver) == std::cmp::Ordering::Equal;

    let mut candidate_asset = (asset_name, asset_url);
    let mut allow_armv6_fallback = is_armv7_asset_name(&candidate_asset.0);

    if is_same_ver_install {
        let expected_asset_sha = sums_manifest
            .as_deref()
            .and_then(|m| extract_manifest_sha256(m, &candidate_asset.0))
            .or_else(|| extract_release_asset_digest(assets, &candidate_asset.0));
        if is_same_artifact_already_installed(
            &installed_entry,
            expected_asset_sha.as_deref(),
            installed_bin_path,
        ) {
            let short_hex = expected_asset_sha
                .as_deref()
                .map(|s| &s[..s.len().min(12)])
                .unwrap_or("");
            let msg = format!(
                "Архив {} (SHA-256 {short_hex}) уже установлен; обновление отложено до публикации новой сборки",
                candidate_asset.0
            );
            return Err(build_already_installed_skip_payload(
                canon,
                action,
                job_id,
                &installed_edition,
                &target_edition,
                channel_norm,
                include_prerelease,
                &current,
                &target_ver,
                &tag,
                &release_url,
                &release_notes,
                &local_sha,
                &remote_sha,
                &local_fp,
                &remote_fp,
                msg,
                now,
            ));
        }
    }

    let (archive_path, extracted_bin, ver_output, archive_sha) = loop {
        let (cur_asset_name, cur_asset_url) = candidate_asset.clone();
        append_job_log(
            job_id,
            Some("downloading"),
            &format!("[INFO] Скачивание {cur_asset_name}..."),
        );
        let archive_bytes =
            fetch_url_with_mirror_and_proxy(core, &cur_asset_url, &mirror, proxy.as_deref(), 90)
                .await
                .map_err(|e| {
                    component_error_payload(
                        canon,
                        action,
                        job_id,
                        &current,
                        format!("Ошибка загрузки {cur_asset_name}: {e}"),
                    )
                })?;
        if archive_bytes.is_empty() {
            return Err(component_error_payload(
                canon,
                action,
                job_id,
                &current,
                format!("Скачан пустой файл {cur_asset_name}"),
            ));
        }

        let effective_sums: String = if let Some(ref manifest) = sums_manifest {
            manifest.clone()
        } else if let Some(hex_digest) = assets.iter().find_map(|a| {
            if a.get("name").and_then(Value::as_str) == Some(cur_asset_name.as_str()) {
                a.get("digest")
                    .and_then(Value::as_str)
                    .and_then(|d| d.strip_prefix("sha256:"))
                    .map(str::trim)
                    .filter(|h| h.len() == 64 && h.chars().all(|c| c.is_ascii_hexdigit()))
            } else {
                None
            }
        }) {
            format!("{hex_digest}  {cur_asset_name}\n")
        } else {
            return Err(component_error_payload(
                canon,
                action,
                job_id,
                &current,
                format!("В релизе {tag} отсутствует файл контрольных сумм SHA256SUMS"),
            ));
        };

        let _ = std::fs::remove_dir_all(&stage_dir);
        if let Err(e) = std::fs::create_dir_all(&stage_dir) {
            return Err(component_error_payload(
                canon,
                action,
                job_id,
                &current,
                format!("Не удалось создать каталог распаковки: {e}"),
            ));
        }

        let cur_archive_path = stage_dir.join(&cur_asset_name);
        if let Err(e) = std::fs::write(&cur_archive_path, &archive_bytes) {
            let _ = std::fs::remove_dir_all(&stage_dir);
            return Err(component_error_payload(
                canon,
                action,
                job_id,
                &current,
                format!("Не удалось записать архив во временный каталог: {e}"),
            ));
        }
        let archive_sha = sha256_hex_bytes(&archive_bytes);
        drop(archive_bytes);

        append_job_log(
            job_id,
            Some("extracting"),
            "[INFO] Распаковка и проверка бинарного файла...",
        );
        let lower_asset = cur_asset_name.to_ascii_lowercase();
        let is_archive = lower_asset.ends_with(".tar.gz")
            || lower_asset.ends_with(".tgz")
            || lower_asset.ends_with(".ipk")
            || lower_asset.ends_with(".apk");
        let cur_extracted_bin = if is_archive {
            if let Err(err) = extract_package_archive(&cur_archive_path, &stage_dir).await {
                let _ = std::fs::remove_dir_all(&stage_dir);
                return Err(component_error_payload(
                    canon, action, job_id, &current, err,
                ));
            }
            let found = find_extracted_binary(&stage_dir, expected_bin_name).await;
            match found {
                Some(p) => p,
                None => {
                    let _ = std::fs::remove_dir_all(&stage_dir);
                    return Err(component_error_payload(
                        canon,
                        action,
                        job_id,
                        &current,
                        format!("В архиве не найден бинарный файл {expected_bin_name}"),
                    ));
                }
            }
        } else {
            cur_archive_path.clone()
        };

        {
            let bin_name = cur_extracted_bin
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&cur_asset_name);
            let mut candidates = vec![(cur_asset_name.as_str(), archive_sha.clone())];
            if bin_name != cur_asset_name {
                let Ok(bin_sha) = sha256_hex_file(&cur_extracted_bin) else {
                    let _ = std::fs::remove_dir_all(&stage_dir);
                    return Err(component_error_payload(
                        canon,
                        action,
                        job_id,
                        &current,
                        "Не удалось прочитать распакованный бинарный файл для проверки SHA-256"
                            .to_string(),
                    ));
                };
                candidates.push((bin_name, bin_sha));
            }
            match verify_sha256_for_candidates(&effective_sums, &candidates) {
                Ok(matched_hash) => append_job_log(
                    job_id,
                    Some("verifying"),
                    &format!("[OK] SHA-256 подтверждён: {matched_hash}"),
                ),
                Err(err) => {
                    let _ = std::fs::remove_dir_all(&stage_dir);
                    return Err(component_error_payload(
                        canon, action, job_id, &current, err,
                    ));
                }
            }
        }

        let _ = Command::new("chmod")
            .arg("755")
            .arg(&cur_extracted_bin)
            .output()
            .await;
        match run_command_checked(&cur_extracted_bin, version_check_args).await {
            Ok(s) => break (cur_archive_path, cur_extracted_bin, s, archive_sha),
            Err(e) => {
                let _ = std::fs::remove_dir_all(&stage_dir);
                if allow_armv6_fallback && is_sigill_error_msg(&e) {
                    allow_armv6_fallback = false;
                    if let Some((fb_name, fb_url)) = select_target_asset_for_component(
                        assets,
                        canon,
                        &["armv6", "armel", "arm"],
                        &target_edition,
                    ) && fb_name != cur_asset_name
                    {
                        append_job_log(
                            job_id,
                            Some("verifying"),
                            &format!(
                                "[WARN] Сборка {cur_asset_name} не запустилась на этом CPU ({e}); пробую soft-float сборку {fb_name}..."
                            ),
                        );
                        candidate_asset = (fb_name, fb_url);
                        continue;
                    }
                }
                return Err(component_error_payload(
                    canon,
                    action,
                    job_id,
                    &current,
                    format!("Новый бинарный файл не прошёл проверку версии: {e}"),
                ));
            }
        }
    };
    append_job_log(
        job_id,
        Some("verifying"),
        &format!(
            "[OK] Проверка версии новой сборки: {}",
            ver_output.lines().next().unwrap_or(&ver_output)
        ),
    );

    let extracted_bin_sha = sha256_hex_file(&extracted_bin).unwrap_or_default();
    let extracted_commit_sha = if canon == "tachyon" {
        run_command_checked(&extracted_bin, &["--version", "--json"])
            .await
            .ok()
            .and_then(|s| extract_tachyon_commit_from_version_json(&s))
            .unwrap_or_default()
    } else {
        String::new()
    };

    if is_same_ver_install {
        let installed_bin_sha = installed_bin_path.and_then(|p| sha256_hex_file(p).ok());
        let bin_matches = !extracted_bin_sha.is_empty()
            && installed_bin_sha
                .as_deref()
                .is_some_and(|h| h.eq_ignore_ascii_case(&extracted_bin_sha));
        let commit_matches = !extracted_commit_sha.is_empty()
            && is_valid_commit_sha(&local_sha)
            && short_sha(&extracted_commit_sha).eq_ignore_ascii_case(short_sha(&local_sha));
        if bin_matches || commit_matches {
            write_installed_build_entry_with_hashes(
                &data_dir,
                canon,
                &target_ver,
                &local_sha,
                &local_fp,
                &archive_sha,
                &extracted_bin_sha,
            );
            let _ = std::fs::remove_dir_all(&stage_dir);
            let short_hex = if !extracted_bin_sha.is_empty() {
                &extracted_bin_sha[..extracted_bin_sha.len().min(12)]
            } else {
                &archive_sha[..archive_sha.len().min(12)]
            };
            let msg = format!(
                "Скачанная сборка идентична уже установленной (SHA-256 {short_hex}); повторная установка и перезапуск пропущены"
            );
            return Err(build_already_installed_skip_payload(
                canon,
                action,
                job_id,
                &installed_edition,
                &target_edition,
                channel_norm,
                include_prerelease,
                &current,
                &target_ver,
                &tag,
                &release_url,
                &release_notes,
                &local_sha,
                &remote_sha,
                &local_fp,
                &remote_fp,
                msg,
                now,
            ));
        }
    }

    let installed_commit_sha = if is_valid_commit_sha(&extracted_commit_sha) {
        extracted_commit_sha
    } else {
        remote_sha.clone()
    };

    Ok(StagedRelease {
        stage_dir,
        archive_path,
        extracted_bin,
        target_ver,
        target_edition,
        release_url,
        release_notes,
        backup_enabled,
        current,
        local_sha,
        remote_sha,
        remote_fingerprint: remote_fp,
        archive_sha256: archive_sha,
        bin_sha256: extracted_bin_sha,
        installed_commit_sha,
    })
}

async fn install_core_binary_release(
    core: &Arc<CoreManager>,
    job_id: &str,
    action: &str,
    tag_opt: Option<&str>,
) -> Value {
    let canon = "sing_box";
    let disp = "Tachyon Core";
    let (core_bin_cfg, core_config_path) = {
        let d = core.state.data.read().await;
        (
            d.settings.core_bin_path.clone(),
            CoreManager::effective_core_config_path_for(&core.state, &d.settings),
        )
    };
    let p_layout = crate::platform::paths();
    let core_bin_path = if !core_bin_cfg.trim().is_empty() {
        PathBuf::from(core_bin_cfg.trim())
    } else {
        p_layout.bin_dir.join("tachyon-core")
    };

    if matches!(
        action,
        "install"
            | "reinstall"
            | "install_version"
            | "install_tachyon_core"
            | "install_stable"
            | "install_extended"
            | "install_extended_compressed"
            | "install_tiny"
            | "install_lx"
    ) && let Some(err_payload) =
        check_safe_update_gate(core, job_id, canon, action, &core_bin_path).await
    {
        return err_payload;
    }

    let staged = match stage_release_binary(
        core,
        job_id,
        &StageReleaseSpec {
            canon,
            disp,
            repo: TACHYON_CORE_REPO,
            expected_bin_name: "tachyon-core",
            version_check_args: &["version"],
            action,
            tag_opt,
            installed_bin_path: Some(&core_bin_path),
        },
    )
    .await
    {
        Ok(s) => s,
        Err(early_payload) => return early_payload,
    };

    let stage_dir = staged.stage_dir;
    let archive_path = staged.archive_path;
    let extracted_bin = staged.extracted_bin;
    let target_ver = staged.target_ver;
    let current = staged.current;

    if core_config_path.exists() {
        let cfg_str = core_config_path.to_string_lossy();
        if let Err(e) = run_command_checked(&extracted_bin, &["check", "-c", &cfg_str]).await {
            let _ = std::fs::remove_dir_all(&stage_dir);
            return component_error_payload(
                canon,
                action,
                job_id,
                &current,
                format!("Конфигурация не прошла проверку `check`: {e}"),
            );
        }
        append_job_log(
            job_id,
            Some("verifying"),
            "[OK] Текущая конфигурация совместима с новой версией",
        );
    }

    let data_dir = snapshots::data_dir_for_state(&core.state);
    let freed_tmp = snapshots::cleanup_stale_backup_temps(&data_dir, "tachyon-core");
    if freed_tmp > 0 {
        append_job_log(
            job_id,
            Some("backup"),
            &format!(
                "[INFO] Очищены незавершённые временные файлы резервной копии ({:.1} МБ)",
                freed_tmp as f64 / (1024.0 * 1024.0)
            ),
        );
    }
    let ram_rollback = stage_dir.join("rollback-tachyon-core");
    let mut ram_backup_ready = false;
    let mut core_flash_backup_written = false;
    if staged.backup_enabled && core_bin_path.is_file() {
        let new_size = std::fs::metadata(&extracted_bin)
            .map(|m| m.len())
            .unwrap_or(0);
        let cur_size = std::fs::metadata(&core_bin_path)
            .map(|m| m.len())
            .unwrap_or(0);
        let existing_backup_size =
            std::fs::metadata(snapshots::backups_dir(&data_dir).join("tachyon-core/binary"))
                .map(|m| m.len())
                .unwrap_or(0);
        let avail_flash = query_available_space_bytes(&core_bin_path);
        let use_ram = if should_write_flash_backup(
            avail_flash,
            cur_size,
            new_size,
            existing_backup_size,
        ) {
            append_job_log(
                job_id,
                Some("backup"),
                &format!("[INFO] Создание резервной копии текущей версии ({current})..."),
            );
            let dd = data_dir.clone();
            let src = core_bin_path.clone();
            let cv = current.clone();
            let backup_res = tokio::task::spawn_blocking(move || {
                snapshots::backup_binary(&dd, "tachyon-core", &src, &cv)
            })
            .await;
            let backup_err = match backup_res {
                Ok(Ok(_)) => None,
                Ok(Err(e)) => Some(e.to_string()),
                Err(e) => Some(e.to_string()),
            };
            if let Some(err_str) = backup_err {
                append_job_log(
                    job_id,
                    Some("backup"),
                    &format!(
                        "[WARN] Не удалось сохранить резервную копию во флеш ({err_str}) — использую временную копию в RAM для отката"
                    ),
                );
                true
            } else {
                core_flash_backup_written = true;
                false
            }
        } else {
            true
        };
        if use_ram && core.state.data.read().await.settings.safe_update_enabled {
            let _ = std::fs::remove_dir_all(&stage_dir);
            let msg = "Безопасное обновление требует свежей резервной копии ядра во флеш-памяти (недостаточно места или ошибка записи)";
            append_job_log(job_id, Some("backup"), &format!("[ERR] {msg}"));
            return component_error_payload(canon, action, job_id, &current, msg.to_string());
        }
        if use_ram {
            if let Err(e) = std::fs::copy(&core_bin_path, &ram_rollback) {
                let msg = core_install_error(
                    "Ошибка копирования ядра в RAM",
                    &e,
                    &ram_rollback,
                    &core_bin_path,
                );
                let _ = std::fs::remove_dir_all(&stage_dir);
                return component_error_payload(canon, action, job_id, &current, msg);
            }
            ram_backup_ready = true;
            append_job_log(
                job_id,
                Some("backup"),
                "[INFO] Резервная копия для отката сохранена в RAM (/tmp)",
            );
        }
    }

    append_job_log(
        job_id,
        Some("installing"),
        &format!(
            "[INFO] Установка {disp} {target_ver} в {}...",
            core_bin_path.display()
        ),
    );
    // On compressed UBIFS only writing and syncing the actual file proves it fits.
    let entware = crate::platform::is_entware();
    let pending = if entware {
        match prepare_binary_durable(&extracted_bin, &core_bin_path) {
            Ok(write) => write,
            Err(e) => {
                let msg = core_install_error(
                    "Ошибка подготовки ядра",
                    &e,
                    &core_bin_path,
                    &extracted_bin,
                );
                let _ = std::fs::remove_dir_all(&stage_dir);
                return component_error_payload(canon, action, job_id, &current, msg);
            }
        }
    } else {
        None
    };
    let _ = core.stop().await;
    if core_config_path.is_file() {
        let cfg_for_ct = core_config_path.clone();
        let flushed =
            tokio::task::spawn_blocking(move || flush_stale_wg_udp_conntrack(&cfg_for_ct))
                .await
                .unwrap_or(0);
        if flushed > 0 {
            append_job_log(
                job_id,
                Some("installing"),
                &format!(
                    "[INFO] Очищены устаревшие UDP conntrack-записи для WireGuard/AWG ({flushed})"
                ),
            );
        }
    }
    let install_res = if entware {
        pending.map_or(Ok(()), |write| write.commit())
    } else {
        match atomic_swap_binary(&extracted_bin, &core_bin_path) {
            Ok(()) => Ok(()),
            Err(e) if is_enospc(&e) => {
                append_job_log(
                    job_id,
                    Some("installing"),
                    "[WARN] Недостаточно места для атомарной копии рядом со старым файлом — выполняю замену на месте (с откатом из RAM)...",
                );
                let rollback = if ram_backup_ready || !core_bin_path.is_file() {
                    Ok(ram_backup_ready)
                } else {
                    std::fs::copy(&core_bin_path, &ram_rollback).map(|_| true)
                };
                match rollback {
                    Ok(true) => {
                        ram_backup_ready = true;
                        let _ = std::fs::remove_file(&core_bin_path);
                        match atomic_swap_binary(&extracted_bin, &core_bin_path) {
                            Ok(()) => Ok(()),
                            Err(e2) if is_enospc(&e2) => {
                                let freed =
                                    snapshots::remove_binary_backup(&data_dir, "tachyon-core");
                                if freed > 0 {
                                    append_job_log(
                                        job_id,
                                        Some("installing"),
                                        &format!(
                                            "[WARN] Удалена старая дисковая резервная копия ядра ({:.1} МБ) для освобождения места во флеш-памяти",
                                            freed as f64 / (1024.0 * 1024.0)
                                        ),
                                    );
                                }
                                match atomic_swap_binary(&extracted_bin, &core_bin_path) {
                                    Ok(()) => Ok(()),
                                    Err(e3) => {
                                        if ram_rollback.is_file() {
                                            let _ =
                                                atomic_swap_binary(&ram_rollback, &core_bin_path);
                                        }
                                        Err(e3)
                                    }
                                }
                            }
                            Err(e2) => {
                                if ram_rollback.is_file() {
                                    let _ = atomic_swap_binary(&ram_rollback, &core_bin_path);
                                }
                                Err(e2)
                            }
                        }
                    }
                    Ok(false) => atomic_swap_binary(&extracted_bin, &core_bin_path),
                    Err(ram_err) => {
                        append_job_log(
                            job_id,
                            Some("installing"),
                            &format!(
                                "[WARN] Не удалось создать копию отката в RAM ({ram_err}) — исходный бинарный файл сохранён"
                            ),
                        );
                        Err(e)
                    }
                }
            }
            Err(e) => Err(e),
        }
    };

    if let Err(e) = install_res {
        let msg = core_install_error(
            "Ошибка замены бинарного файла ядра",
            &e,
            &core_bin_path,
            &extracted_bin,
        );
        let _ = std::fs::remove_dir_all(&stage_dir);
        let _ = core.start().await;
        return component_error_payload(canon, action, job_id, &current, msg);
    }

    if !crate::platform::is_entware() && core_bin_path == Path::new("/usr/bin/tachyon-core") {
        sync_apk_pkg_db(job_id, &archive_path, true).await;
    }
    let _ = std::fs::remove_file(&archive_path);
    let _ = std::fs::remove_file(&extracted_bin);

    let core_ver_path = store::runtime_state_dir().join("tachyon-core-version");
    let _ = crypto_gen::write_file_if_changed(&core_ver_path, format!("{target_ver}\n").as_bytes());
    let _ = std::fs::remove_file(p_layout.data_dir.join("tachyon-core-version"));
    let core_ed_path = store::runtime_state_dir().join("tachyon-core-edition");
    let _ = crypto_gen::write_file_if_changed(
        &core_ed_path,
        format!("{}\n", staged.target_edition).as_bytes(),
    );
    if Path::new("/etc/tachyon").is_dir() {
        let _ = crypto_gen::write_file_if_changed(
            "/etc/tachyon/tachyon-core-edition",
            format!("{}\n", staged.target_edition).as_bytes(),
        );
    }

    append_job_log(
        job_id,
        Some("restarting"),
        "[INFO] Запуск обновлённого ядра...",
    );
    if let Err(e) = core.start().await {
        append_job_log(
            job_id,
            Some("rollback"),
            &format!("[WARN] Ошибка запуска нового ядра ({e}), выполняю откат..."),
        );
        let dd = data_dir.clone();
        let dst = core_bin_path.clone();
        let ram = ram_backup_ready.then(|| ram_rollback.clone());
        let rollback =
            tokio::task::spawn_blocking(move || restore_core_binary(&dd, &dst, ram.as_deref()))
                .await
                .unwrap_or_else(|err| Err(err.into()));
        if let Err(err) = rollback {
            let mut msg = format!("Новое ядро не запустилось ({e}). Ошибка отката: {err}");
            if ram_backup_ready {
                msg.push_str(&format!(" Копия сохранена: {}", ram_rollback.display()));
            } else {
                let _ = std::fs::remove_dir_all(&stage_dir);
            }
            return component_error_payload(canon, action, job_id, &current, msg);
        }
        let _ = std::fs::remove_dir_all(&stage_dir);
        let _ =
            crypto_gen::write_file_if_changed(&core_ver_path, format!("{current}\n").as_bytes());
        if let Err(restart) = core.start().await {
            return component_error_payload(
                canon,
                action,
                job_id,
                &current,
                format!("После отката на {current} ядро не запустилось: {restart}"),
            );
        }

        core.refresh_core_version().await;
        return component_error_payload(
            canon,
            action,
            job_id,
            &current,
            format!("Новое ядро не запустилось ({e}); выполнен откат на {current}"),
        );
    }
    let _ = std::fs::remove_dir_all(&stage_dir);

    *CORE_SPACE_FAILURE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    write_installed_build_entry_with_hashes(
        &data_dir,
        canon,
        &target_ver,
        &staged.installed_commit_sha,
        &staged.remote_fingerprint,
        &staged.archive_sha256,
        &staged.bin_sha256,
    );
    if core_config_path.is_file() {
        let wg_tags = std::fs::read_to_string(&core_config_path)
            .ok()
            .and_then(|raw| crate::yaml_codec::parse_json_or_yaml(&raw))
            .map(|cfg| collect_wg_endpoints_from_config_json(&cfg).0)
            .unwrap_or_default();
        if !wg_tags.is_empty() {
            append_job_log(
                job_id,
                Some("restarting"),
                &format!(
                    "[INFO] Переинициализация WireGuard/AWG источников ({})...",
                    wg_tags.len()
                ),
            );
            rebind_wg_endpoints_after_core_upgrade(core, &wg_tags).await;
        }
    }
    let final_ver = core.refresh_core_version().await;
    let detected_ed = core.detect_core_edition().await;
    let display_ver = if final_ver.is_empty() {
        target_ver.clone()
    } else {
        final_ver
    };
    let msg = format_installed_release_msg(
        disp,
        &current,
        &display_ver,
        &staged.local_sha,
        &staged.remote_sha,
    );
    append_job_log(job_id, Some("completed"), &format!("[OK] {msg}"));
    #[cfg(feature = "tg-bot")]
    {
        let d_guard = core.state.data.read().await;
        crate::tg_bot::notify_if_enabled(&d_guard, "auto_update", &format!("[Tachyon] {msg}"));
    }

    let mut ok = json!({
        "success": true,
        "running": false,
        "completed": true,
        "kind": "component",
        "job_id": job_id,
        "component": public_component_name(canon),
        "action": action,
        "edition": detected_ed,
        "message": msg,
        "current_version": display_ver,
        "latest_version": target_ver,
        "release_url": staged.release_url,
        "release_notes": staged.release_notes,
        "changed": true,
        "status": "latest",
        "exit_code": 0,
        "updated_at": store::unix_now_secs(),
    });
    attach_build_metadata(
        &mut ok,
        &staged.remote_sha,
        &staged.remote_sha,
        &staged.remote_fingerprint,
        &staged.remote_fingerprint,
    );
    let mut cache_ok = ok.clone();
    cache_ok.set_bool("changed", false);
    cache_ok.set_bool("update_available", false);
    write_component_check_cache(canon, &cache_ok);
    invalidate_releases_cache_for_component(canon);
    if let Some(pending) = maybe_arm_safe_update_after_install(
        core,
        job_id,
        canon,
        &display_ver,
        &current,
        &core_bin_path,
        core_flash_backup_written,
    )
    .await
    {
        ok.set_bool("safe_update_pending", true);
        ok.set_val("safe_update_deadline_at", json!(pending.deadline_at));
        ok.set_val("safe_update_confirm_mins", json!(pending.confirm_mins));
    }
    ok
}

const APK_SYNC_ARGS: &[&str] = &[
    "add",
    "--allow-untrusted",
    "--no-network",
    "--repositories-file",
    "/dev/null",
    "--force-overwrite",
    "--force-reinstall",
    "--no-scripts",
];

async fn sync_apk_pkg_db(job_id: &str, archive_path: &Path, is_core: bool) {
    if !archive_path
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|n| n.to_ascii_lowercase().ends_with(".apk"))
        || !Path::new("/lib/apk/db").is_dir()
    {
        return;
    }
    let mut cmd = Command::new("apk");
    cmd.args(APK_SYNC_ARGS)
        .arg(archive_path)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    match tokio::time::timeout(Duration::from_secs(30), cmd.output()).await {
        Ok(Ok(out)) if out.status.success() => {
            if is_core {
                let _ = std::fs::remove_file("/etc/tachyon-core/config.json.apk-new");
                let _ = std::fs::remove_file("/etc/config/tachyon-core.apk-new");
                crate::core_mgr::CoreManager::stop_and_disable_stock_core_service().await;
            }
            append_job_log(
                job_id,
                Some("installing"),
                "[OK] База пакетов apk синхронизирована (--no-scripts)",
            );
        }
        Ok(Ok(out)) => {
            let detail = String::from_utf8_lossy(&out.stderr).trim().to_string();
            append_job_log(
                job_id,
                Some("installing"),
                &format!("[WARN] Не удалось обновить базу apk: {detail}"),
            );
        }
        Ok(Err(e)) => {
            append_job_log(
                job_id,
                Some("installing"),
                &format!("[WARN] Не удалось запустить apk: {e}"),
            );
        }
        Err(_) => {
            append_job_log(
                job_id,
                Some("installing"),
                "[WARN] Таймаут обновления базы apk (30s)",
            );
        }
    }
}

#[cfg_attr(not(unix), allow(dead_code))]
fn build_tachyon_service_restart_script() -> &'static str {
    concat!(
        "export PATH=\"/opt/sbin:/opt/bin:/usr/sbin:/usr/bin:/sbin:/bin${PATH:+:$PATH}\"; ",
        "INIT=\"$1\"; ",
        "OLD_PID=\"$2\"; ",
        "PID_FILE=\"$3\"; ",
        "IS_OPENWRT=\"$4\"; ",
        "SELF_BIN=\"$5\"; ",
        "trap '' HUP TERM INT; ",
        "[ -w /sys/fs/cgroup/cgroup.procs ] && { printf '0\\n' > /sys/fs/cgroup/cgroup.procs 2>/dev/null || true; printf '%s\\n' \"$$\" > /sys/fs/cgroup/cgroup.procs 2>/dev/null || true; }; ",
        "old_alive() { [ -n \"$OLD_PID\" ] && kill -0 \"$OLD_PID\" 2>/dev/null; }; ",
        "daemon_ready() { ",
        "  [ -n \"$PID_FILE\" ] && [ -r \"$PID_FILE\" ] || return 1; ",
        "  _dp=\"$(head -n 1 \"$PID_FILE\" 2>/dev/null | tr -d ' \\t\\r\\n')\"; ",
        "  case \"$_dp\" in ",
        "    ''|*[!0-9]*|0) return 1 ;; ",
        "  esac; ",
        "  [ \"$_dp\" != \"$OLD_PID\" ] || return 1; ",
        "  kill -0 \"$_dp\" 2>/dev/null || return 1; ",
        "  if [ -r \"/proc/$_dp/comm\" ] && [ \"$(cat \"/proc/$_dp/comm\" 2>/dev/null)\" != \"tachyon\" ]; then ",
        "    return 1; ",
        "  fi; ",
        "  if command -v readlink >/dev/null 2>&1; then ",
        "    case \"$(readlink \"/proc/$_dp/exe\" 2>/dev/null)\" in *' (deleted)') return 1 ;; esac; ",
        "  fi; ",
        "  return 0; ",
        "}; ",
        "sleep 3; ",
        "if [ -n \"$INIT\" ] && [ -f \"$INIT\" ]; then ",
        "  if [ -x \"$INIT\" ]; then \"$INIT\" stop >/dev/null 2>&1 || sh \"$INIT\" stop >/dev/null 2>&1 || true; ",
        "  else sh \"$INIT\" stop >/dev/null 2>&1 || true; fi; ",
        "fi; ",
        "_i=0; ",
        "while [ \"$_i\" -lt 10 ]; do ",
        "  old_alive || break; ",
        "  sleep 1; ",
        "  _i=$((_i + 1)); ",
        "done; ",
        "if old_alive; then ",
        "  kill -TERM \"$OLD_PID\" 2>/dev/null || true; ",
        "  sleep 2; ",
        "  old_alive && kill -KILL \"$OLD_PID\" 2>/dev/null || true; ",
        "  sleep 1; ",
        "fi; ",
        "if [ -n \"$PID_FILE\" ] && [ -r \"$PID_FILE\" ]; then ",
        "  _old_pf=\"$(head -n 1 \"$PID_FILE\" 2>/dev/null | tr -d ' \\t\\r\\n')\"; ",
        "  [ \"$_old_pf\" = \"$OLD_PID\" ] && rm -f \"$PID_FILE\" 2>/dev/null || true; ",
        "fi; ",
        "if [ \"$IS_OPENWRT\" = \"1\" ]; then sleep 1; fi; ",
        "_attempt=0; ",
        "while [ \"$_attempt\" -lt 3 ]; do ",
        "  if [ -n \"$INIT\" ] && [ -f \"$INIT\" ]; then ",
        "    if [ -x \"$INIT\" ]; then \"$INIT\" start >/dev/null 2>&1 || sh \"$INIT\" start >/dev/null 2>&1 || true; ",
        "    else sh \"$INIT\" start >/dev/null 2>&1 || true; fi; ",
        "  elif [ -n \"$SELF_BIN\" ] && [ -x \"$SELF_BIN\" ]; then ",
        "    if command -v setsid >/dev/null 2>&1; then setsid \"$SELF_BIN\" daemon >/dev/null 2>&1 </dev/null & ",
        "    else \"$SELF_BIN\" daemon >/dev/null 2>&1 </dev/null & fi; ",
        "  fi; ",
        "  _w=0; ",
        "  while [ \"$_w\" -lt 12 ]; do ",
        "    if daemon_ready; then exit 0; fi; ",
        "    sleep 1; ",
        "    _w=$((_w + 1)); ",
        "  done; ",
        "  if [ \"$IS_OPENWRT\" = \"1\" ] && command -v ubus >/dev/null 2>&1; then ",
        "    ubus call service delete '{\"name\":\"tachyon\"}' >/dev/null 2>&1 || true; ",
        "    sleep 1; ",
        "  elif [ -n \"$INIT\" ] && [ -f \"$INIT\" ]; then ",
        "    if [ -x \"$INIT\" ]; then \"$INIT\" stop >/dev/null 2>&1 || sh \"$INIT\" stop >/dev/null 2>&1 || true; ",
        "    else sh \"$INIT\" stop >/dev/null 2>&1 || true; fi; ",
        "    sleep 1; ",
        "  fi; ",
        "  _attempt=$((_attempt + 1)); ",
        "done; ",
        "if ! daemon_ready && [ -n \"$SELF_BIN\" ] && [ -x \"$SELF_BIN\" ]; then ",
        "  if command -v setsid >/dev/null 2>&1; then setsid \"$SELF_BIN\" daemon >/dev/null 2>&1 </dev/null & ",
        "  else \"$SELF_BIN\" daemon >/dev/null 2>&1 </dev/null & fi; ",
        "fi"
    )
}

#[cfg(unix)]
fn select_detached_shell_bin_for(
    is_entware: bool,
    opt_sh_exists: bool,
    bin_sh_exists: bool,
) -> &'static str {
    if is_entware && opt_sh_exists {
        "/opt/bin/sh"
    } else if bin_sh_exists {
        "/bin/sh"
    } else if opt_sh_exists {
        "/opt/bin/sh"
    } else {
        "sh"
    }
}

#[cfg(unix)]
fn spawn_detached_unix_shell(script: &str, args: &[&str]) -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;

    unsafe extern "C" {
        fn setsid() -> i32;
    }

    let wrapped = format!("({script}) </dev/null >/dev/null 2>&1 &");
    let sh_bin = select_detached_shell_bin_for(
        crate::platform::is_entware(),
        Path::new("/opt/bin/sh").exists(),
        Path::new("/bin/sh").exists(),
    );
    let current_path = std::env::var("PATH").unwrap_or_default();
    let merged_path = if current_path.is_empty() {
        "/opt/sbin:/opt/bin:/usr/sbin:/usr/bin:/sbin:/bin".to_string()
    } else {
        format!("/opt/sbin:/opt/bin:/usr/sbin:/usr/bin:/sbin:/bin:{current_path}")
    };
    let extra_high_fds =
        crate::platform::collect_open_high_fds(crate::platform::PRE_EXEC_LOW_FD_MAX + 1);
    let mut cmd = std::process::Command::new(sh_bin);
    cmd.env("PATH", &merged_path)
        .arg("-c")
        .arg(&wrapped)
        .arg("_")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: `setsid`, `close_inherited_fds_async_signal_safe`, and
    // `move_self_to_root_cgroup_async_signal_safe` invoke only async-signal-safe POSIX syscalls
    // without allocating or locking after `fork()`.
    unsafe {
        cmd.pre_exec(move || {
            let _ = setsid();
            crate::platform::close_inherited_fds_async_signal_safe(&extra_high_fds);
            crate::platform::move_self_to_root_cgroup_async_signal_safe();
            Ok(())
        });
    }
    let mut child = cmd.spawn()?;
    let _ = child.wait();
    Ok(())
}

/// Detect whether the currently running `tachyon` binary has already been replaced on disk
/// (for instance after a self-update whose background service restart did not take effect).
pub(crate) fn is_self_binary_replaced_on_disk() -> bool {
    #[cfg(target_os = "linux")]
    {
        if let Ok(target) = std::fs::read_link("/proc/self/exe") {
            let s = target.to_string_lossy();
            if s.ends_with(" (deleted)") {
                return true;
            }
        }
        false
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

pub(crate) fn schedule_tachyon_service_restart() -> Result<(), String> {
    let init = crate::platform::paths().init_script.clone();
    let self_bin = resolve_tachyon_self_bin_path();
    let has_init = init.exists();
    let has_self = self_bin.exists();
    if !has_init && !has_self {
        return Err(format!(
            "Ни init-скрипт ({}), ни бинарник ({}) не найдены",
            init.display(),
            self_bin.display()
        ));
    }
    #[cfg(unix)]
    {
        let init_str = if has_init {
            init.to_string_lossy().into_owned()
        } else {
            String::new()
        };
        let old_pid = std::process::id().to_string();
        let pid_file_str = store::runtime_state_dir()
            .join("daemon.pid")
            .to_string_lossy()
            .into_owned();
        let is_openwrt = if crate::platform::is_entware() {
            "0"
        } else {
            "1"
        };
        let self_bin_str = if has_self {
            self_bin.to_string_lossy().into_owned()
        } else {
            String::new()
        };
        spawn_detached_unix_shell(
            build_tachyon_service_restart_script(),
            &[
                &init_str,
                &old_pid,
                &pid_file_str,
                is_openwrt,
                &self_bin_str,
            ],
        )
        .map_err(|e| format!("Не удалось запустить фоновый перезапуск службы: {e}"))
    }
    #[cfg(not(unix))]
    {
        let _ = (init, self_bin, has_init, has_self);
        Ok(())
    }
}

pub(crate) fn check_legacy_major_upgrade_guard(current: &str, target: &str) -> Result<(), String> {
    let parse_major_minor = |raw: &str| -> Option<(u64, u64)> {
        let core = raw
            .trim()
            .trim_start_matches(['v', 'V'])
            .split(['-', '+'])
            .next()
            .unwrap_or("");
        let mut it = core.split('.');
        let major = it.next()?.parse::<u64>().ok()?;
        let minor = it.next().unwrap_or("0").parse::<u64>().ok()?;
        Some((major, minor))
    };
    let Some((cur_maj, cur_min)) = parse_major_minor(current) else {
        return Ok(());
    };
    let Some((tgt_maj, _)) = parse_major_minor(target) else {
        return Ok(());
    };
    if cur_maj == 1 && cur_min < 9 && tgt_maj >= 2 {
        return Err(format!(
            "Прямое обновление с {current} на {target} не поддерживается. Сначала обновитесь до 1.9.0 или выполните установку через install.sh."
        ));
    }
    Ok(())
}

async fn install_tachyon_release(
    core: &Arc<CoreManager>,
    job_id: &str,
    action: &str,
    tag_opt: Option<&str>,
) -> Value {
    let canon = "tachyon";
    let disp = "Tachyon";
    let repo = tachyon_release_repo();
    let self_bin_path = resolve_tachyon_self_bin_path();

    if matches!(action, "install" | "reinstall" | "install_version")
        && let Some(err_payload) =
            check_safe_update_gate(core, job_id, canon, action, &self_bin_path).await
    {
        return err_payload;
    }

    let staged = match stage_release_binary(
        core,
        job_id,
        &StageReleaseSpec {
            canon,
            disp,
            repo: &repo,
            expected_bin_name: "tachyon",
            version_check_args: &["--version"],
            action,
            tag_opt,
            installed_bin_path: Some(&self_bin_path),
        },
    )
    .await
    {
        Ok(s) => s,
        Err(early_payload) => return early_payload,
    };

    let stage_dir = staged.stage_dir;
    let archive_path = staged.archive_path;
    let extracted_bin = staged.extracted_bin;
    let target_ver = staged.target_ver;
    let current = staged.current;

    let data_dir = snapshots::data_dir_for_state(&core.state);
    let freed_tmp = snapshots::cleanup_stale_backup_temps(&data_dir, "tachyon");
    if freed_tmp > 0 {
        append_job_log(
            job_id,
            Some("backup"),
            &format!(
                "[INFO] Очищены незавершённые временные файлы резервной копии ({:.1} МБ)",
                freed_tmp as f64 / (1024.0 * 1024.0)
            ),
        );
    }
    let mut backup_written = false;
    if staged.backup_enabled && self_bin_path.is_file() {
        let new_size = std::fs::metadata(&extracted_bin)
            .map(|m| m.len())
            .unwrap_or(0);
        let cur_size = std::fs::metadata(&self_bin_path)
            .map(|m| m.len())
            .unwrap_or(0);
        let existing_backup_size =
            std::fs::metadata(snapshots::backups_dir(&data_dir).join("tachyon/binary"))
                .map(|m| m.len())
                .unwrap_or(0);
        let avail_flash = query_available_space_bytes(&self_bin_path);
        if should_write_flash_backup(avail_flash, cur_size, new_size, existing_backup_size) {
            append_job_log(
                job_id,
                Some("backup"),
                &format!("[INFO] Создание резервной копии текущей версии ({current})..."),
            );
            let dd = data_dir.clone();
            let src = self_bin_path.clone();
            let cv = current.clone();
            match tokio::task::spawn_blocking(move || {
                snapshots::backup_binary(&dd, "tachyon", &src, &cv)
            })
            .await
            {
                Ok(Ok(_)) => {
                    let dd_ui = data_dir.clone();
                    let ui_roots = snapshots::tachyon_ui_asset_roots_for_platform();
                    match tokio::task::spawn_blocking(move || {
                        snapshots::backup_tachyon_ui_assets(&dd_ui, &ui_roots)
                    })
                    .await
                    {
                        Ok(Ok(_)) => {
                            backup_written = true;
                            append_job_log(
                                job_id,
                                Some("backup"),
                                "[INFO] Резервная копия файлов веб-интерфейса сохранена",
                            );
                        }
                        Ok(Err(e)) => append_job_log(
                            job_id,
                            Some("backup"),
                            &format!("[WARN] Не удалось сохранить файлы веб-интерфейса ({e})"),
                        ),
                        Err(e) => append_job_log(
                            job_id,
                            Some("backup"),
                            &format!("[WARN] Задача бэкапа веб-интерфейса прервалась ({e})"),
                        ),
                    }
                }
                Ok(Err(e)) => append_job_log(
                    job_id,
                    Some("backup"),
                    &format!("[WARN] Не удалось сохранить резервную копию во флеш ({e})"),
                ),
                Err(e) => append_job_log(
                    job_id,
                    Some("backup"),
                    &format!("[WARN] Задача резервного копирования прервалась ({e})"),
                ),
            }
        } else {
            append_job_log(
                job_id,
                Some("backup"),
                "[INFO] Во флеш-памяти ограничен запас места — постоянный бэкап на диске пропущен для успешного обновления",
            );
        }
        if !backup_written && core.state.data.read().await.settings.safe_update_enabled {
            let _ = std::fs::remove_dir_all(&stage_dir);
            let msg = "Безопасное обновление требует свежей резервной копии бинарника и веб-интерфейса во флеш-памяти (недостаточно места или ошибка записи)";
            append_job_log(job_id, Some("backup"), &format!("[ERR] {msg}"));
            return component_error_payload(canon, action, job_id, &current, msg.to_string());
        }
    }

    append_job_log(
        job_id,
        Some("installing"),
        &format!(
            "[INFO] Установка {disp} {target_ver} в {}...",
            self_bin_path.display()
        ),
    );
    let p_layout = crate::platform::paths();
    let is_entware = crate::platform::is_entware();
    let extracted_swap = extracted_bin.clone();
    let target_swap = self_bin_path.clone();
    let swap_res = tokio::task::spawn_blocking(move || {
        if is_entware {
            install_binary_durable(&extracted_swap, &target_swap)
        } else {
            atomic_swap_binary(&extracted_swap, &target_swap)
        }
    })
    .await
    .unwrap_or_else(|e| Err(std::io::Error::other(e)));
    if let Err(e) = swap_res {
        let _ = std::fs::remove_dir_all(&stage_dir);
        return component_error_payload(
            canon,
            action,
            job_id,
            &current,
            format!("Ошибка замены бинарного файла {disp}: {e}"),
        );
    }

    let (luci_updated, luci_failed) = if is_entware {
        let stage_sync = stage_dir.clone();
        tokio::task::spawn_blocking(move || {
            sync_staged_entware_assets_report(&stage_sync, p_layout)
        })
        .await
        .unwrap_or((0, 0))
    } else {
        let stage_sync = stage_dir.clone();
        let res = tokio::task::spawn_blocking(move || {
            sync_staged_luci_assets_report(&stage_sync, Path::new("/"))
        })
        .await
        .unwrap_or((0, 0));
        sync_apk_pkg_db(job_id, &archive_path, false).await;
        res
    };
    let _ = std::fs::remove_dir_all(&stage_dir);
    if luci_updated > 0 {
        append_job_log(
            job_id,
            Some("installing"),
            &format!("[OK] Обновлено статических файлов веб-интерфейса: {luci_updated}"),
        );
    }
    if luci_failed > 0 {
        append_job_log(
            job_id,
            Some("installing"),
            &format!(
                "[WARN] Не удалось записать файлов веб-интерфейса: {luci_failed} (проверьте свободное место во флеш-памяти)"
            ),
        );
    }

    let effective_sha = if is_valid_commit_sha(&staged.installed_commit_sha) {
        staged.installed_commit_sha.clone()
    } else {
        staged.remote_sha.clone()
    };
    let effective_fp = if !effective_sha.is_empty() && effective_sha != staged.remote_sha {
        format!("sha:{effective_sha}")
    } else {
        staged.remote_fingerprint.clone()
    };
    write_installed_build_entry_with_hashes(
        &data_dir,
        canon,
        &target_ver,
        &effective_sha,
        &effective_fp,
        &staged.archive_sha256,
        &staged.bin_sha256,
    );

    let msg = format_installed_release_msg(
        disp,
        &current,
        &target_ver,
        &staged.local_sha,
        &effective_sha,
    );
    append_job_log(job_id, Some("completed"), &format!("[OK] {msg}"));
    #[cfg(feature = "tg-bot")]
    {
        let d_guard = core.state.data.read().await;
        crate::tg_bot::notify_if_enabled(&d_guard, "auto_update", &format!("[Tachyon] {msg}"));
    }

    let init_script = &p_layout.init_script;
    let restart_scheduled = init_script.exists() || self_bin_path.exists();
    if restart_scheduled {
        append_job_log_line_only(
            job_id,
            &format!(
                "[INFO] Планирую перезапуск службы {}...",
                init_script.display()
            ),
        );
    }

    let mut ok = json!({
        "success": true,
        "running": false,
        "completed": true,
        "kind": "component",
        "job_id": job_id,
        "component": public_component_name(canon),
        "action": action,
        "edition": staged.target_edition,
        "phase": "completed",
        "message": msg,
        "current_version": target_ver,
        "latest_version": target_ver,
        "release_url": staged.release_url,
        "release_notes": staged.release_notes,
        "luci_files_updated": luci_updated,
        "restart_scheduled": restart_scheduled,
        "changed": true,
        "status": "latest",
        "exit_code": 0,
        "updated_at": store::unix_now_secs(),
    });
    attach_build_metadata(
        &mut ok,
        &effective_sha,
        &staged.remote_sha,
        &effective_fp,
        &staged.remote_fingerprint,
    );
    let mut cache_ok = ok.clone();
    cache_ok.set_bool("changed", false);
    cache_ok.set_bool("update_available", false);
    write_component_check_cache(canon, &cache_ok);
    invalidate_releases_cache_for_component(canon);
    if let Some(pending) = maybe_arm_safe_update_after_install(
        core,
        job_id,
        canon,
        &target_ver,
        &current,
        &self_bin_path,
        backup_written,
    )
    .await
    {
        ok.set_bool("safe_update_pending", true);
        ok.set_val("safe_update_deadline_at", json!(pending.deadline_at));
        ok.set_val("safe_update_confirm_mins", json!(pending.confirm_mins));
    }
    write_job_status(job_id, &ok);
    if restart_scheduled && let Err(e) = schedule_tachyon_service_restart() {
        append_job_log_line_only(job_id, &format!("[WARN] {e}"));
        ok.set_bool("restart_scheduled", false);
        write_job_status(job_id, &ok);
    }
    ok
}

async fn run_component_job(
    core: Arc<CoreManager>,
    job_id: String,
    canon: String,
    action: String,
    arg: Option<String>,
) {
    let pinned_tag = normalize_release_tag(arg.as_deref());
    let result = match (canon.as_str(), action.as_str()) {
        (_, "check_update" | "check") => perform_check_update(&core, &canon, Some(&job_id)).await,
        (
            "sing_box",
            "install"
            | "reinstall"
            | "install_tachyon_core"
            | "install_stable"
            | "install_extended"
            | "install_extended_compressed"
            | "install_tiny"
            | "install_lx"
            | "install_version",
        ) => install_core_binary_release(&core, &job_id, &action, pinned_tag).await,
        ("tachyon", "install" | "reinstall" | "install_version") => {
            install_tachyon_release(&core, &job_id, &action, pinned_tag).await
        }
        _ => {
            let sync_res = core.component_action(&canon, &action, arg.as_deref()).await;
            let ok = sync_res.get("ok").and_then(Value::as_bool).unwrap_or(true);
            let msg = sync_res
                .pointer("/result/message")
                .or_else(|| sync_res.pointer("/result/error"))
                .and_then(Value::as_str)
                .unwrap_or("Операция выполнена")
                .to_string();
            append_job_log(
                &job_id,
                Some(if ok { "completed" } else { "failed" }),
                &format!("{} {msg}", if ok { "[OK]" } else { "[ERR]" }),
            );
            let cur = current_component_version(&core, &canon).await;
            json!({
                "success": ok,
                "running": false,
                "completed": true,
                "kind": "component",
                "job_id": job_id,
                "component": public_component_name(&canon),
                "action": action,
                "message": msg,
                "current_version": cur,
                "latest_version": cur,
                "changed": ok,
                "status": "",
                "exit_code": if ok { 0 } else { 1 },
                "result": sync_res,
                "updated_at": store::unix_now_secs(),
            })
        }
    };
    write_job_status(&job_id, &result);
}

pub async fn start_component_action(
    core: &Arc<CoreManager>,
    raw_comp: &str,
    raw_action: &str,
    arg: Option<&str>,
) -> Value {
    let Some(canon) = resolve_known_component(raw_comp) else {
        let comp_trimmed = raw_comp.trim();
        let act_trimmed = raw_action.trim();
        let err_msg = format!("Unsupported component: {comp_trimmed}");
        return json!({
            "success": false,
            "running": false,
            "completed": true,
            "kind": "component",
            "component": comp_trimmed,
            "action": act_trimmed,
            "exit_code": 1,
            "error": err_msg,
            "message": err_msg,
        });
    };
    let disp = component_display_name(canon);
    let act = raw_action.trim();
    let now = store::unix_now_secs();
    let safe_act = sanitize_job_id(act);
    let job_slug = if canon == "sing_box" {
        "tachyon-core"
    } else {
        canon
    };
    let job_id = format!("comp-{job_slug}-{safe_act}-{now}");
    let cur = current_component_version(core, canon).await;
    let initial = json!({
        "success": true,
        "running": true,
        "completed": false,
        "kind": "component",
        "job_id": job_id,
        "component": public_component_name(canon),
        "action": act,
        "message": format!("Запуск '{act}' для {disp}..."),
        "current_version": cur,
        "latest_version": "",
        "changed": false,
        "status": "",
        "pid": std::process::id().to_string(),
        "started_at": now,
        "phase": "starting",
        "phase_started_at": now,
        "heartbeat_at": now,
        "updated_at": now,
        "exit_code": Value::Null,
    });
    write_job_status(&job_id, &initial);
    append_job_log(
        &job_id,
        Some("starting"),
        &format!("[INFO] Старт операции '{act}' для компонента {disp}"),
    );

    let core_c = core.clone();
    let jid_c = job_id.clone();
    let canon_c = canon.to_string();
    let act_c = act.to_string();
    let arg_c = arg.map(str::to_string);
    tokio::spawn(async move {
        run_component_job(core_c, jid_c, canon_c, act_c, arg_c).await;
    });
    initial
}

pub async fn check_edition_switch_preflight(
    state: &Arc<store::AppState>,
    core: &Arc<CoreManager>,
    target_edition: &str,
    with_core: bool,
) -> Value {
    let target = normalize_edition(target_edition);
    let current = store::TACHYON_EDITION;
    let core_edition = core.detect_core_edition().await;
    let d = state.data.read().await;
    let (servers, enabled_servers) = d.preserved_servers_counts();
    let profiles = d.preserved_profiles_count();
    let schedules = d.preserved_schedules_count();
    let guest_enabled = d.is_guest_mode_enabled();
    let telegram_enabled = d.is_telegram_enabled();
    let hosts_lists = d.settings.hosts_list_urls.len();
    let smart_detect = d.settings.smart_detect;
    let (warp_auto_sources, enabled_warp_auto_sources) = d.preserved_warp_auto_sources_counts();
    drop(d);

    let total_preserved = servers
        + profiles
        + schedules
        + usize::from(guest_enabled)
        + usize::from(telegram_enabled)
        + hosts_lists
        + usize::from(smart_detect)
        + warp_auto_sources;

    let mut warnings: Vec<String> = Vec::new();
    if target == "light" {
        if enabled_servers > 0 {
            warnings.push(format!(
                "Входящие серверы ({enabled_servers}) в редакции Light не запускаются; настройки сохранятся для возврата на Full."
            ));
        }
        if profiles > 0 || schedules > 0 || guest_enabled {
            warnings.push(
                "Профили устройств, расписания и гостевой доступ отключаются в Light (настройки сохраняются)."
                    .to_string(),
            );
        }
        if telegram_enabled || hosts_lists > 0 || smart_detect {
            warnings.push(
                "Telegram-бот, компилятор hosts-списков и автоопределение доменов недоступны в Light (конфигурация сохраняется без потерь)."
                    .to_string(),
            );
        }
        if enabled_warp_auto_sources > 0 {
            warnings.push(format!(
                "Источники WARP Auto ({enabled_warp_auto_sources}) отключаются в Light (настройки сохраняются для возврата на Full)."
            ));
        }
    } else if target == "full" && !with_core && core_edition == "light" && enabled_servers > 0 {
        warnings.push(format!(
            "Установлено ядро tachyon-core Light, а в конфигурации есть входящие серверы ({enabled_servers}). Рекомендуется переключить ядро на Full вместе с панелью."
        ));
    }

    json!({
        "success": true,
        "can_switch": true,
        "reversible": true,
        "config_preserved": true,
        "current_edition": current,
        "current_core_edition": core_edition,
        "target_edition": target,
        "with_core": with_core,
        "warnings": warnings,
        "preserved_full_config": {
            "has_preserved": total_preserved > 0,
            "servers": servers,
            "enabled_servers": enabled_servers,
            "profiles": profiles,
            "schedules": schedules,
            "guest_mode_enabled": guest_enabled,
            "telegram_enabled": telegram_enabled,
            "hosts_lists": hosts_lists,
            "smart_detect": smart_detect,
            "warp_auto_sources": warp_auto_sources,
        }
    })
}

async fn snapshot_edition_preferences(state: &Arc<store::AppState>) -> (String, String) {
    let d = state.data.read().await;
    (
        d.settings.preferred_edition.clone(),
        d.settings.preferred_core_edition.clone(),
    )
}

async fn apply_edition_preferences(
    state: &Arc<store::AppState>,
    target: &str,
    with_core: bool,
) -> Result<(), String> {
    {
        let mut d = state.data.write().await;
        d.settings.preferred_edition = target.to_string();
        if with_core {
            d.settings.preferred_core_edition = target.to_string();
        }
    }
    state
        .save()
        .await
        .map(|_| ())
        .map_err(|e| format!("Не удалось сохранить preferred_edition в конфигурации: {e:#}"))
}

async fn restore_edition_preferences(
    state: &Arc<store::AppState>,
    prev_edition: &str,
    prev_core_edition: &str,
    restore_core: bool,
) -> Result<(), String> {
    {
        let mut d = state.data.write().await;
        d.settings.preferred_edition = prev_edition.to_string();
        if restore_core {
            d.settings.preferred_core_edition = prev_core_edition.to_string();
        }
    }
    state
        .save()
        .await
        .map(|_| ())
        .map_err(|e| format!("Не удалось восстановить preferred_edition в конфигурации: {e:#}"))
}

pub async fn switch_core_edition_to_full(core: &Arc<CoreManager>) -> Result<String, String> {
    let (prev_edition, prev_core_edition) = snapshot_edition_preferences(&core.state).await;
    {
        let mut d = core.state.data.write().await;
        d.settings.preferred_core_edition = "full".to_string();
    }
    if let Err(e) = core.state.save().await {
        return Err(format!(
            "Не удалось сохранить preferred_core_edition=full: {e:#}"
        ));
    }
    let job_id = format!("doctor-core-full-{}", store::unix_now_secs());
    let core_res = Box::pin(install_core_binary_release(
        core,
        &job_id,
        "reinstall",
        None,
    ))
    .await;
    let ok = core_res
        .get("success")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if !ok {
        let _ =
            restore_edition_preferences(&core.state, &prev_edition, &prev_core_edition, true).await;
        let msg = core_res
            .get("message")
            .or_else(|| core_res.get("error"))
            .and_then(Value::as_str)
            .unwrap_or("не удалось установить tachyon-core Full");
        return Err(msg.to_string());
    }
    let detected = core.detect_core_edition().await;
    if detected != "full" {
        return Err(format!(
            "После установки определена редакция ядра '{detected}' вместо 'full'"
        ));
    }
    let msg = core_res
        .get("message")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("Ядро tachyon-core переключено на редакцию Full");
    Ok(msg.to_string())
}

pub async fn switch_edition(
    core: &Arc<CoreManager>,
    target_edition: &str,
    with_core: bool,
) -> Result<Value, String> {
    let trimmed = target_edition.trim().to_ascii_lowercase();
    if trimmed != "full" && trimmed != "light" {
        return Err("Укажите редакцию 'full' или 'light'".to_string());
    }
    let target = normalize_edition(&trimmed);
    let (prev_edition, prev_core_edition) = snapshot_edition_preferences(&core.state).await;
    apply_edition_preferences(&core.state, target, with_core).await?;

    let now = store::unix_now_secs();
    let job_id = format!("comp-edition-{target}-{now}");
    let current_ver = store::TACHYON_VERSION.to_string();
    let initial = json!({
        "success": true,
        "running": true,
        "completed": false,
        "kind": "component",
        "job_id": job_id,
        "component": "tachyon",
        "action": "switch_edition",
        "target_edition": target,
        "with_core": with_core,
        "message": format!("Переключение редакции на {target}..."),
        "current_version": current_ver,
        "latest_version": "",
        "changed": false,
        "status": "",
        "pid": std::process::id().to_string(),
        "started_at": now,
        "phase": "starting",
        "phase_started_at": now,
        "heartbeat_at": now,
        "updated_at": now,
        "exit_code": Value::Null,
    });
    write_job_status(&job_id, &initial);
    append_job_log(
        &job_id,
        Some("starting"),
        &format!(
            "[INFO] Переключение редакции: {} -> {target} (with_core={with_core})",
            store::TACHYON_EDITION
        ),
    );

    let core_c = core.clone();
    let jid_c = job_id.clone();
    let target_s = target.to_string();
    tokio::spawn(async move {
        let mut core_switched = false;
        if with_core {
            append_job_log(
                &jid_c,
                Some("downloading"),
                &format!("[INFO] Переключение tachyon-core на редакцию {target_s}..."),
            );
            let core_res = install_core_binary_release(&core_c, &jid_c, "reinstall", None).await;
            if !core_res
                .get("success")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                if let Err(e) = restore_edition_preferences(
                    &core_c.state,
                    &prev_edition,
                    &prev_core_edition,
                    true,
                )
                .await
                {
                    append_job_log(&jid_c, None, &format!("[WARN] {e}"));
                }
                write_job_status(&jid_c, &core_res);
                return;
            }
            core_switched = true;
        }
        let mut tachyon_res = install_tachyon_release(&core_c, &jid_c, "reinstall", None).await;
        let tachyon_ok = tachyon_res
            .get("success")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !tachyon_ok
            && let Err(e) = restore_edition_preferences(
                &core_c.state,
                &prev_edition,
                &prev_core_edition,
                with_core && !core_switched,
            )
            .await
        {
            append_job_log(&jid_c, None, &format!("[WARN] {e}"));
        }
        if let Some(obj) = tachyon_res.as_object_mut() {
            obj.set_val("target_edition", json!(target_s));
            obj.set_val("with_core", json!(with_core));
        }
        write_job_status(&jid_c, &tachyon_res);
    });

    Ok(initial)
}

pub async fn switch_edition_cli(
    state: &Arc<store::AppState>,
    core: &Arc<CoreManager>,
    target_edition: &str,
    with_core: bool,
) -> Result<Value, String> {
    let trimmed = target_edition.trim().to_ascii_lowercase();
    if trimmed != "full" && trimmed != "light" {
        return Err("Expected edition 'full' or 'light'".to_string());
    }
    let target = normalize_edition(&trimmed);
    let (prev_edition, prev_core_edition) = snapshot_edition_preferences(state).await;
    apply_edition_preferences(state, target, with_core).await?;

    let now = store::unix_now_secs();
    let job_id = format!("cli-edition-{target}-{now}");
    let mut core_result = Value::Null;
    let mut core_switched = false;
    if with_core {
        let res = install_core_binary_release(core, &job_id, "reinstall", None).await;
        if !res.get("success").and_then(Value::as_bool).unwrap_or(false) {
            let _ =
                restore_edition_preferences(state, &prev_edition, &prev_core_edition, true).await;
            let err = res
                .get("error")
                .or_else(|| res.get("message"))
                .and_then(Value::as_str)
                .unwrap_or("Failed to switch tachyon-core edition")
                .to_string();
            return Err(err);
        }
        core_result = res;
        core_switched = true;
    }

    let tachyon_res = install_tachyon_release(core, &job_id, "reinstall", None).await;
    if !tachyon_res
        .get("success")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        let _ = restore_edition_preferences(
            state,
            &prev_edition,
            &prev_core_edition,
            with_core && !core_switched,
        )
        .await;
        let err = tachyon_res
            .get("error")
            .or_else(|| tachyon_res.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("Failed to switch tachyon edition")
            .to_string();
        return Err(err);
    }

    Ok(json!({
        "ok": true,
        "target_edition": target,
        "with_core": with_core,
        "core": core_result,
        "tachyon": tachyon_res,
    }))
}

pub fn read_list_update_status() -> Value {
    if let Ok(raw) = std::fs::read_to_string(list_status_path())
        && let Ok(val) = serde_json::from_str::<Value>(&raw)
    {
        return val;
    }
    json!({
        "success": true,
        "running": false,
        "completed": true,
        "progress": "completed",
        "message": "Готово",
        "exit_code": 0
    })
}

fn write_list_update_status(val: &Value) {
    ensure_runtime_dirs();
    if let Ok(raw) = serde_json::to_string_pretty(val) {
        let _ = std::fs::write(list_status_path(), raw);
    }
}

fn list_interval_disabled(spec: &str) -> bool {
    matches!(
        spec.trim().to_ascii_lowercase().as_str(),
        "0" | "off" | "never" | "disabled"
    )
}

pub(crate) fn extract_url_host(url: &str) -> String {
    url.split("://")
        .nth(1)
        .unwrap_or(url)
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase()
}

/// HTTP validators cached per list URL, so repeat checks can answer 304 instead of
/// transferring the ruleset again. Lives in tmpfs next to the list update status.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct ListValidator {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub etag: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_modified: String,
    #[serde(default)]
    pub checked_at: i64,
}

pub(crate) type ListValidatorMap = HashMap<String, ListValidator>;

pub(crate) fn read_list_validators() -> ListValidatorMap {
    std::fs::read_to_string(list_validators_path())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub(crate) fn write_list_validators(map: &ListValidatorMap) {
    let Ok(raw) = serde_json::to_string(map) else {
        return;
    };
    let _ = crypto_gen::write_file_if_changed(list_validators_path(), raw.as_bytes());
}

fn list_condition_headers(
    existing_ok: bool,
    prev: Option<&ListValidator>,
) -> Vec<(String, String)> {
    let Some(v) = prev.filter(|_| existing_ok) else {
        return Vec::new();
    };
    let mut headers = Vec::new();
    if !v.etag.trim().is_empty() {
        headers.push(("If-None-Match".to_string(), v.etag.clone()));
    }
    if !v.last_modified.trim().is_empty() {
        headers.push(("If-Modified-Since".to_string(), v.last_modified.clone()));
    }
    headers
}

fn header_value(head: &str, name: &str) -> String {
    head.lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim().to_string())
        .unwrap_or_default()
}

/// Split a `curl -i` response into status, body and the cache validators the
/// server returned. A 304 arrives with headers only and an empty body.
fn parse_list_response(raw: &[u8]) -> (u16, &[u8], String, String) {
    let (head, body, status) = crate::core_mgr::split_http_response_bytes(raw);
    (
        status,
        body,
        header_value(&head, "etag"),
        header_value(&head, "last-modified"),
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ListFetchResult {
    /// Server confirmed the local copy (HTTP 304 or an identical body).
    NotModified,
    /// Full body received, but it matches the file already on disk.
    Unchanged(Vec<u8>),
    /// Full body received and it differs from the local file.
    Changed(Vec<u8>),
}

fn classify_list_response(status: u16, body: &[u8], dst: &Path) -> ListFetchResult {
    if status == 304 {
        return ListFetchResult::NotModified;
    }
    if crypto_gen::content_unchanged(dst, body) {
        ListFetchResult::Unchanged(body.to_vec())
    } else {
        ListFetchResult::Changed(body.to_vec())
    }
}

/// Persist a fetched list only when its bytes actually changed. Returns true
/// when the file on disk was rewritten.
pub(crate) fn apply_list_fetch(dst: &Path, result: &ListFetchResult) -> bool {
    match result {
        ListFetchResult::Changed(bytes) => {
            matches!(crypto_gen::write_file_if_changed(dst, bytes), Ok(true))
        }
        _ => false,
    }
}

#[derive(Default)]
pub(crate) struct ListHostTracker {
    dead: HashSet<String>,
    failures: HashMap<String, u8>,
}

impl ListHostTracker {
    pub(crate) fn is_dead(&self, host: &str) -> bool {
        !host.is_empty() && self.dead.contains(host)
    }

    pub(crate) fn record_success(&mut self, host: &str) {
        if !host.is_empty() {
            self.failures.remove(host);
        }
    }

    pub(crate) fn record_failure(&mut self, host: &str, msg: &str) {
        if host.is_empty()
            || msg.contains("HTTP 404")
            || msg.contains("HTTP 400")
            || msg.contains("HTTP 410")
        {
            return;
        }
        let strikes = self.failures.entry(host.to_string()).or_insert(0);
        *strikes = strikes.saturating_add(1);
        if *strikes >= 2 {
            self.dead.insert(host.to_string());
        }
    }
}

/// Fetch a community list through its mirror candidates, sending conditional
/// request headers when a previous check stored validators for the candidate
/// URL and the local file is still usable. 304 from any candidate means the
/// list is current; a 200 whose bytes match the file is reported as unchanged.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn fetch_list_conditionally(
    core: &CoreManager,
    candidates: &[String],
    dst: &Path,
    existing_ok: bool,
    proxy_opt: Option<&str>,
    fallback_proxy_opt: Option<&str>,
    dead_hosts: &mut ListHostTracker,
    validators: &mut ListValidatorMap,
    label: &str,
    validate: impl Fn(&[u8]) -> bool,
) -> Result<ListFetchResult, String> {
    let mut last_err: Option<String> = None;
    for cand in candidates {
        let host = extract_url_host(cand);
        if dead_hosts.is_dead(&host) {
            continue;
        }
        let headers = list_condition_headers(existing_ok, validators.get(cand));
        match core
            .curl_fetch_detailed(
                cand,
                true,
                15,
                proxy_opt,
                fallback_proxy_opt,
                None,
                &headers,
                false,
            )
            .await
        {
            Ok(res) => {
                dead_hosts.record_success(&host);
                let (status, body, etag, last_modified) = parse_list_response(&res.raw);
                let status = if status == 0 { res.status_code } else { status };
                if status == 304 {
                    let Some(v) = validators.get_mut(cand) else {
                        last_err = Some(format!("HTTP 304 without stored validator from {cand}"));
                        continue;
                    };
                    v.checked_at = store::unix_now_secs();
                    return Ok(ListFetchResult::NotModified);
                }
                if status >= 400 {
                    last_err = Some(format!("HTTP {status} for {cand}"));
                    continue;
                }
                if !validate(body) {
                    last_err = Some(format!("invalid {label} payload from {cand}"));
                    continue;
                }
                // A body from another mirror replaces what the stored validators of the
                // remaining candidates were captured for; do not let them answer 304
                // for content that is no longer on disk.
                let result = classify_list_response(status, body, dst);
                if matches!(result, ListFetchResult::Changed(_)) {
                    for other in candidates {
                        if other != cand {
                            validators.remove(other);
                        }
                    }
                }
                validators.insert(
                    cand.to_string(),
                    ListValidator {
                        etag,
                        last_modified,
                        checked_at: store::unix_now_secs(),
                    },
                );
                return Ok(result);
            }
            Err(e) => {
                let msg = e.message;
                dead_hosts.record_failure(&host, &msg);
                last_err = Some(msg);
            }
        }
    }
    Err(last_err.unwrap_or_else(|| format!("all sources unreachable for {label}")))
}

const TACHYON_LISTS_CATALOG_URL: &str =
    "https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/catalog.json";
const TACHYON_LISTS_CATALOG_RELEASE_URL: &str =
    "https://github.com/Dushnilin/tachyon-lists/releases/latest/download/catalog.json";

fn extract_tachyon_lists_trs_id(url: &str) -> Option<String> {
    let base = url.split(['?', '#']).next().unwrap_or(url).trim();
    if !base.contains("Dushnilin/tachyon-lists") && !base.contains("tachyon-lists") {
        return None;
    }
    let file = base.rsplit('/').next()?.trim();
    let stem = file.strip_suffix(".trs")?;
    if stem.is_empty() {
        return None;
    }
    Some(stem.to_string())
}

pub(crate) async fn fetch_tachyon_lists_catalog(
    core: &CoreManager,
    github_mirror: &str,
    proxy_opt: Option<&str>,
    fallback_proxy_opt: Option<&str>,
    dead_hosts: &mut ListHostTracker,
) -> Option<crate::tdlt::CatalogIndex> {
    let mut candidates = build_ruleset_fetch_candidates(TACHYON_LISTS_CATALOG_URL, github_mirror);
    let rel_mirrored = apply_github_mirror(github_mirror, TACHYON_LISTS_CATALOG_RELEASE_URL);
    if !rel_mirrored.is_empty() && !candidates.contains(&rel_mirrored) {
        candidates.push(rel_mirrored);
    }
    if !candidates
        .iter()
        .any(|c| c == TACHYON_LISTS_CATALOG_RELEASE_URL)
    {
        candidates.push(TACHYON_LISTS_CATALOG_RELEASE_URL.to_string());
    }
    for cand in candidates {
        let host = extract_url_host(&cand);
        if dead_hosts.is_dead(&host) {
            continue;
        }
        match core
            .curl_fetch_detailed(
                &cand,
                true,
                12,
                proxy_opt,
                fallback_proxy_opt,
                None,
                &[],
                false,
            )
            .await
        {
            Ok(res) => {
                dead_hosts.record_success(&host);
                let (status, body, _, _) = parse_list_response(&res.raw);
                let status = if status == 0 { res.status_code } else { status };
                if status >= 400 || body.is_empty() {
                    continue;
                }
                if let Some(catalog) = crate::tdlt::parse_catalog_json(body) {
                    return Some(catalog);
                }
            }
            Err(e) => {
                dead_hosts.record_failure(&host, &e.message);
            }
        }
    }
    None
}

pub(crate) fn try_apply_tdlt_delta_with_catalog_entry(
    local_bytes: &[u8],
    patch_bytes: &[u8],
    entry: &crate::tdlt::CatalogEntry,
) -> Result<Vec<u8>, String> {
    if !CoreManager::bytes_have_valid_trs_magic(local_bytes) {
        return Err("local .trs file has invalid TSRS header".to_string());
    }
    if patch_bytes.len() < 72 || &patch_bytes[0..4] != crate::tdlt::TDLT_MAGIC {
        return Err("delta patch missing TDLT header".to_string());
    }
    if let Some(expected_delta_sha) = entry
        .sha256_trs_delta
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let actual_delta_sha = crate::tdlt::sha256_hex(patch_bytes);
        if !actual_delta_sha.eq_ignore_ascii_case(expected_delta_sha) {
            return Err("delta payload sha256 mismatch".to_string());
        }
    }
    if let Some(expected_base_sha) = entry
        .base_sha256_trs_delta
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let actual_base_sha = crate::tdlt::sha256_hex(local_bytes);
        if !actual_base_sha.eq_ignore_ascii_case(expected_base_sha) {
            return Err("local base sha256 does not match catalog delta base".to_string());
        }
    }
    let patched = crate::tdlt::apply_delta(local_bytes, patch_bytes)
        .map_err(|e| format!("tdlt apply_delta failed: {e}"))?;
    if !CoreManager::bytes_have_valid_trs_magic(&patched) {
        return Err("patched output failed TSRS header validation".to_string());
    }
    if let Some(expected_target_sha) = entry
        .sha256_trs
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let actual_target_sha = crate::tdlt::sha256_hex(&patched);
        if !actual_target_sha.eq_ignore_ascii_case(expected_target_sha) {
            return Err("patched target sha256 mismatch".to_string());
        }
    }
    Ok(patched)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TrsDeltaAttempt {
    UpToDate,
    DeltaApplied(Vec<u8>),
    FallbackFull,
}

#[allow(clippy::too_many_arguments)]
async fn try_sync_trs_via_catalog_delta(
    core: &CoreManager,
    catalog: Option<&crate::tdlt::CatalogIndex>,
    canonical_id: &str,
    local_paths: &[&Path],
    full_trs_candidates: &[String],
    github_mirror: &str,
    proxy_opt: Option<&str>,
    fallback_proxy_opt: Option<&str>,
    dead_hosts: &mut ListHostTracker,
    validators: &mut ListValidatorMap,
) -> TrsDeltaAttempt {
    let Some(cat) = catalog else {
        return TrsDeltaAttempt::FallbackFull;
    };
    let Some(entry) = cat.lists.iter().find(|e| e.id == canonical_id) else {
        return TrsDeltaAttempt::FallbackFull;
    };
    let Some(local_bytes) = local_paths.iter().find_map(|p| {
        std::fs::read(p)
            .ok()
            .filter(|b| CoreManager::bytes_have_valid_trs_magic(b))
    }) else {
        return TrsDeltaAttempt::FallbackFull;
    };
    let local_sha = crate::tdlt::sha256_hex(&local_bytes);
    if entry
        .sha256_trs
        .as_deref()
        .is_some_and(|exp| !exp.trim().is_empty() && exp.trim().eq_ignore_ascii_case(&local_sha))
    {
        return TrsDeltaAttempt::UpToDate;
    }
    let Some(base_sha) = entry
        .base_sha256_trs_delta
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return TrsDeltaAttempt::FallbackFull;
    };
    if !base_sha.eq_ignore_ascii_case(&local_sha) {
        return TrsDeltaAttempt::FallbackFull;
    }
    let Some(rel_delta) = entry
        .files
        .trs_delta
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return TrsDeltaAttempt::FallbackFull;
    };

    let delta_raw_url = format!(
        "https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/{}",
        rel_delta.trim_start_matches('/')
    );
    let mut delta_candidates = build_ruleset_fetch_candidates(&delta_raw_url, github_mirror);
    if let Some(file_name) = rel_delta.rsplit('/').next().filter(|s| !s.is_empty()) {
        let gh_rel = format!(
            "https://github.com/Dushnilin/tachyon-lists/releases/latest/download/{file_name}"
        );
        let gh_mirrored = apply_github_mirror(github_mirror, &gh_rel);
        if !gh_mirrored.is_empty() && !delta_candidates.contains(&gh_mirrored) {
            delta_candidates.push(gh_mirrored);
        }
        if !delta_candidates.contains(&gh_rel) {
            delta_candidates.push(gh_rel);
        }
    }

    for cand in delta_candidates {
        let host = extract_url_host(&cand);
        if dead_hosts.is_dead(&host) {
            continue;
        }
        match core
            .curl_fetch_detailed(
                &cand,
                true,
                12,
                proxy_opt,
                fallback_proxy_opt,
                None,
                &[],
                false,
            )
            .await
        {
            Ok(res) => {
                dead_hosts.record_success(&host);
                let (status, body, _, _) = parse_list_response(&res.raw);
                let status = if status == 0 { res.status_code } else { status };
                if status >= 400 {
                    continue;
                }
                if let Ok(patched) =
                    try_apply_tdlt_delta_with_catalog_entry(&local_bytes, body, entry)
                {
                    for full_cand in full_trs_candidates {
                        validators.remove(full_cand);
                    }
                    return TrsDeltaAttempt::DeltaApplied(patched);
                }
            }
            Err(e) => {
                dead_hosts.record_failure(&host, &e.message);
            }
        }
    }

    TrsDeltaAttempt::FallbackFull
}

pub(crate) struct SubnetSyncOutcome {
    pub any_changed: bool,
    pub downloaded: u64,
    pub not_modified: u64,
    pub unchanged: u64,
    pub cached: u64,
    pub failed: u64,
    pub last_error: Option<String>,
}

pub(crate) fn collect_community_sync_targets(
    d: &crate::store::RouterStoreData,
) -> (Vec<String>, Vec<String>) {
    let mut list_names = Vec::new();
    let mut subnet_services = Vec::new();
    let push_list = |names: &mut Vec<String>, raw: &str| {
        let cl = raw.trim().to_string();
        if !cl.is_empty() && !names.contains(&cl) {
            names.push(cl);
        }
    };
    let push_subnet = |subs: &mut Vec<String>, raw: &str| {
        let canonical =
            crate::config_gen::canonical_community_subnet_service(raw).to_ascii_lowercase();
        if !canonical.is_empty()
            && crate::config_gen::community_service_has_subnet_list(&canonical)
            && !subs.contains(&canonical)
        {
            subs.push(canonical);
        }
    };

    for c in &d.conditions {
        for l in &c.community_lists {
            push_list(&mut list_names, l);
            if c.community_subnets {
                push_subnet(&mut subnet_services, l);
            }
        }
        for r in &c.rule_set_with_subnets {
            if crate::config_gen::is_community_list_token(r) {
                push_list(&mut list_names, r);
                push_subnet(&mut subnet_services, r);
            }
        }
        for r in c
            .rule_set
            .iter()
            .chain(c.remote_domain_lists.iter())
            .chain(c.remote_subnet_lists.iter())
            .chain(c.domain_ip_lists.iter())
        {
            if crate::config_gen::is_community_list_token(r) {
                push_list(&mut list_names, r);
            }
        }
        if c.geoip_codes
            .iter()
            .any(|g| g.trim().eq_ignore_ascii_case("ru"))
        {
            push_list(&mut list_names, "ru_domains");
        }
    }
    for s in &d.sections {
        for l in &s.community_lists {
            push_list(&mut list_names, l);
            if s.community_subnets {
                push_subnet(&mut subnet_services, l);
            }
        }
        for r in &s.rule_set_with_subnets {
            if crate::config_gen::is_community_list_token(r) {
                push_list(&mut list_names, r);
                push_subnet(&mut subnet_services, r);
            }
        }
        for r in s.rule_set_urls.iter().chain(s.domain_ip_lists.iter()) {
            if crate::config_gen::is_community_list_token(r) {
                push_list(&mut list_names, r);
            }
        }
        if s.geoip_codes
            .iter()
            .any(|g| g.trim().eq_ignore_ascii_case("ru"))
        {
            push_list(&mut list_names, "ru_domains");
        }
    }
    for l in &d.settings.smart_detect_exclude_lists {
        push_list(&mut list_names, l);
    }
    (list_names, subnet_services)
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn sync_community_subnet_lists(
    core: &CoreManager,
    rulesets_dir: &Path,
    github_mirror: &str,
    proxy_opt: Option<&str>,
    fallback_proxy_opt: Option<&str>,
    subnet_services: &[String],
    dead_hosts: &mut ListHostTracker,
    validators: &mut ListValidatorMap,
) -> SubnetSyncOutcome {
    let mut outcome = SubnetSyncOutcome {
        any_changed: false,
        downloaded: 0,
        not_modified: 0,
        unchanged: 0,
        cached: 0,
        failed: 0,
        last_error: None,
    };
    if subnet_services.is_empty() {
        return outcome;
    }
    let _ = std::fs::create_dir_all(rulesets_dir);
    let tmp_dir = Path::new("/tmp/tachyon-core/rulesets");
    let use_tmp_dir = cfg!(target_os = "linux") && tmp_dir != rulesets_dir;
    if use_tmp_dir {
        let _ = std::fs::create_dir_all(tmp_dir);
    }

    for canonical in subnet_services {
        let Some(base_url) = crate::config_gen::community_subnet_url(canonical) else {
            continue;
        };
        let candidates = build_ruleset_fetch_candidates(&base_url, github_mirror);
        let file_name = format!("community-subnets-{canonical}.lst");
        let persist_dst = rulesets_dir.join(&file_name);
        let existing_ok = std::fs::read_to_string(&persist_dst)
            .is_ok_and(|text| !crate::config_gen::parse_valid_cidr_list(&text).is_empty());
        let fetched = fetch_list_conditionally(
            core,
            &candidates,
            &persist_dst,
            existing_ok,
            proxy_opt,
            fallback_proxy_opt,
            dead_hosts,
            validators,
            "CIDR",
            |bytes| {
                std::str::from_utf8(bytes)
                    .is_ok_and(|text| !crate::config_gen::parse_valid_cidr_list(text).is_empty())
            },
        )
        .await;

        match fetched {
            Ok(ListFetchResult::Changed(bytes)) => {
                if use_tmp_dir
                    && matches!(
                        crypto_gen::write_file_if_changed(tmp_dir.join(&file_name), &bytes),
                        Ok(true)
                    )
                {
                    outcome.any_changed = true;
                }
                if bytes.len() <= 524_288 {
                    if matches!(
                        crypto_gen::write_file_if_changed(&persist_dst, &bytes),
                        Ok(true)
                    ) {
                        outcome.any_changed = true;
                    }
                } else {
                    let _ = std::fs::remove_file(&persist_dst);
                }
                outcome.downloaded += 1;
            }
            Ok(ListFetchResult::NotModified) => {
                if use_tmp_dir {
                    sync_cached_subnet_copy(&persist_dst, &tmp_dir.join(&file_name));
                }
                outcome.not_modified += 1;
            }
            Ok(ListFetchResult::Unchanged(bytes)) => {
                if use_tmp_dir
                    && matches!(
                        crypto_gen::write_file_if_changed(tmp_dir.join(&file_name), &bytes),
                        Ok(true)
                    )
                {
                    outcome.any_changed = true;
                }
                outcome.unchanged += 1;
            }
            Err(last_err) => {
                outcome.failed += 1;
                if outcome.last_error.is_none() {
                    outcome.last_error = Some(last_err);
                }
                if persist_dst.exists() {
                    if use_tmp_dir {
                        sync_cached_subnet_copy(&persist_dst, &tmp_dir.join(&file_name));
                    }
                    outcome.cached += 1;
                }
            }
        }
    }
    outcome
}

fn sync_cached_subnet_copy(persist_dst: &Path, tmp_dst: &Path) {
    if let Ok(existing) = std::fs::read(persist_dst)
        && !existing.is_empty()
    {
        if let Some(parent) = tmp_dst.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = crypto_gen::write_file_if_changed(tmp_dst, &existing);
    }
}

pub(crate) fn collect_remote_plain_list_urls(d: &crate::store::RouterStoreData) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    let mut push_url = |raw: &str| {
        let clean = raw.trim();
        if crate::config_gen::is_remote_ruleset_url(clean)
            && crate::config_gen::infer_ruleset_format(clean) == Some("plain")
            && !urls.iter().any(|existing| existing == clean)
        {
            urls.push(clean.to_string());
        }
    };
    for c in &d.conditions {
        if !c.enabled {
            continue;
        }
        for r in c
            .rule_set
            .iter()
            .chain(c.rule_set_with_subnets.iter())
            .chain(c.remote_domain_lists.iter())
            .chain(c.remote_subnet_lists.iter())
            .chain(c.domain_ip_lists.iter())
        {
            push_url(r);
        }
    }
    for s in &d.sections {
        if !s.enabled {
            continue;
        }
        for r in s
            .rule_set_urls
            .iter()
            .chain(s.rule_set_with_subnets.iter())
            .chain(s.domain_ip_lists.iter())
        {
            push_url(r);
        }
    }
    urls
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn sync_remote_plain_lists(
    core: &CoreManager,
    rulesets_dir: &Path,
    github_mirror: &str,
    proxy_opt: Option<&str>,
    fallback_proxy_opt: Option<&str>,
    urls: &[String],
    dead_hosts: &mut ListHostTracker,
    validators: &mut ListValidatorMap,
) -> SubnetSyncOutcome {
    let mut outcome = SubnetSyncOutcome {
        any_changed: false,
        downloaded: 0,
        not_modified: 0,
        unchanged: 0,
        cached: 0,
        failed: 0,
        last_error: None,
    };
    if urls.is_empty() {
        return outcome;
    }
    let _ = std::fs::create_dir_all(rulesets_dir);
    for url in urls {
        let candidates = build_ruleset_fetch_candidates(url, github_mirror);
        let persist_dst = rulesets_dir.join(format!(
            "{}.lst",
            crate::config_gen::custom_ruleset_tag("remote", url)
        ));
        let tmp_dst = crate::config_gen::remote_plain_ruleset_tmp_path(url);
        let use_tmp_dir = cfg!(target_os = "linux") && tmp_dst != persist_dst;
        if let Some(parent) = persist_dst.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if use_tmp_dir && let Some(parent) = tmp_dst.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let check_dst = if use_tmp_dir && tmp_dst.is_file() {
            &tmp_dst
        } else {
            &persist_dst
        };
        let existing_ok = std::fs::read_to_string(check_dst)
            .is_ok_and(|text| crate::config_gen::plain_ruleset_text_has_entries(&text));
        let fetched = fetch_list_conditionally(
            core,
            &candidates,
            check_dst,
            existing_ok,
            proxy_opt,
            fallback_proxy_opt,
            dead_hosts,
            validators,
            "plain",
            |bytes| {
                std::str::from_utf8(bytes)
                    .is_ok_and(crate::config_gen::plain_ruleset_text_has_entries)
            },
        )
        .await;

        match fetched {
            Ok(ListFetchResult::Changed(bytes)) => {
                if use_tmp_dir {
                    if matches!(
                        crypto_gen::write_file_if_changed(&tmp_dst, &bytes),
                        Ok(true)
                    ) {
                        outcome.any_changed = true;
                    }
                    if bytes.len() <= 524_288 {
                        if matches!(
                            crypto_gen::write_file_if_changed(&persist_dst, &bytes),
                            Ok(true)
                        ) {
                            outcome.any_changed = true;
                        }
                    } else {
                        let _ = std::fs::remove_file(&persist_dst);
                    }
                } else if matches!(
                    crypto_gen::write_file_if_changed(&persist_dst, &bytes),
                    Ok(true)
                ) {
                    outcome.any_changed = true;
                }
                outcome.downloaded += 1;
            }
            Ok(ListFetchResult::NotModified) => {
                if use_tmp_dir {
                    sync_cached_subnet_copy(&persist_dst, &tmp_dst);
                }
                outcome.not_modified += 1;
            }
            Ok(ListFetchResult::Unchanged(bytes)) => {
                if use_tmp_dir
                    && matches!(
                        crypto_gen::write_file_if_changed(&tmp_dst, &bytes),
                        Ok(true)
                    )
                {
                    outcome.any_changed = true;
                }
                outcome.unchanged += 1;
            }
            Err(last_err) => {
                outcome.failed += 1;
                if outcome.last_error.is_none() {
                    outcome.last_error = Some(last_err);
                }
                if persist_dst.exists() {
                    if use_tmp_dir {
                        sync_cached_subnet_copy(&persist_dst, &tmp_dst);
                    }
                    outcome.cached += 1;
                }
            }
        }
    }
    outcome
}

pub(crate) fn collect_remote_subnet_ruleset_urls(d: &crate::store::RouterStoreData) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    let mut push_url = |raw: &str| {
        let clean = raw.trim();
        if crate::config_gen::is_remote_ruleset_url(clean)
            && matches!(
                crate::config_gen::infer_ruleset_format(clean),
                Some("binary" | "source" | "adblock")
            )
            && !urls.iter().any(|existing| existing == clean)
        {
            urls.push(clean.to_string());
        }
    };
    for c in &d.conditions {
        if !c.enabled {
            continue;
        }
        for r in c
            .rule_set
            .iter()
            .chain(c.rule_set_with_subnets.iter())
            .chain(c.remote_domain_lists.iter())
            .chain(c.remote_subnet_lists.iter())
            .chain(c.domain_ip_lists.iter())
        {
            push_url(r);
        }
    }
    for s in &d.sections {
        if !s.enabled {
            continue;
        }
        for r in s
            .rule_set_urls
            .iter()
            .chain(s.rule_set_with_subnets.iter())
            .chain(s.domain_ip_lists.iter())
        {
            push_url(r);
        }
    }
    urls
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn sync_community_trs_lists_with_catalog(
    core: &CoreManager,
    rulesets_dir: &Path,
    github_mirror: &str,
    proxy_opt: Option<&str>,
    fallback_proxy_opt: Option<&str>,
    list_names: &[String],
    low_ram: bool,
    dead_hosts: &mut ListHostTracker,
    validators: &mut ListValidatorMap,
    catalog: Option<&crate::tdlt::CatalogIndex>,
) -> SubnetSyncOutcome {
    let mut outcome = SubnetSyncOutcome {
        any_changed: false,
        downloaded: 0,
        not_modified: 0,
        unchanged: 0,
        cached: 0,
        failed: 0,
        last_error: None,
    };
    if list_names.is_empty() {
        return outcome;
    }
    let _ = std::fs::create_dir_all(rulesets_dir);
    for clean in list_names {
        let canonical = crate::config_gen::resolve_tachyon_list_canonical_name(clean, low_ram);
        let base_url = format!(
            "https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon/{canonical}.trs"
        );
        let candidates = build_ruleset_fetch_candidates(&base_url, github_mirror);
        let dst = rulesets_dir.join(format!("{clean}.trs"));
        let stale_srs = rulesets_dir.join(format!("{clean}.srs"));
        let _ = std::fs::remove_file(&stale_srs);
        match try_sync_trs_via_catalog_delta(
            core,
            catalog,
            &canonical,
            &[dst.as_path()],
            &candidates,
            github_mirror,
            proxy_opt,
            fallback_proxy_opt,
            dead_hosts,
            validators,
        )
        .await
        {
            TrsDeltaAttempt::UpToDate => {
                outcome.not_modified += 1;
                continue;
            }
            TrsDeltaAttempt::DeltaApplied(patched) => {
                if matches!(crypto_gen::write_file_if_changed(&dst, &patched), Ok(true)) {
                    outcome.any_changed = true;
                }
                outcome.downloaded += 1;
                continue;
            }
            TrsDeltaAttempt::FallbackFull => {}
        }
        let existing_ok = CoreManager::file_has_valid_trs_magic(&dst);
        let expected_trs_sha = catalog
            .and_then(|c| c.lists.iter().find(|e| e.id == canonical))
            .and_then(|e| e.sha256_trs.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        match fetch_list_conditionally(
            core,
            &candidates,
            &dst,
            existing_ok,
            proxy_opt,
            fallback_proxy_opt,
            dead_hosts,
            validators,
            ".trs",
            |bytes| {
                CoreManager::bytes_have_valid_trs_magic(bytes)
                    && expected_trs_sha
                        .as_deref()
                        .is_none_or(|exp| crate::tdlt::sha256_hex(bytes).eq_ignore_ascii_case(exp))
            },
        )
        .await
        {
            Ok(result @ ListFetchResult::Changed(_)) => {
                if apply_list_fetch(&dst, &result) {
                    outcome.any_changed = true;
                }
                outcome.downloaded += 1;
            }
            Ok(ListFetchResult::NotModified) => {
                outcome.not_modified += 1;
            }
            Ok(ListFetchResult::Unchanged(_)) => {
                outcome.unchanged += 1;
            }
            Err(item_err) => {
                outcome.failed += 1;
                if outcome.last_error.is_none() {
                    outcome.last_error = Some(format!(
                        "{item_err} (все источники недоступны для {canonical}.trs)"
                    ));
                }
                if CoreManager::file_has_valid_trs_magic(&dst) {
                    outcome.cached += 1;
                } else if dst.exists() {
                    let _ = std::fs::remove_file(&dst);
                }
            }
        }
    }
    outcome
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn sync_remote_subnet_rulesets(
    core: &CoreManager,
    rulesets_dir: &Path,
    github_mirror: &str,
    proxy_opt: Option<&str>,
    fallback_proxy_opt: Option<&str>,
    urls: &[String],
    dead_hosts: &mut ListHostTracker,
    validators: &mut ListValidatorMap,
    catalog: Option<&crate::tdlt::CatalogIndex>,
) -> SubnetSyncOutcome {
    let mut outcome = SubnetSyncOutcome {
        any_changed: false,
        downloaded: 0,
        not_modified: 0,
        unchanged: 0,
        cached: 0,
        failed: 0,
        last_error: None,
    };
    if urls.is_empty() {
        return outcome;
    }
    let _ = std::fs::create_dir_all(rulesets_dir);
    for url in urls {
        let Some(ext) = crate::config_gen::ruleset_url_ext(url) else {
            continue;
        };
        let tag = crate::config_gen::custom_ruleset_tag("remote", url);
        let persist_dst = rulesets_dir.join(format!("{tag}.{ext}"));
        let tmp_dst =
            crate::config_gen::remote_ruleset_tmp_path(url).unwrap_or_else(|| persist_dst.clone());
        let use_tmp_dir = cfg!(target_os = "linux") && tmp_dst != persist_dst;
        if let Some(parent) = persist_dst.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if use_tmp_dir && let Some(parent) = tmp_dst.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let fmt = crate::config_gen::infer_ruleset_format(url);
        let is_trs = url
            .split(['?', '#'])
            .next()
            .unwrap_or(url)
            .trim()
            .to_ascii_lowercase()
            .ends_with(".trs");
        let is_srs = url
            .split(['?', '#'])
            .next()
            .unwrap_or(url)
            .trim()
            .to_ascii_lowercase()
            .ends_with(".srs");
        let validator = |bytes: &[u8]| -> bool {
            if is_trs {
                CoreManager::bytes_have_valid_trs_magic(bytes)
            } else if is_srs {
                bytes.len() >= 4 && bytes.starts_with(b"SRS")
            } else if fmt == Some("source") {
                serde_json::from_slice::<Value>(bytes).is_ok()
            } else {
                !bytes.is_empty()
            }
        };
        let check_dst = if use_tmp_dir && tmp_dst.is_file() {
            &tmp_dst
        } else {
            &persist_dst
        };
        let existing_ok = std::fs::read(check_dst).is_ok_and(|b| validator(&b));
        let candidates = build_ruleset_fetch_candidates(url, github_mirror);
        if is_trs && let Some(canonical_id) = extract_tachyon_lists_trs_id(url) {
            match try_sync_trs_via_catalog_delta(
                core,
                catalog,
                &canonical_id,
                &[tmp_dst.as_path(), persist_dst.as_path()],
                &candidates,
                github_mirror,
                proxy_opt,
                fallback_proxy_opt,
                dead_hosts,
                validators,
            )
            .await
            {
                TrsDeltaAttempt::UpToDate => {
                    if use_tmp_dir {
                        sync_cached_subnet_copy(&persist_dst, &tmp_dst);
                    }
                    outcome.not_modified += 1;
                    continue;
                }
                TrsDeltaAttempt::DeltaApplied(bytes) => {
                    if use_tmp_dir {
                        if matches!(
                            crypto_gen::write_file_if_changed(&tmp_dst, &bytes),
                            Ok(true)
                        ) {
                            outcome.any_changed = true;
                        }
                        if bytes.len() <= 524_288 {
                            if matches!(
                                crypto_gen::write_file_if_changed(&persist_dst, &bytes),
                                Ok(true)
                            ) {
                                outcome.any_changed = true;
                            }
                        } else {
                            let _ = std::fs::remove_file(&persist_dst);
                        }
                    } else if matches!(
                        crypto_gen::write_file_if_changed(&persist_dst, &bytes),
                        Ok(true)
                    ) {
                        outcome.any_changed = true;
                    }
                    outcome.downloaded += 1;
                    continue;
                }
                TrsDeltaAttempt::FallbackFull => {}
            }
        }
        let fetched = fetch_list_conditionally(
            core,
            &candidates,
            check_dst,
            existing_ok,
            proxy_opt,
            fallback_proxy_opt,
            dead_hosts,
            validators,
            if fmt == Some("source") {
                "json"
            } else {
                "ruleset"
            },
            validator,
        )
        .await;

        match fetched {
            Ok(ListFetchResult::Changed(bytes)) => {
                if use_tmp_dir {
                    if matches!(
                        crypto_gen::write_file_if_changed(&tmp_dst, &bytes),
                        Ok(true)
                    ) {
                        outcome.any_changed = true;
                    }
                    if bytes.len() <= 524_288 {
                        if matches!(
                            crypto_gen::write_file_if_changed(&persist_dst, &bytes),
                            Ok(true)
                        ) {
                            outcome.any_changed = true;
                        }
                    } else {
                        let _ = std::fs::remove_file(&persist_dst);
                    }
                } else if matches!(
                    crypto_gen::write_file_if_changed(&persist_dst, &bytes),
                    Ok(true)
                ) {
                    outcome.any_changed = true;
                }
                outcome.downloaded += 1;
            }
            Ok(ListFetchResult::NotModified) => {
                if use_tmp_dir {
                    sync_cached_subnet_copy(&persist_dst, &tmp_dst);
                }
                outcome.not_modified += 1;
            }
            Ok(ListFetchResult::Unchanged(bytes)) => {
                if use_tmp_dir
                    && matches!(
                        crypto_gen::write_file_if_changed(&tmp_dst, &bytes),
                        Ok(true)
                    )
                {
                    outcome.any_changed = true;
                }
                outcome.unchanged += 1;
            }
            Err(last_err) => {
                outcome.failed += 1;
                if outcome.last_error.is_none() {
                    outcome.last_error = Some(last_err);
                }
                if persist_dst.exists() {
                    if use_tmp_dir {
                        sync_cached_subnet_copy(&persist_dst, &tmp_dst);
                    }
                    outcome.cached += 1;
                }
            }
        }
    }
    outcome
}

pub(crate) async fn sync_missing_remote_plain_lists(
    core: &CoreManager,
    d: &crate::store::RouterStoreData,
) -> bool {
    if cfg!(test) {
        return false;
    }
    let rulesets_dir = crate::diagnostics::effective_rulesets_dir(&d.settings);
    let rulesets_dir_str = rulesets_dir.to_string_lossy().into_owned();
    let missing_plain: Vec<String> = collect_remote_plain_list_urls(d)
        .into_iter()
        .filter(|u| {
            crate::config_gen::find_remote_plain_cached_file(&rulesets_dir_str, u).is_none()
        })
        .collect();
    let missing_subnet: Vec<String> = collect_remote_subnet_ruleset_urls(d)
        .into_iter()
        .filter(|u| {
            crate::config_gen::find_remote_ruleset_cached_file(&rulesets_dir_str, u).is_none()
        })
        .collect();
    if missing_plain.is_empty() && missing_subnet.is_empty() {
        return false;
    }
    let proxy_opt = CoreManager::resolve_lists_download_proxy_url(&core.state, d);
    let fallback_proxy_opt = if proxy_opt.is_none() {
        CoreManager::resolve_fallback_local_proxy_url(&core.state, d)
    } else {
        None
    };
    let mut dead_hosts = ListHostTracker::default();
    let mut validators = read_list_validators();
    let total_missing = missing_plain.len() + missing_subnet.len();
    let budget_secs = (6 * total_missing as u64).clamp(6, 18);
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(budget_secs), async {
        let p_res = sync_remote_plain_lists(
            core,
            &rulesets_dir,
            &d.settings.github_mirror,
            proxy_opt.as_deref(),
            fallback_proxy_opt.as_deref(),
            &missing_plain,
            &mut dead_hosts,
            &mut validators,
        )
        .await;
        let s_res = sync_remote_subnet_rulesets(
            core,
            &rulesets_dir,
            &d.settings.github_mirror,
            proxy_opt.as_deref(),
            fallback_proxy_opt.as_deref(),
            &missing_subnet,
            &mut dead_hosts,
            &mut validators,
            None,
        )
        .await;
        p_res.any_changed || s_res.any_changed
    })
    .await;
    match outcome {
        Ok(changed) => {
            write_list_validators(&validators);
            changed
        }
        Err(_) => false,
    }
}

fn report_list_apply(mut report: Value, apply: anyhow::Result<()>) -> Value {
    if apply.is_err() {
        // Core errors may include private URLs or configuration details.
        report.set_bool("ok", false);
        report["result"]["apply_failed"] = json!(true);
        let summary = report["result"]["message"].as_str().unwrap_or_default();
        report["result"]["message"] = json!(format!(
            "Не удалось применить изменения списков в Tachyon Core. {summary}"
        ));
    }
    report
}

pub(crate) async fn perform_list_update(core: &CoreManager) -> Value {
    let low_ram = {
        #[cfg(target_os = "linux")]
        {
            std::fs::read_to_string("/proc/meminfo")
                .ok()
                .and_then(|raw| {
                    raw.lines()
                        .find_map(|l| l.strip_prefix("MemTotal:"))
                        .and_then(|rest| rest.split_whitespace().next())
                        .and_then(|tok| tok.parse::<u64>().ok())
                })
                .is_some_and(|kb| kb > 0 && kb <= 256 * 1024)
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    };
    let (
        rulesets_dir,
        github_mirror,
        list_names,
        subnet_services,
        remote_plain_urls,
        remote_subnet_urls,
        proxy_opt,
        fallback_proxy_opt,
    ) = {
        let d = core.state.data.read().await;
        let (names, subnets) = collect_community_sync_targets(&d);
        let plain_urls = collect_remote_plain_list_urls(&d);
        let subnet_urls = collect_remote_subnet_ruleset_urls(&d);
        let px = CoreManager::resolve_lists_download_proxy_url(&core.state, &d);
        let fb = if px.is_none() {
            CoreManager::resolve_fallback_local_proxy_url(&core.state, &d)
        } else {
            None
        };
        (
            crate::diagnostics::effective_rulesets_dir(&d.settings),
            d.settings.github_mirror.clone(),
            names,
            subnets,
            plain_urls,
            subnet_urls,
            px,
            fb,
        )
    };
    let mut any_changed = false;
    let mut downloaded_fresh = 0u64;
    let mut unchanged_count = 0u64;
    let mut not_modified_count = 0u64;
    let mut kept_cached = 0u64;
    let mut failed_count = 0u64;
    let mut last_error: Option<String> = None;
    let mut dead_hosts = ListHostTracker::default();
    let mut validators = read_list_validators();
    let has_any_trs_targets = !list_names.is_empty()
        || remote_subnet_urls
            .iter()
            .any(|u| extract_tachyon_lists_trs_id(u).is_some());
    let catalog = if has_any_trs_targets {
        fetch_tachyon_lists_catalog(
            core,
            &github_mirror,
            proxy_opt.as_deref(),
            fallback_proxy_opt.as_deref(),
            &mut dead_hosts,
        )
        .await
    } else {
        None
    };
    let attempted_lists = (list_names.len()
        + subnet_services.len()
        + remote_plain_urls.len()
        + remote_subnet_urls.len()) as u64;
    let trs_outcome = Box::pin(sync_community_trs_lists_with_catalog(
        core,
        &rulesets_dir,
        &github_mirror,
        proxy_opt.as_deref(),
        fallback_proxy_opt.as_deref(),
        &list_names,
        low_ram,
        &mut dead_hosts,
        &mut validators,
        catalog.as_ref(),
    ))
    .await;
    if trs_outcome.any_changed {
        any_changed = true;
    }
    downloaded_fresh += trs_outcome.downloaded;
    unchanged_count += trs_outcome.unchanged;
    not_modified_count += trs_outcome.not_modified;
    kept_cached += trs_outcome.cached;
    failed_count += trs_outcome.failed;
    if last_error.is_none() {
        last_error = trs_outcome.last_error.clone();
    }
    let sub_outcome = Box::pin(sync_community_subnet_lists(
        core,
        &rulesets_dir,
        &github_mirror,
        proxy_opt.as_deref(),
        fallback_proxy_opt.as_deref(),
        &subnet_services,
        &mut dead_hosts,
        &mut validators,
    ))
    .await;
    let plain_outcome = Box::pin(sync_remote_plain_lists(
        core,
        &rulesets_dir,
        &github_mirror,
        proxy_opt.as_deref(),
        fallback_proxy_opt.as_deref(),
        &remote_plain_urls,
        &mut dead_hosts,
        &mut validators,
    ))
    .await;
    let subnet_ruleset_outcome = Box::pin(sync_remote_subnet_rulesets(
        core,
        &rulesets_dir,
        &github_mirror,
        proxy_opt.as_deref(),
        fallback_proxy_opt.as_deref(),
        &remote_subnet_urls,
        &mut dead_hosts,
        &mut validators,
        catalog.as_ref(),
    ))
    .await;
    write_list_validators(&validators);
    for outcome in [&sub_outcome, &plain_outcome, &subnet_ruleset_outcome] {
        if outcome.any_changed {
            any_changed = true;
        }
        downloaded_fresh += outcome.downloaded;
        unchanged_count += outcome.unchanged;
        not_modified_count += outcome.not_modified;
        kept_cached += outcome.cached;
        failed_count += outcome.failed;
        if last_error.is_none() {
            last_error = outcome.last_error.clone();
        }
    }
    let apply = if any_changed && !core.is_manually_stopped() {
        Box::pin(core.apply_or_reload_force_rulesets()).await
    } else {
        Ok(())
    };
    let synced_total = downloaded_fresh + unchanged_count + not_modified_count + kept_cached;
    let cnt = if synced_total > 0 {
        synced_total
    } else {
        std::fs::read_dir(&rulesets_dir)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| {
                        e.path()
                            .extension()
                            .and_then(|x| x.to_str())
                            .is_some_and(|ext| ext == "trs" || ext == "srs")
                    })
                    .count() as u64
            })
            .unwrap_or(0)
    };
    let checked_ok = downloaded_fresh + unchanged_count + not_modified_count;
    if attempted_lists > 0 && checked_ok == 0 && failed_count > 0 {
        let err_tail = last_error
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("источники недоступны");
        let cached_note = if kept_cached > 0 {
            format!(", использован локальный кеш: {kept_cached}")
        } else {
            String::new()
        };
        return json!({
            "ok": false,
            "result": {
                "lists_count": cnt,
                "downloaded_count": downloaded_fresh,
                "not_modified": not_modified_count,
                "unchanged": unchanged_count,
                "cached_count": kept_cached,
                "failed_count": failed_count,
                "changed": any_changed,
                "last_error": last_error,
                "rulesets_dir": rulesets_dir.to_string_lossy(),
                "message": format!("Не удалось скачать списки правил (ошибок: {failed_count} из {attempted_lists}{cached_note}): {err_tail}")
            }
        });
    }
    let report = if failed_count > 0 {
        json!({
            "ok": true,
            "result": {
                "lists_count": cnt,
                "downloaded_count": downloaded_fresh,
                "not_modified": not_modified_count,
                "unchanged": unchanged_count,
                "cached_count": kept_cached,
                "failed_count": failed_count,
                "partial": true,
                "changed": any_changed,
                "last_error": last_error,
                "rulesets_dir": rulesets_dir.to_string_lossy(),
                "message": format!("Обновлено списков: {downloaded_fresh}, без изменений: {}, из кеша: {kept_cached}, ошибок загрузки: {failed_count}", unchanged_count + not_modified_count)
            }
        })
    } else {
        json!({
            "ok": true,
            "result": {
                "lists_count": cnt,
                "downloaded_count": downloaded_fresh,
                "not_modified": not_modified_count,
                "unchanged": unchanged_count,
                "cached_count": kept_cached,
                "failed_count": 0,
                "changed": any_changed,
                "rulesets_dir": rulesets_dir.to_string_lossy(),
                "message": format!("Списки проверены: обновлено {downloaded_fresh}, без изменений {}", unchanged_count + not_modified_count)
            }
        })
    };
    report_list_apply(report, apply)
}

fn record_completed_list_status(job_id: &str, res: &Value) -> i64 {
    let ok = res.get("ok").and_then(Value::as_bool).unwrap_or(false);
    let msg = res
        .pointer("/result/message")
        .and_then(Value::as_str)
        .unwrap_or("Списки обновлены")
        .to_string();
    let cnt = res
        .pointer("/result/lists_count")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let downloaded = res
        .pointer("/result/downloaded_count")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let not_modified = res
        .pointer("/result/not_modified")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let unchanged = res
        .pointer("/result/unchanged")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let failed_count = res
        .pointer("/result/failed_count")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let last_error = res
        .pointer("/result/last_error")
        .cloned()
        .unwrap_or(Value::Null);
    let updated_at = store::unix_now_secs();
    write_list_update_status(&json!({
        "success": ok,
        "job_id": job_id,
        "running": false,
        "completed": true,
        "status": if ok { "completed" } else { "failed" },
        "progress": if ok { "done" } else { "failed" },
        "message": msg,
        "updated": cnt,
        "downloaded": downloaded,
        "not_modified": not_modified,
        "unchanged": unchanged,
        "failed_count": failed_count,
        "last_error": last_error,
        "updated_at": updated_at,
        "exit_code": if ok { 0 } else { 1 },
    }));
    updated_at
}

pub(crate) async fn perform_list_update_and_record(core: &CoreManager, job_prefix: &str) -> Value {
    if LIST_UPDATE_IN_FLIGHT.swap(true, Ordering::SeqCst) {
        let st = read_list_update_status();
        return json!({
            "ok": false,
            "result": {
                "message": "Обновление списков уже выполняется",
                "failed_count": 0,
                "status": st
            }
        });
    }
    let now = store::unix_now_secs();
    let job_id = format!("{job_prefix}-{now}");
    let mut res = perform_list_update(core).await;
    let updated_at = record_completed_list_status(&job_id, &res);
    if let Some(obj) = res.get_mut("result").and_then(Value::as_object_mut) {
        obj.insert("updated_at".into(), json!(updated_at));
    }
    LIST_UPDATE_IN_FLIGHT.store(false, Ordering::SeqCst);
    res
}

pub async fn start_list_update_async(core: &Arc<CoreManager>) -> Value {
    if LIST_UPDATE_IN_FLIGHT.swap(true, Ordering::SeqCst) {
        return read_list_update_status();
    }
    let now = store::unix_now_secs();
    let job_id = format!("rust-list-{now}");
    let initial = json!({
        "success": true,
        "job_id": job_id,
        "running": true,
        "completed": false,
        "progress": "starting",
        "message": "Подготовка обновления списков...",
        "started_at": now,
        "exit_code": Value::Null,
    });
    write_list_update_status(&initial);

    let core_c = core.clone();
    tokio::spawn(async move {
        write_list_update_status(&json!({
            "success": true,
            "job_id": job_id,
            "running": true,
            "completed": false,
            "progress": "downloading",
            "message": "Скачивание списков и наборов правил...",
            "started_at": now,
        }));
        let res = Box::pin(perform_list_update(core_c.as_ref())).await;
        record_completed_list_status(&job_id, &res);
        LIST_UPDATE_IN_FLIGHT.store(false, Ordering::SeqCst);
    });
    initial
}

/// Run a synchronous one-shot rule-set update for CLI (`tachyon update-lists`).
pub async fn run_list_update_now(core: &Arc<CoreManager>) -> Value {
    if LIST_UPDATE_IN_FLIGHT.swap(true, Ordering::SeqCst) {
        return json!({
            "ok": false,
            "error": "List update already in progress"
        });
    }
    let now = store::unix_now_secs();
    let res = perform_list_update(core.as_ref()).await;
    record_completed_list_status(&format!("rust-list-cli-{now}"), &res);
    LIST_UPDATE_IN_FLIGHT.store(false, Ordering::SeqCst);
    res
}

pub async fn run_list_updates_if_due(core: &Arc<CoreManager>) -> bool {
    let (enabled, interval_spec) = {
        let d = core.state.data.read().await;
        (
            d.settings.list_update_enabled,
            d.settings.update_interval.clone(),
        )
    };
    if !enabled || list_interval_disabled(&interval_spec) {
        return false;
    }
    let interval_secs = interval_to_secs(if interval_spec.trim().is_empty() {
        "3h"
    } else {
        &interval_spec
    });
    let now = store::unix_now_secs();
    let last_updated = read_list_update_status()
        .get("updated_at")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if last_updated > 0 && now.saturating_sub(last_updated) < interval_secs {
        return false;
    }
    let _ = start_list_update_async(core).await;
    true
}

pub async fn start_list_update_if_due_async(core: &Arc<CoreManager>) -> Value {
    let (enabled, interval_spec) = {
        let d = core.state.data.read().await;
        (
            d.settings.list_update_enabled,
            d.settings.update_interval.clone(),
        )
    };
    if !enabled || list_interval_disabled(&interval_spec) {
        return json!({
            "success": true,
            "running": false,
            "completed": true,
            "due": false,
            "message": "Автообновление списков отключено"
        });
    }
    let interval_secs = interval_to_secs(if interval_spec.trim().is_empty() {
        "3h"
    } else {
        &interval_spec
    });
    let now = store::unix_now_secs();
    let cur = read_list_update_status();
    let last_updated = cur.get("updated_at").and_then(Value::as_i64).unwrap_or(0);
    if last_updated > 0 && now.saturating_sub(last_updated) < interval_secs {
        return json!({
            "success": true,
            "running": false,
            "completed": true,
            "due": false,
            "updated_at": last_updated,
            "message": "Списки актуальны"
        });
    }
    start_list_update_async(core).await
}

fn interval_to_secs(spec: &str) -> i64 {
    let s = spec.trim().to_ascii_lowercase();
    if let Some(h) = s.strip_suffix('h').and_then(|n| n.parse::<i64>().ok()) {
        return (h.max(1)) * 3600;
    }
    if let Some(d) = s.strip_suffix('d').and_then(|n| n.parse::<i64>().ok()) {
        return (d.max(1)) * 86400;
    }
    if let Some(m) = s.strip_suffix('m').and_then(|n| n.parse::<i64>().ok()) {
        return (m.max(5)) * 60;
    }
    12 * 3600
}

#[cfg(feature = "tg-bot")]
pub(crate) fn should_notify_update_available(d: &store::RouterStoreData, comp: &str) -> bool {
    if !d.telegram.enabled || !d.telegram.notify_update_available {
        return false;
    }
    if d.settings.component_auto_update_enabled {
        let canon = canonical_component(comp);
        if d.settings.component_auto_update_targets.is_empty()
            || d.settings
                .component_auto_update_targets
                .iter()
                .any(|t| t == "all" || canonical_component(t) == canon)
        {
            return false;
        }
    }
    true
}

#[cfg(not(feature = "tg-bot"))]
#[allow(dead_code)]
pub(crate) fn should_notify_update_available(_d: &store::RouterStoreData, _comp: &str) -> bool {
    false
}

#[allow(clippy::too_many_arguments)]
fn is_check_cache_stale_for(
    cache_path: &Path,
    now: i64,
    ttl: i64,
    canon: &str,
    actual_version: &str,
    actual_sha: &str,
    update_channel: &str,
    tachyon_version: &str,
) -> bool {
    let Ok(raw) = std::fs::read_to_string(cache_path) else {
        return true;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return true;
    };
    if !cached_check_matches_channel(&val, update_channel, actual_version, tachyon_version) {
        return true;
    }
    let expired = val
        .get("updated_at")
        .and_then(Value::as_i64)
        .map(|ts| now.saturating_sub(ts) >= ttl)
        .unwrap_or(true);
    if expired {
        return true;
    }
    let (_, mismatch) = reconcile_cached_check_entry(canon, val, actual_version, actual_sha);
    mismatch
}

fn is_cache_outdated(cache_path: &Path) -> bool {
    std::fs::read_to_string(cache_path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .and_then(|v| v.get("status").and_then(Value::as_str).map(str::to_string))
        .is_some_and(|s| is_update_available_status(&s))
}

async fn run_component_install_and_wait(core: &Arc<CoreManager>, comp: &str) {
    let job = start_component_action(core, comp, "install", None).await;
    let jid = job
        .get("job_id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if !jid.is_empty() {
        for _ in 0..45 {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let st = read_job_status(&jid);
            if st.get("running").and_then(Value::as_bool) != Some(true) {
                break;
            }
        }
    }
}

pub async fn maybe_run_auto_update_tick(core: &Arc<CoreManager>) {
    if AUTO_UPDATE_IN_FLIGHT.swap(true, Ordering::SeqCst) {
        return;
    }
    let _guard = ResetBoolOnDrop(&AUTO_UPDATE_IN_FLIGHT);

    let (
        update_channel,
        check_enabled,
        check_interval,
        auto_enabled,
        auto_mode,
        auto_time,
        win_start,
        win_end,
        max_conns,
        max_clients,
        targets,
    ) = {
        let d = core.state.data.read().await;
        (
            d.settings.component_update_channel.clone(),
            d.settings.component_update_check_enabled,
            d.settings.component_update_check_interval.clone(),
            d.settings.component_auto_update_enabled,
            d.settings.component_auto_update_mode.clone(),
            d.settings.component_auto_update_time.clone(),
            d.settings.component_auto_update_window_start.clone(),
            d.settings.component_auto_update_window_end.clone(),
            d.settings.component_auto_update_max_connections,
            d.settings.component_auto_update_max_clients,
            d.settings.component_auto_update_targets.clone(),
        )
    };

    if !check_enabled && !auto_enabled {
        return;
    }

    let now = store::unix_now_secs();
    let check_ttl = interval_to_secs(&check_interval);
    let cdir = check_cache_dir();
    let core_cache = cdir.join("sing_box.json");
    let tachyon_cache = cdir.join("tachyon.json");
    let core_ver = current_component_version(core, "sing_box").await;
    let core_stale = is_check_cache_stale_for(
        &core_cache,
        now,
        check_ttl,
        "sing_box",
        &core_ver,
        "",
        &update_channel,
        store::TACHYON_VERSION,
    );
    let tachyon_stale = is_check_cache_stale_for(
        &tachyon_cache,
        now,
        check_ttl,
        "tachyon",
        store::TACHYON_VERSION,
        store::TACHYON_COMMIT_SHA,
        &update_channel,
        store::TACHYON_VERSION,
    );

    let now_u64 = u64::try_from(now).unwrap_or(0);
    let last_core_fail = LAST_CORE_CHECK_FAIL_AT.load(Ordering::Relaxed);
    let core_due = core_stale
        && (last_core_fail == 0
            || now_u64.saturating_sub(last_core_fail) >= CHECK_FAIL_BACKOFF_SECS);
    let last_tachyon_fail = LAST_TACHYON_CHECK_FAIL_AT.load(Ordering::Relaxed);
    let tachyon_due = tachyon_stale
        && (last_tachyon_fail == 0
            || now_u64.saturating_sub(last_tachyon_fail) >= CHECK_FAIL_BACKOFF_SECS);

    if core_due || tachyon_due {
        let mut checked_comps: Vec<&'static str> = Vec::new();
        if core_due {
            let res = perform_check_update(core, "sing_box", None).await;
            if res.get("success").and_then(Value::as_bool) == Some(true) {
                LAST_CORE_CHECK_FAIL_AT.store(0, Ordering::Relaxed);
                checked_comps.push("sing_box");
            } else {
                LAST_CORE_CHECK_FAIL_AT.store(now_u64, Ordering::Relaxed);
            }
        }
        if tachyon_due {
            let res = perform_check_update(core, "tachyon", None).await;
            if res.get("success").and_then(Value::as_bool) == Some(true) {
                LAST_TACHYON_CHECK_FAIL_AT.store(0, Ordering::Relaxed);
                checked_comps.push("tachyon");
            } else {
                LAST_TACHYON_CHECK_FAIL_AT.store(now_u64, Ordering::Relaxed);
            }
        }

        if !checked_comps.is_empty() {
            let d_snap = core.state.data.read().await.clone();
            for comp in checked_comps {
                if !should_notify_update_available(&d_snap, comp) {
                    continue;
                }
                let cpath = cdir.join(format!("{comp}.json"));
                if let Ok(raw) = std::fs::read_to_string(&cpath)
                    && let Ok(v) = serde_json::from_str::<Value>(&raw)
                    && let Some(st) = v.get("status").and_then(Value::as_str)
                    && is_update_available_status(st)
                {
                    let cur = v
                        .get("current_version")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let latest = v
                        .get("latest_version")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let latest_sha = v
                        .get("latest_sha")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim();
                    let latest_label = if st == "outdated_same_release" && !latest_sha.is_empty() {
                        format!("{latest} ({})", short_sha(latest_sha))
                    } else if st == "outdated_same_release" {
                        format!("{latest} (новая сборка)")
                    } else {
                        latest.to_string()
                    };
                    #[cfg(feature = "tg-bot")]
                    crate::tg_bot::submit_update_available_notice(
                        &d_snap,
                        comp,
                        cur,
                        &latest_label,
                    );
                    #[cfg(not(feature = "tg-bot"))]
                    let _ = (&d_snap, comp, cur, &latest_label);
                }
            }
        }
    }

    if !auto_enabled {
        return;
    }

    if is_auto_update_mode_scheduled(&auto_mode) {
        let hhmm = local_hhmm_now();
        if !is_auto_update_schedule_due(&hhmm, &auto_time, &win_start, &win_end) {
            return;
        }
    }

    if max_conns > 0 || max_clients > 0 {
        let (conns, clients) = read_conntrack_load();
        if (max_conns > 0 && conns > max_conns) || (max_clients > 0 && clients > max_clients) {
            return;
        }
    }

    let wants_all = targets.is_empty() || targets.iter().any(|t| t == "all");
    let wants_core = wants_all || targets.iter().any(|t| canonical_component(t) == "sing_box");
    let wants_tachyon = wants_all || targets.iter().any(|t| canonical_component(t) == "tachyon");

    let space_failure = *CORE_SPACE_FAILURE.lock().unwrap_or_else(|e| e.into_inner());
    if wants_core
        && core_auto_install_allowed(space_failure, Instant::now())
        && is_cache_outdated(&core_cache)
    {
        run_component_install_and_wait(core, "sing_box").await;
    }
    if wants_tachyon && is_cache_outdated(&tachyon_cache) {
        run_component_install_and_wait(core, "tachyon").await;
    }
}

pub fn should_run_scheduled_core_restart(
    enabled: bool,
    now_unix: i64,
    last_run_unix: i64,
    hhmm_now: &str,
    target_hhmm: &str,
) -> bool {
    if !enabled {
        return false;
    }
    let target = target_hhmm.trim();
    if target.is_empty() {
        return false;
    }
    if last_run_unix > 0 && now_unix.saturating_sub(last_run_unix) < 20 * 3600 {
        return false;
    }
    is_auto_update_schedule_due(hhmm_now, target, "", "")
}

pub async fn maybe_run_scheduled_core_restart_tick(core: &Arc<CoreManager>) {
    if SCHEDULED_CORE_RESTART_IN_FLIGHT.swap(true, Ordering::SeqCst) {
        return;
    }
    let _guard = ResetBoolOnDrop(&SCHEDULED_CORE_RESTART_IN_FLIGHT);

    let (enabled, target_time) = {
        let d = core.state.data.read().await;
        (
            d.settings.scheduled_core_restart_enabled,
            d.settings.scheduled_core_restart_time.clone(),
        )
    };
    if !enabled || core.is_shutting_down() || core.is_manually_stopped() {
        return;
    }

    let now = store::unix_now_secs();
    let last_run = LAST_SCHEDULED_CORE_RESTART_AT.load(Ordering::Relaxed) as i64;
    if !should_run_scheduled_core_restart(enabled, now, last_run, &local_hhmm_now(), &target_time) {
        return;
    }

    LAST_SCHEDULED_CORE_RESTART_AT.store(u64::try_from(now).unwrap_or(0), Ordering::Relaxed);
    core.state.live.write().await.push_event(
        "info",
        "scheduler",
        &format!("Плановый перезапуск tachyon-core ({target_time})"),
    );
    if let Err(err) = core.restart().await {
        eprintln!("[tachyon] scheduled core restart failed: {err}");
        core.state.live.write().await.push_event(
            "warn",
            "scheduler",
            &format!("Ошибка планового перезапуска tachyon-core: {err}"),
        );
    }
}

struct ResetBoolOnDrop<'a>(&'a AtomicBool);
impl Drop for ResetBoolOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

pub const SAFE_UPDATE_PENDING_FILE: &str = "safe_update_pending.json";
pub const SAFE_UPDATE_GUARD_FILE: &str = "safe_update_guard.sh";
pub const SAFE_UPDATE_CONFIG_BACKUP_FILE: &str = "safe_update_config.yaml";
pub const SAFE_UPDATE_GUARD_PID_FILE: &str = "safe_update_guard.pid";
pub const SAFE_UPDATE_MIN_FREE_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SafeUpdatePendingState {
    pub component: String,
    pub target_version: String,
    pub previous_version: String,
    pub target_bin_path: String,
    pub backup_bin_path: String,
    pub config_path: String,
    pub config_backup_path: String,
    pub started_at: i64,
    pub deadline_at: i64,
    pub confirm_mins: u16,
    pub rollback_attempts: u32,
    pub max_rollback_attempts: u32,
    pub status: String,
    #[serde(default)]
    pub last_error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SafeUpdatePreflightReport {
    pub ready: bool,
    pub component: String,
    pub has_existing_backup: bool,
    pub can_create_backup: bool,
    pub has_saved_config: bool,
    pub free_bytes: Option<u64>,
    pub required_bytes: u64,
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

impl SafeUpdatePreflightReport {
    pub fn summary_error(&self) -> String {
        if self.errors.is_empty() {
            "Предварительная проверка безопасного обновления не пройдена".to_string()
        } else {
            format!(
                "Безопасное обновление заблокировано: {}",
                self.errors.join("; ")
            )
        }
    }
}

pub fn safe_update_pending_path(data_dir: &Path) -> PathBuf {
    data_dir.join(SAFE_UPDATE_PENDING_FILE)
}

pub fn safe_update_guard_path(data_dir: &Path) -> PathBuf {
    data_dir.join(SAFE_UPDATE_GUARD_FILE)
}

pub fn safe_update_config_backup_path(data_dir: &Path) -> PathBuf {
    data_dir
        .join("backups")
        .join(SAFE_UPDATE_CONFIG_BACKUP_FILE)
}

#[cfg_attr(not(unix), allow(dead_code))]
pub fn parse_df_avail_bytes(df_output: &str) -> Option<u64> {
    for line in df_output.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 4
            && let Ok(avail_kb) = cols[3].parse::<u64>()
        {
            return Some(avail_kb.saturating_mul(1024));
        }
    }
    None
}

pub fn query_available_space_bytes(path: &Path) -> Option<u64> {
    #[cfg(unix)]
    {
        let probe_path = if path.exists() {
            path
        } else {
            path.parent().unwrap_or_else(|| Path::new("/"))
        };
        let out = std::process::Command::new("df")
            .args(["-kP"])
            .arg(probe_path)
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let txt = String::from_utf8_lossy(&out.stdout);
        parse_df_avail_bytes(&txt)
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        None
    }
}

pub fn evaluate_safe_update_preflight(
    data_dir: &Path,
    config_path: &Path,
    component: &str,
    target_bin_path: Option<&Path>,
    avail_bytes: Option<u64>,
    min_free_bytes: u64,
) -> SafeUpdatePreflightReport {
    let norm_comp = snapshots::normalize_backup_component(component)
        .unwrap_or(component)
        .to_string();
    let has_existing_backup = snapshots::read_backup_meta(data_dir, &norm_comp).is_some();
    let can_create_backup = target_bin_path.is_some_and(|p| p.is_file());
    let has_saved_config = config_path.is_file();

    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    if !has_existing_backup && !can_create_backup {
        errors.push(format!(
            "отсутствует резервный комплект для '{norm_comp}' и исходный бинарный файл"
        ));
    }

    if !has_saved_config {
        errors.push(format!(
            "отсутствует сохранённая конфигурация '{}'",
            config_path.display()
        ));
    }

    if let Some(avail) = avail_bytes {
        if avail < min_free_bytes {
            errors.push(format!(
                "недостаточно свободного места: доступно {} КБ, требуется {} КБ",
                avail / 1024,
                min_free_bytes / 1024
            ));
        }
    } else {
        warnings.push("не удалось проверить свободное место на разделе".to_string());
    }

    SafeUpdatePreflightReport {
        ready: errors.is_empty(),
        component: norm_comp,
        has_existing_backup,
        can_create_backup,
        has_saved_config,
        free_bytes: avail_bytes,
        required_bytes: min_free_bytes,
        errors,
        warnings,
    }
}

fn write_atomic_with_mode(path: &Path, bytes: &[u8], mode: u32) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(mode))?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    if std::fs::rename(&tmp, path).is_err() {
        std::fs::copy(&tmp, path)?;
        let _ = std::fs::remove_file(&tmp);
    }
    Ok(())
}

pub fn write_safe_update_pending(
    data_dir: &Path,
    pending: &SafeUpdatePendingState,
) -> anyhow::Result<PathBuf> {
    let path = safe_update_pending_path(data_dir);
    let body = crate::store::to_json_vec_pretty_via_compact(pending)?;
    write_atomic_with_mode(&path, &body, 0o600)?;
    Ok(path)
}

pub fn read_safe_update_pending(data_dir: &Path) -> Option<SafeUpdatePendingState> {
    let path = safe_update_pending_path(data_dir);
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn clear_safe_update_pending(data_dir: &Path) {
    let _ = std::fs::remove_file(safe_update_pending_path(data_dir));
    let _ = std::fs::remove_file(safe_update_config_backup_path(data_dir));
    let _ = std::fs::remove_file(data_dir.join(SAFE_UPDATE_GUARD_PID_FILE));
    remove_safe_update_cron_entry(data_dir);
}

pub fn render_safe_update_guard_script(
    data_dir: &Path,
    init_tachyon: &Path,
    init_core: &Path,
) -> String {
    let data_dir_s = data_dir.display();
    let init_t_s = init_tachyon.display();
    let init_c_s = init_core.display();
    format!(
        r#"#!/bin/sh
set -eu

DATA_DIR="${{TACHYON_SAFE_UPDATE_DIR:-{data_dir_s}}}"
PENDING_FILE="$DATA_DIR/safe_update_pending.json"
PID_FILE="$DATA_DIR/safe_update_guard.pid"
INIT_TACHYON="{init_t_s}"
INIT_CORE="{init_c_s}"
MODE="${{1:-daemon}}"

extract_json_str() {{
    key="$1"
    sed -n "s/.*\"$key\"[[:space:]]*:[[:space:]]*\"\([^\"]*\)\".*/\1/p" "$PENDING_FILE" | head -n 1
}}

extract_json_num() {{
    key="$1"
    sed -n "s/.*\"$key\"[[:space:]]*:[[:space:]]*\([0-9][0-9]*\).*/\1/p" "$PENDING_FILE" | head -n 1
}}

perform_rollback() {{
    status="$(extract_json_str status || true)"
    [ "$status" = "pending" ] || exit 0

    attempts="$(extract_json_num rollback_attempts || echo 0)"
    max_attempts="$(extract_json_num max_rollback_attempts || echo 1)"
    [ -n "$attempts" ] || attempts=0
    [ -n "$max_attempts" ] || max_attempts=1
    if [ "$attempts" -ge "$max_attempts" ]; then
        exit 0
    fi

    target_bin="$(extract_json_str target_bin_path || true)"
    backup_bin="$(extract_json_str backup_bin_path || true)"
    config_path="$(extract_json_str config_path || true)"
    config_backup="$(extract_json_str config_backup_path || true)"
    component="$(extract_json_str component || true)"

    next_attempts=$((attempts + 1))
    tmp_pending="$PENDING_FILE.tmp.$$"
    sed -e "s/\"status\"[[:space:]]*:[[:space:]]*\"pending\"/\"status\": \"rolled_back\"/" \
        -e "s/\"rollback_attempts\"[[:space:]]*:[[:space:]]*$attempts/\"rollback_attempts\": $next_attempts/" \
        "$PENDING_FILE" > "$tmp_pending"
    chmod 600 "$tmp_pending" 2>/dev/null || true
    mv -f "$tmp_pending" "$PENDING_FILE"

    if [ -n "$backup_bin" ] && [ -f "$backup_bin" ] && [ -n "$target_bin" ]; then
        cp "$backup_bin" "$target_bin.rollback.tmp"
        chmod 755 "$target_bin.rollback.tmp" 2>/dev/null || true
        mv -f "$target_bin.rollback.tmp" "$target_bin"
    fi

    if [ -n "$config_backup" ] && [ -f "$config_backup" ] && [ -n "$config_path" ]; then
        cp "$config_backup" "$config_path.rollback.tmp"
        chmod 600 "$config_path.rollback.tmp" 2>/dev/null || true
        mv -f "$config_path.rollback.tmp" "$config_path"
    fi

    UI_RESTORE_MAP="$DATA_DIR/backups/tachyon/ui_assets/restore_map.txt"
    if [ "$component" = "tachyon" ] && [ -f "$UI_RESTORE_MAP" ]; then
        while IFS='|' read -r slot dst existed; do
            [ -n "$slot" ] && [ -n "$dst" ] || continue
            case "$slot" in *..*|*/*) continue ;; esac
            if [ "$existed" = "1" ] && [ -d "$DATA_DIR/backups/tachyon/ui_assets/$slot" ]; then
                rm -rf "$dst" 2>/dev/null || true
                mkdir -p "$dst" 2>/dev/null || true
                cp -r "$DATA_DIR/backups/tachyon/ui_assets/$slot/." "$dst/" 2>/dev/null || true
            elif [ "$existed" = "0" ] && [ -e "$dst" ]; then
                rm -rf "$dst" 2>/dev/null || true
            fi
        done < "$UI_RESTORE_MAP"
        rm -f /tmp/luci-indexcache* 2>/dev/null || true
        rm -rf /tmp/luci-modulecache/* 2>/dev/null || true
    fi

    if [ -f /etc/crontabs/root ]; then
        grep -v "safe_update_guard.sh" /etc/crontabs/root > /etc/crontabs/root.tmp.$$ 2>/dev/null || true
        mv -f /etc/crontabs/root.tmp.$$ /etc/crontabs/root 2>/dev/null || true
    fi

    if [ "$component" = "tachyon-core" ] && [ -x "$INIT_CORE" ]; then
        "$INIT_CORE" restart >/dev/null 2>&1 || true
    elif [ -x "$INIT_TACHYON" ]; then
        "$INIT_TACHYON" restart >/dev/null 2>&1 || true
    elif [ -x "$INIT_CORE" ]; then
        "$INIT_CORE" restart >/dev/null 2>&1 || true
    fi
    exit 0
}}

check_once() {{
    [ -f "$PENDING_FILE" ] || exit 0
    status="$(extract_json_str status || true)"
    [ "$status" = "pending" ] || exit 0
    deadline="$(extract_json_num deadline_at || echo 0)"
    [ -n "$deadline" ] || deadline=0
    now="$(date +%s)"
    if [ "$now" -ge "$deadline" ]; then
        perform_rollback
    fi
}}

if [ "$MODE" = "--once" ]; then
    check_once
    exit 0
fi

echo "$$" > "$PID_FILE" 2>/dev/null || true
while [ -f "$PENDING_FILE" ]; do
    check_once
    sleep 15
done
rm -f "$PID_FILE" 2>/dev/null || true
"#
    )
}

pub fn write_safe_update_guard_script(
    data_dir: &Path,
    init_tachyon: &Path,
    init_core: &Path,
) -> anyhow::Result<PathBuf> {
    let path = safe_update_guard_path(data_dir);
    let script = render_safe_update_guard_script(data_dir, init_tachyon, init_core);
    write_atomic_with_mode(&path, script.as_bytes(), 0o755)?;
    Ok(path)
}

fn ensure_safe_update_cron_entry(guard_path: &Path) {
    #[cfg(target_os = "linux")]
    {
        let crontab = Path::new("/etc/crontabs/root");
        if !crontab.parent().is_some_and(|p| p.is_dir()) {
            return;
        }
        let existing = std::fs::read_to_string(crontab).unwrap_or_default();
        let line = format!(
            "* * * * * /bin/sh \"{}\" --once >/dev/null 2>&1",
            guard_path.display()
        );
        if existing.lines().any(|l| l.contains(SAFE_UPDATE_GUARD_FILE)) {
            return;
        }
        let mut next = existing;
        if !next.is_empty() && !next.ends_with('\n') {
            next.push('\n');
        }
        next.push_str(&line);
        next.push('\n');
        let _ = write_atomic_with_mode(crontab, next.as_bytes(), 0o600);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = guard_path;
}

fn remove_safe_update_cron_entry(data_dir: &Path) {
    #[cfg(target_os = "linux")]
    {
        let _ = data_dir;
        let crontab = Path::new("/etc/crontabs/root");
        if let Ok(existing) = std::fs::read_to_string(crontab)
            && existing.lines().any(|l| l.contains(SAFE_UPDATE_GUARD_FILE))
        {
            let filtered: Vec<&str> = existing
                .lines()
                .filter(|l| !l.contains(SAFE_UPDATE_GUARD_FILE))
                .collect();
            let mut next = filtered.join("\n");
            if !next.is_empty() {
                next.push('\n');
            }
            let _ = write_atomic_with_mode(crontab, next.as_bytes(), 0o600);
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = data_dir;
}

fn kill_safe_update_guard_process(data_dir: &Path) {
    #[cfg(unix)]
    {
        let pid_file = data_dir.join(SAFE_UPDATE_GUARD_PID_FILE);
        if let Ok(raw) = std::fs::read_to_string(&pid_file)
            && let Ok(pid) = raw.trim().parse::<u32>()
            && pid > 1
        {
            let _ = std::process::Command::new("kill")
                .arg(pid.to_string())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        let _ = std::fs::remove_file(pid_file);
    }
    #[cfg(not(unix))]
    let _ = data_dir;
}

#[cfg_attr(not(unix), allow(dead_code))]
fn build_safe_update_guard_launch_script() -> &'static str {
    concat!(
        "trap '' HUP TERM INT; ",
        "[ -w /sys/fs/cgroup/cgroup.procs ] && { printf '0\\n' > /sys/fs/cgroup/cgroup.procs 2>/dev/null || true; printf '%s\\n' \"$$\" > /sys/fs/cgroup/cgroup.procs 2>/dev/null || true; }; ",
        "exec /bin/sh \"$1\" daemon"
    )
}

fn spawn_safe_update_guard(guard_path: &Path) {
    #[cfg(unix)]
    {
        let guard_str = guard_path.display().to_string();
        let _ = spawn_detached_unix_shell(build_safe_update_guard_launch_script(), &[&guard_str]);
    }
    #[cfg(not(unix))]
    let _ = guard_path;
}

async fn check_safe_update_gate(
    core: &Arc<CoreManager>,
    job_id: &str,
    canon: &str,
    action: &str,
    target_bin_path: &Path,
) -> Option<Value> {
    let safe_enabled = core.state.data.read().await.settings.safe_update_enabled;
    if !safe_enabled {
        return None;
    }
    let data_dir = snapshots::data_dir_for_state(&core.state);
    let config_path = core.state.path.clone();
    let avail = query_available_space_bytes(&data_dir);
    let report = evaluate_safe_update_preflight(
        &data_dir,
        &config_path,
        canon,
        Some(target_bin_path),
        avail,
        SAFE_UPDATE_MIN_FREE_BYTES,
    );
    if !report.ready {
        let current = current_component_version(core, canon).await;
        let msg = report.summary_error();
        append_job_log(job_id, Some("preflight"), &format!("[ERR] {msg}"));
        return Some(component_error_payload(
            canon, action, job_id, &current, msg,
        ));
    }
    for warn in &report.warnings {
        append_job_log(job_id, Some("preflight"), &format!("[WARN] {warn}"));
    }
    None
}

async fn maybe_arm_safe_update_after_install(
    core: &Arc<CoreManager>,
    job_id: &str,
    canon: &str,
    target_ver: &str,
    previous_ver: &str,
    target_bin_path: &Path,
    backup_written: bool,
) -> Option<SafeUpdatePendingState> {
    if !backup_written {
        append_job_log(
            job_id,
            Some("safe_update"),
            "[WARN] Окно безопасного обновления не активировано: отсутствует свежая резервная копия",
        );
        return None;
    }
    let (safe_enabled, raw_confirm_mins) = {
        let d = core.state.data.read().await;
        (
            d.settings.safe_update_enabled,
            d.settings.safe_update_confirm_mins,
        )
    };
    if !safe_enabled {
        return None;
    }
    let confirm_mins = store::normalize_safe_update_confirm_mins(raw_confirm_mins);
    let data_dir = snapshots::data_dir_for_state(&core.state);
    let norm_comp = snapshots::normalize_backup_component(canon).unwrap_or(canon);
    let backup_bin_path = snapshots::backups_dir(&data_dir)
        .join(norm_comp)
        .join("binary");
    let config_path = core.state.path.clone();
    let config_backup_path = safe_update_config_backup_path(&data_dir);
    if let Ok(cfg_bytes) = std::fs::read(&config_path) {
        let _ = write_atomic_with_mode(&config_backup_path, &cfg_bytes, 0o600);
    }

    let now = store::unix_now_secs();
    let deadline_at = now + i64::from(confirm_mins) * 60;
    let pending = SafeUpdatePendingState {
        component: norm_comp.to_string(),
        target_version: target_ver.to_string(),
        previous_version: previous_ver.to_string(),
        target_bin_path: target_bin_path.display().to_string(),
        backup_bin_path: backup_bin_path.display().to_string(),
        config_path: config_path.display().to_string(),
        config_backup_path: config_backup_path.display().to_string(),
        started_at: now,
        deadline_at,
        confirm_mins,
        rollback_attempts: 0,
        max_rollback_attempts: 1,
        status: "pending".to_string(),
        last_error: String::new(),
    };
    if let Err(e) = write_safe_update_pending(&data_dir, &pending) {
        append_job_log(
            job_id,
            Some("safe_update"),
            &format!("[WARN] Не удалось записать safe_update_pending.json: {e}"),
        );
        return None;
    }
    let p_layout = crate::platform::paths();
    let init_core = p_layout.init_script.with_file_name("tachyon-core");
    if let Ok(guard_path) =
        write_safe_update_guard_script(&data_dir, &p_layout.init_script, &init_core)
    {
        ensure_safe_update_cron_entry(&guard_path);
        spawn_safe_update_guard(&guard_path);
    }
    append_job_log(
        job_id,
        Some("safe_update"),
        &format!(
            "[INFO] Активировано окно подтверждения безопасного обновления: {confirm_mins} мин"
        ),
    );
    Some(pending)
}

pub async fn safe_update_status(state: &Arc<store::AppState>) -> Value {
    let data_dir = snapshots::data_dir_for_state(state);
    let (enabled, confirm_mins, core_bin_cfg) = {
        let d = state.data.read().await;
        (
            d.settings.safe_update_enabled,
            store::normalize_safe_update_confirm_mins(d.settings.safe_update_confirm_mins),
            d.settings.core_bin_path.clone(),
        )
    };
    let pending = read_safe_update_pending(&data_dir);
    let now = store::unix_now_secs();
    let is_active = pending.as_ref().is_some_and(|p| p.status == "pending");
    let remaining_secs = pending
        .as_ref()
        .filter(|p| p.status == "pending")
        .map(|p| (p.deadline_at - now).max(0))
        .unwrap_or(0);

    let p_layout = crate::platform::paths();
    let core_bin_path = if !core_bin_cfg.trim().is_empty() {
        PathBuf::from(core_bin_cfg.trim())
    } else {
        p_layout.bin_dir.join("tachyon-core")
    };
    let avail = query_available_space_bytes(&data_dir);
    let preflight_core = evaluate_safe_update_preflight(
        &data_dir,
        &state.path,
        "tachyon-core",
        Some(&core_bin_path),
        avail,
        SAFE_UPDATE_MIN_FREE_BYTES,
    );

    json!({
        "success": true,
        "ok": true,
        "safe_update_enabled": enabled,
        "safe_update_confirm_mins": confirm_mins,
        "pending": is_active,
        "remaining_secs": remaining_secs,
        "state": pending,
        "preflight": preflight_core,
    })
}

pub async fn safe_update_confirm(state: &Arc<store::AppState>) -> Value {
    let data_dir = snapshots::data_dir_for_state(state);
    let prev = read_safe_update_pending(&data_dir);
    kill_safe_update_guard_process(&data_dir);
    clear_safe_update_pending(&data_dir);
    let msg = match prev {
        Some(p) if p.status == "pending" => format!(
            "Обновление {} ({}) подтверждено, автоматический откат отменён",
            p.component, p.target_version
        ),
        _ => "Активного ожидания подтверждения безопасного обновления нет".to_string(),
    };
    state
        .live
        .write()
        .await
        .push_event("info", "safe_update", &msg);
    json!({
        "success": true,
        "ok": true,
        "confirmed": true,
        "pending": false,
        "message": msg,
    })
}

pub async fn safe_update_rollback(state: &Arc<store::AppState>, core: &Arc<CoreManager>) -> Value {
    let data_dir = snapshots::data_dir_for_state(state);
    let Some(pending) = read_safe_update_pending(&data_dir) else {
        return json!({
            "success": false,
            "ok": false,
            "error": "Нет активного обновления для отката",
            "message": "Нет активного обновления для отката",
        });
    };

    kill_safe_update_guard_process(&data_dir);

    let target_bin = PathBuf::from(&pending.target_bin_path);
    if pending.component == "tachyon-core" {
        let _ = core.stop().await;
    }
    let rb_res = tokio::task::spawn_blocking({
        let dd = data_dir.clone();
        let comp = pending.component.clone();
        let dst = target_bin.clone();
        move || snapshots::rollback_binary(&dd, &comp, &dst)
    })
    .await
    .unwrap_or_else(|e| Err(anyhow::anyhow!("{e}")));

    if let Err(e) = rb_res {
        if pending.component == "tachyon-core" {
            let _ = core.start().await;
        }
        let msg = format!("Ошибка отката бинарного файла: {e}");
        return json!({
            "success": false,
            "ok": false,
            "error": msg,
            "message": msg,
        });
    }

    if pending.component == "tachyon" {
        let dd_ui = data_dir.clone();
        let _ =
            tokio::task::spawn_blocking(move || snapshots::restore_tachyon_ui_assets(&dd_ui)).await;
        clear_luci_tmp_caches();
    }

    let cfg_backup = PathBuf::from(&pending.config_backup_path);
    if cfg_backup.is_file()
        && let Ok(cfg_bytes) = std::fs::read(&cfg_backup)
    {
        let cfg_dst = PathBuf::from(&pending.config_path);
        let _ = write_atomic_with_mode(&cfg_dst, &cfg_bytes, 0o600);
        if let Ok(reloaded) = store::AppState::load_or_create(&cfg_dst) {
            let restored_data = reloaded.data.read().await.clone();
            let mut cur = state.data.write().await;
            *cur = restored_data;
        }
    }

    clear_safe_update_pending(&data_dir);

    let restart_scheduled = if pending.component == "tachyon-core" {
        let _ = core.start().await;
        core.refresh_core_version().await;
        false
    } else {
        schedule_tachyon_service_restart().is_ok()
    };

    let msg = format!(
        "Выполнен откат {} к версии {}",
        pending.component, pending.previous_version
    );
    state
        .live
        .write()
        .await
        .push_event("warn", "safe_update", &msg);

    json!({
        "success": true,
        "ok": true,
        "rolled_back": true,
        "pending": false,
        "component": pending.component,
        "restored_version": pending.previous_version,
        "restart_scheduled": restart_scheduled,
        "message": msg,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_legacy_major_upgrade_guard_blocks_1_8_to_2_x() {
        assert!(check_legacy_major_upgrade_guard("1.8.9", "2.0.5").is_err());
        assert!(check_legacy_major_upgrade_guard("v1.5.2", "v2.0.0").is_err());
        assert!(check_legacy_major_upgrade_guard("1.9.0", "2.0.5").is_ok());
        assert!(check_legacy_major_upgrade_guard("2.0.4", "2.0.5").is_ok());
        assert!(check_legacy_major_upgrade_guard("1.8.9", "1.9.0").is_ok());
    }

    #[test]
    fn core_binary_changes_only_on_commit() {
        let dir = std::env::temp_dir().join(format!("tachyon-core-stage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("core");
        let source = dir.join("release");
        std::fs::write(&target, b"old").unwrap();
        std::fs::write(&source, b"new").unwrap();
        let pending = prepare_binary_durable(&source, &target).unwrap().unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"old");
        pending.commit().unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"new");
        assert!(prepare_binary_durable(&source, &target).unwrap().is_none());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn core_rollback_prefers_current_ram_copy_over_stale_flash() {
        let dir = std::env::temp_dir().join(format!("tachyon-core-restore-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let target = dir.join("core");
        let ram = dir.join("rollback");
        std::fs::write(&target, b"stale").unwrap();
        snapshots::backup_binary(&dir, "tachyon-core", &target, "1").unwrap();
        std::fs::write(&target, b"broken").unwrap();
        assert!(restore_core_binary(&dir, &target, Some(&ram)).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"broken");
        std::fs::write(&ram, b"previous").unwrap();
        restore_core_binary(&dir, &target, Some(&ram)).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"previous");
        restore_core_binary(&dir, &target, None).unwrap();
        assert_eq!(std::fs::read(&target).unwrap(), b"stale");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_storage_errors_pause_core_auto_install() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        let msg = core_install_error("test", &denied, &path, &path);
        assert_eq!(msg, format!("test: {denied}"));
        assert!(CORE_SPACE_FAILURE.lock().unwrap().is_none());
        let full = std::io::Error::from_raw_os_error(28);
        let msg = core_install_error("test", &full, &path, &path);
        let failure = CORE_SPACE_FAILURE.lock().unwrap().take();
        assert!(!core_auto_install_allowed(failure, Instant::now()));
        assert!(msg.contains("Размер файла"));
        assert!(msg.contains("отложена на 6 ч"));
    }

    #[test]
    fn core_space_backoff_expires_without_extending_on_poll() {
        let start = Instant::now();
        assert!(core_auto_install_allowed(None, start));
        assert!(!core_auto_install_allowed(
            Some(start),
            start + Duration::from_secs(600)
        ));
        let expiry = start + CORE_SPACE_BACKOFF;
        assert!(!core_auto_install_allowed(
            Some(start),
            expiry - Duration::from_secs(1)
        ));
        assert!(core_auto_install_allowed(Some(start), expiry));
    }

    #[test]
    fn list_update_reports_apply_failure_without_leaking_core_error() {
        for partial in [false, true] {
            let report = json!({"ok": true, "result": {
                "message": "download summary", "partial": partial, "downloaded_count": 2
            }});
            assert_eq!(report_list_apply(report.clone(), Ok(())), report);
            let failed = report_list_apply(report, Err(anyhow::anyhow!("private-url")));
            assert_eq!(failed["ok"], false);
            assert_eq!(failed["result"]["apply_failed"], true);
            assert_eq!(failed["result"]["partial"], partial);
            assert_eq!(failed["result"]["downloaded_count"], 2);
            let message = failed["result"]["message"].as_str().unwrap();
            assert!(message.contains("Tachyon Core") && message.contains("download summary"));
            assert!(!failed.to_string().contains("private-url"));
        }
    }

    #[test]
    fn test_version_comparison_and_status() {
        assert_eq!(
            compare_versions("0.4.8", "v0.5.1"),
            std::cmp::Ordering::Less
        );
        assert_eq!(
            compare_versions("v0.5.1", "0.5.1"),
            std::cmp::Ordering::Equal
        );
        assert_eq!(
            compare_versions("2.0.0", "1.7.27"),
            std::cmp::Ordering::Greater
        );
        assert_eq!(
            compare_versions("0.5.1-rc1", "0.5.1"),
            std::cmp::Ordering::Less
        );
        assert_eq!(classify_version_status("0.4.8", "0.5.1"), "outdated");
        assert_eq!(classify_version_status("0.5.1", "0.5.1"), "latest");
    }

    #[test]
    fn should_write_flash_backup_respects_tight_overlay_space() {
        let core_sz = 10_500_000;
        let mb = 1024 * 1024;
        assert!(!should_write_flash_backup(
            Some(15 * mb),
            core_sz,
            core_sz,
            0
        ));
        assert!(should_write_flash_backup(
            Some(30 * mb),
            core_sz,
            core_sz,
            0
        ));
        assert!(!should_write_flash_backup(
            Some(12 * mb),
            core_sz,
            core_sz,
            core_sz
        ));
        assert!(should_write_flash_backup(
            Some(25 * mb),
            core_sz,
            core_sz,
            0
        ));
        assert!(should_write_flash_backup(None, core_sz, core_sz, 0));
    }

    #[test]
    fn is_enospc_detects_storage_full_and_errno_28() {
        assert!(is_enospc(&std::io::Error::from(
            std::io::ErrorKind::StorageFull
        )));
        assert!(is_enospc(&std::io::Error::from_raw_os_error(28)));
        assert!(!is_enospc(&std::io::Error::from(
            std::io::ErrorKind::PermissionDenied
        )));
    }

    #[test]
    fn test_arch_mapping_and_asset_selection() {
        assert_eq!(
            map_arch_str_to_keywords("DISTRIB_ARCH='aarch64_generic'")[0],
            "aarch64"
        );
        assert_eq!(map_arch_str_to_keywords("mipsel_24kc")[0], "mipsel");
        assert_eq!(map_arch_str_to_keywords("mips_24kc")[0], "mips");
        assert_eq!(
            map_arch_str_to_keywords("DISTRIB_ARCH='i386_pentium4'")[0],
            "i386_pentium4"
        );
        assert_eq!(map_arch_str_to_keywords("x86_64")[0], "x86_64");
        let assets = vec![
            json!({ "name": "SHA256SUMS", "browser_download_url": "https://example/SHA256SUMS" }),
            json!({ "name": "libtachyon-arm64-v8a.so", "browser_download_url": "https://example/lib.so" }),
            json!({ "name": "tachyon-core-aarch64-linux-android-v0.5.1.tar.gz", "browser_download_url": "https://example/android.tar.gz" }),
            json!({ "name": "tachyon-core-aarch64-v0.5.1.ipk", "browser_download_url": "https://example/aarch64.ipk" }),
            json!({ "name": "tachyon-core-x86_64-v0.5.1.tar.gz", "browser_download_url": "https://example/x86.tar.gz" }),
            json!({ "name": "tachyon-core-aarch64-v0.5.1.tar.gz", "browser_download_url": "https://example/aarch64.tar.gz" }),
        ];
        let picked = select_release_asset(&assets, &["aarch64", "arm64"]).unwrap();
        assert_eq!(picked.0, "tachyon-core-aarch64-v0.5.1.tar.gz");
        assert!(find_sha256sums_url(&assets).is_some());

        // 32-bit x86 / i386_pentium4 must never pick x86_64/amd64 binaries even when "x86" keyword matches
        let x86_assets = vec![
            json!({ "name": "tachyon-core-x86_64-v0.5.2.tar.gz", "browser_download_url": "https://example/x86_64.tar.gz" }),
            json!({ "name": "tachyon-core-amd64-v0.5.2.tar.gz", "browser_download_url": "https://example/amd64.tar.gz" }),
        ];
        assert!(
            select_release_asset(&x86_assets, &map_arch_str_to_keywords("i386_pentium4")).is_none()
        );

        let mixed_x86_assets = vec![
            json!({ "name": "tachyon-core-x86_64-v0.5.2.tar.gz", "browser_download_url": "https://example/x86_64.tar.gz" }),
            json!({ "name": "tachyon-core-i386-v0.5.2.tar.gz", "browser_download_url": "https://example/i386.tar.gz" }),
        ];
        let picked_386 = select_release_asset(
            &mixed_x86_assets,
            &map_arch_str_to_keywords("i386_pentium4"),
        )
        .unwrap();
        assert_eq!(picked_386.0, "tachyon-core-i386-v0.5.2.tar.gz");
    }

    #[test]
    fn test_armv7_without_vfp_falls_back_to_armv6_softfloat() {
        let cpuinfo_no_vfp = "\
processor\t: 0
model name\t: ARMv7 Processor rev 5 (v7l)
Features\t: half thumb fastmult edsp tls idiva idivt lpae evtstrm
CPU implementer\t: 0x41
";
        let cpuinfo_with_vfp = "\
processor\t: 0
model name\t: ARMv7 Processor rev 5 (v7l)
Features\t: half thumb fastmult vfp edsp neon vfpv3 tls vfpv4 idiva idivt vfpd32 lpae evtstrm
CPU implementer\t: 0x41
";
        assert!(cpuinfo_lacks_arm_vfp(cpuinfo_no_vfp));
        assert!(!cpuinfo_lacks_arm_vfp(cpuinfo_with_vfp));
        assert!(!cpuinfo_lacks_arm_vfp(""));

        let kws_no_vfp = map_arch_str_to_keywords_with_cpuinfo(
            "DISTRIB_ARCH='arm_cortex-a7'\narmv7l",
            Some(cpuinfo_no_vfp),
        );
        assert_eq!(kws_no_vfp, vec!["armv6", "armel", "arm"]);

        let kws_with_vfp = map_arch_str_to_keywords_with_cpuinfo(
            "DISTRIB_ARCH='arm_cortex-a7_neon-vfpv4'\narmv7l",
            Some(cpuinfo_with_vfp),
        );
        assert_eq!(kws_with_vfp, vec!["armv7", "armv7l", "armv6", "arm"]);

        let assets = vec![
            json!({
                "name": "tachyon-core-armv7-v0.7.1.apk",
                "browser_download_url": "https://example/tachyon-core-armv7-v0.7.1.apk",
            }),
            json!({
                "name": "tachyon-core-armv6-v0.7.1.apk",
                "browser_download_url": "https://example/tachyon-core-armv6-v0.7.1.apk",
            }),
        ];
        assert_eq!(
            select_openwrt_package_asset(&assets, &kws_no_vfp, ".apk")
                .unwrap()
                .0,
            "tachyon-core-armv6-v0.7.1.apk"
        );
        assert_eq!(
            select_openwrt_package_asset(&assets, &kws_with_vfp, ".apk")
                .unwrap()
                .0,
            "tachyon-core-armv7-v0.7.1.apk"
        );
    }

    #[test]
    fn test_sha256_manifest_verification() {
        let digest = sha256_hex_bytes(b"tachyon");
        let manifest = format!("{digest}  tachyon-core-aarch64-v0.5.1.tar.gz\n");
        assert!(
            verify_sha256_against_manifest(
                &manifest,
                "tachyon-core-aarch64-v0.5.1.tar.gz",
                &digest
            )
            .is_ok()
        );
        assert!(
            verify_sha256_against_manifest(
                &manifest,
                "tachyon-core-aarch64-v0.5.1.tar.gz",
                "0000000000000000000000000000000000000000000000000000000000000000"
            )
            .is_err()
        );
    }

    #[test]
    fn test_update_window_midnight_wrap() {
        assert!(is_within_update_window("03:30", "02:00", "06:00"));
        assert!(!is_within_update_window("12:00", "02:00", "06:00"));
        assert!(is_within_update_window("23:45", "23:00", "05:00"));
        assert!(is_within_update_window("04:15", "23:00", "05:00"));
        assert!(!is_within_update_window("18:00", "23:00", "05:00"));
    }

    #[test]
    fn test_scheduled_auto_update_mode_and_time_window() {
        assert!(is_auto_update_mode_scheduled("schedule"));
        assert!(is_auto_update_mode_scheduled("scheduled"));
        assert!(is_auto_update_mode_scheduled(" Schedule "));
        assert!(is_auto_update_mode_scheduled("SCHEDULED"));
        assert!(!is_auto_update_mode_scheduled("immediate"));
        assert!(!is_auto_update_mode_scheduled(""));

        // Explicit distinct window overrides scheduled time.
        assert!(is_auto_update_schedule_due(
            "03:30", "04:00", "02:00", "06:00"
        ));
        assert!(!is_auto_update_schedule_due(
            "12:00", "04:00", "02:00", "06:00"
        ));

        // Empty window falls back to scheduled_time .. scheduled_time + 1h.
        assert!(!is_auto_update_schedule_due("03:59", "04:00", "", ""));
        assert!(is_auto_update_schedule_due("04:00", "04:00", "", ""));
        assert!(is_auto_update_schedule_due("04:30", "04:00", "", ""));
        assert!(is_auto_update_schedule_due("05:00", "04:00", "", ""));
        assert!(!is_auto_update_schedule_due("05:01", "04:00", "", ""));
        assert!(!is_auto_update_schedule_due("14:00", "04:00", "", ""));

        // Equal window_start and window_end does not bypass schedule all day.
        assert!(is_auto_update_schedule_due(
            "04:30", "04:00", "04:00", "04:00"
        ));
        assert!(!is_auto_update_schedule_due(
            "14:00", "04:00", "04:00", "04:00"
        ));

        // Midnight wrap when scheduled_time is 23:30 and window fields are empty.
        assert!(is_auto_update_schedule_due("23:45", "23:30", "", ""));
        assert!(is_auto_update_schedule_due("00:15", "23:30", "", ""));
        assert!(!is_auto_update_schedule_due("01:00", "23:30", "", ""));

        // Empty start uses scheduled_time; empty end uses start + 1h.
        assert!(!is_auto_update_schedule_due("03:59", "04:00", "", "06:00"));
        assert!(is_auto_update_schedule_due("05:45", "04:00", "", "06:00"));
        assert!(!is_auto_update_schedule_due("06:01", "04:00", "", "06:00"));
        assert!(is_auto_update_schedule_due("22:30", "04:00", "22:00", ""));
        assert!(!is_auto_update_schedule_due("23:01", "04:00", "22:00", ""));
    }

    #[test]
    fn test_should_run_scheduled_core_restart() {
        let base = 1_800_000_000i64;
        assert!(!should_run_scheduled_core_restart(
            false, base, 0, "04:30", "04:30"
        ));
        assert!(!should_run_scheduled_core_restart(
            true, base, 0, "04:30", "   "
        ));
        assert!(!should_run_scheduled_core_restart(
            true, base, 0, "04:29", "04:30"
        ));
        assert!(should_run_scheduled_core_restart(
            true, base, 0, "04:30", "04:30"
        ));
        assert!(should_run_scheduled_core_restart(
            true, base, 0, "05:00", "04:30"
        ));
        assert!(!should_run_scheduled_core_restart(
            true,
            base + 19 * 3600,
            base,
            "04:30",
            "04:30"
        ));
        assert!(should_run_scheduled_core_restart(
            true,
            base + 20 * 3600,
            base,
            "04:30",
            "04:30"
        ));
    }

    #[test]
    fn test_atom_and_expanded_assets_and_candidate_sha256() {
        let atom = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom">
  <entry>
    <id>tag:github.com,2008:Repository/1/v0.5.1</id>
    <updated>2026-11-12T19:20:03Z</updated>
    <link rel="alternate" type="text/html" href="https://github.com/Dushnilin/tachyon-core/releases/tag/v0.5.1"/>
    <title>tachyon-core v0.5.1</title>
    <content type="html">&lt;ul&gt;&lt;li&gt;Fix 1&lt;/li&gt;&lt;/ul&gt;</content>
  </entry>
</feed>"#;
        let items = parse_releases_atom(atom, "Dushnilin/tachyon-core");
        assert_eq!(items.len(), 1);
        assert_eq!(items[0]["tag"], "v0.5.1");
        assert_eq!(items[0]["version"], "0.5.1");
        assert!(items[0]["body"].as_str().unwrap().contains("- Fix 1"));

        let html = r#"<a href="/Dushnilin/tachyon-core/releases/download/v0.5.1/SHA256SUMS">s</a>
<a href="/Dushnilin/tachyon-core/releases/download/v0.5.1/tachyon-core-aarch64-v0.5.1.tar.gz">b</a>"#;
        let assets = parse_expanded_assets_html(html, "Dushnilin/tachyon-core", "v0.5.1");
        assert_eq!(assets.len(), 2);
        let picked = select_release_asset(&assets, &["aarch64"]).unwrap();
        assert_eq!(picked.0, "tachyon-core-aarch64-v0.5.1.tar.gz");
        assert!(find_sha256sums_url(&assets).is_some());

        let bin_digest = sha256_hex_bytes(b"binary-elf");
        let manifest = format!("{bin_digest}  ./tachyon-core-aarch64-v0.5.1\n");
        let res = verify_sha256_for_candidates(
            &manifest,
            &[
                (
                    "tachyon-core-aarch64-v0.5.1.tar.gz",
                    sha256_hex_bytes(b"tarball"),
                ),
                ("tachyon-core-aarch64-v0.5.1", bin_digest.clone()),
            ],
        );
        assert_eq!(res.unwrap(), bin_digest);
    }

    #[test]
    fn test_tachyon_release_repo_and_self_update_staging() {
        assert_eq!(component_repo("tachyon"), tachyon_release_repo());
        if std::env::var("TACHYON_RELEASE_REPO")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .is_none()
        {
            assert_eq!(tachyon_release_repo(), "Dushnilin/tachyon");
        }

        let assets = vec![
            json!({
                "name": "tachyon_2.0.0_aarch64_generic.ipk",
                "browser_download_url": "https://example/tachyon.ipk"
            }),
            json!({
                "name": "tachyon-aarch64-v2.0.0.tar.gz",
                "browser_download_url": "https://example/tachyon-aarch64-v2.0.0.tar.gz"
            }),
        ];
        let picked = select_release_asset(&assets, &["aarch64"]).unwrap();
        assert_eq!(picked.0, "tachyon-aarch64-v2.0.0.tar.gz");

        let mips_assets = vec![
            json!({
                "name": "tachyon-mipsel-v2.0.0.tar.gz",
                "browser_download_url": "https://example/tachyon-mipsel.tar.gz"
            }),
            json!({
                "name": "tachyon-mips-v2.0.0.tar.gz",
                "browser_download_url": "https://example/tachyon-mips.tar.gz"
            }),
        ];
        assert_eq!(
            select_release_asset(&mips_assets, &["mips"]).unwrap().0,
            "tachyon-mips-v2.0.0.tar.gz"
        );
        assert_eq!(
            select_release_asset(&mips_assets, &["mipsel"]).unwrap().0,
            "tachyon-mipsel-v2.0.0.tar.gz"
        );

        let arm_assets = vec![
            json!({
                "name": "tachyon-aarch64-v2.0.0.tar.gz",
                "browser_download_url": "https://example/tachyon-aarch64.tar.gz"
            }),
            json!({
                "name": "tachyon-armv7-v2.0.0.tar.gz",
                "browser_download_url": "https://example/tachyon-armv7.tar.gz"
            }),
            json!({
                "name": "tachyon-armv6-v2.0.0.tar.gz",
                "browser_download_url": "https://example/tachyon-armv6.tar.gz"
            }),
        ];
        assert_eq!(
            select_release_asset(&arm_assets, &["arm"]).unwrap().0,
            "tachyon-armv6-v2.0.0.tar.gz"
        );

        let base = std::env::temp_dir().join(format!(
            "tachyon_self_upd_{}",
            crate::store::unix_now_secs()
        ));
        let stage = base.join("stage");
        let target_root = base.join("root");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(stage.join("usr/bin")).unwrap();
        std::fs::create_dir_all(stage.join("etc/init.d")).unwrap();
        std::fs::create_dir_all(stage.join("usr/share/tachyon")).unwrap();
        std::fs::create_dir_all(stage.join("www/luci-static/resources/view/tachyon")).unwrap();
        std::fs::create_dir_all(stage.join("htdocs/luci-static/resources/view/tachyon")).unwrap();
        std::fs::write(stage.join("tachyon-aarch64-v2.0.0.apk"), b"apk").unwrap();
        std::fs::write(stage.join("etc/init.d/tachyon"), b"#!/bin/sh\n").unwrap();
        std::fs::write(stage.join("usr/bin/tachyon"), b"elf").unwrap();
        std::fs::write(
            stage.join("usr/share/tachyon/tachyon.ru.po"),
            b"msgid \"x\"\nmsgstr \"y\"\n",
        )
        .unwrap();
        std::fs::write(
            stage.join("www/luci-static/resources/view/tachyon/main.js"),
            b"console.log(1);",
        )
        .unwrap();
        std::fs::write(
            stage.join("htdocs/luci-static/resources/view/tachyon/updates.js"),
            b"console.log(2);",
        )
        .unwrap();

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let found = rt
            .block_on(find_extracted_binary(&stage, "tachyon"))
            .unwrap();
        assert_eq!(found, stage.join("usr/bin/tachyon"));

        // Verify fallback search skips etc/init.d/tachyon even if etc/init.d/ is present
        let fallback_stage = base.join("fallback_stage");
        std::fs::create_dir_all(fallback_stage.join("etc/init.d")).unwrap();
        std::fs::create_dir_all(fallback_stage.join("opt/tachyon")).unwrap();
        std::fs::write(fallback_stage.join("etc/init.d/tachyon"), b"#!/bin/sh\n").unwrap();
        std::fs::write(fallback_stage.join("opt/tachyon/tachyon"), b"elf").unwrap();
        let found_fallback = rt
            .block_on(find_extracted_binary(&fallback_stage, "tachyon"))
            .unwrap();
        assert_eq!(found_fallback, fallback_stage.join("opt/tachyon/tachyon"));

        let first_sync = sync_staged_luci_assets(&stage, &target_root);
        assert_eq!(first_sync, 4);
        assert!(target_root.join("etc/init.d/tachyon").exists());
        assert!(target_root.join("usr/share/tachyon/tachyon.ru.po").exists());
        assert!(
            target_root
                .join("www/luci-static/resources/view/tachyon/main.js")
                .exists()
        );
        assert!(
            target_root
                .join("www/luci-static/resources/view/tachyon/updates.js")
                .exists()
        );

        // Second identical sync must skip all flash writes
        let second_sync = sync_staged_luci_assets(&stage, &target_root);
        assert_eq!(second_sync, 0);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_semver_prerelease_and_v2_release_selection() {
        use std::cmp::Ordering;

        assert!(is_tachyon_v2_or_newer("v2.0.0-beta.1"));
        assert!(is_tachyon_v2_or_newer("2.0.0"));
        assert!(!is_tachyon_v2_or_newer("v1.7.30"));
        assert!(!is_tachyon_v2_or_newer("1.9.99"));
        assert!(!is_tachyon_v2_or_newer(""));

        assert_eq!(
            compare_versions("2.0.0-alpha.1", "2.0.0-beta.2"),
            Ordering::Less
        );
        assert_eq!(
            compare_versions("2.0.0-beta.2", "2.0.0-beta.10"),
            Ordering::Less
        );
        assert_eq!(
            compare_versions("2.0.0-beta.10", "2.0.0-rc.1"),
            Ordering::Less
        );
        assert_eq!(compare_versions("2.0.0-rc.1", "2.0.0"), Ordering::Less);
        assert_eq!(compare_versions("1.7.30", "2.0.0-beta.1"), Ordering::Less);
        assert_eq!(
            compare_versions("v2.0.0-beta.1", "2.0.0-beta.1"),
            Ordering::Equal
        );

        let mixed_releases = vec![
            json!({ "tag_name": "1.7.30", "prerelease": false, "draft": false }),
            json!({ "tag_name": "v2.0.0-beta.2", "prerelease": true, "draft": false }),
            json!({ "tag_name": "v2.0.0-beta.10", "prerelease": true, "draft": false }),
            json!({ "tag_name": "v2.0.0-rc.1", "prerelease": true, "draft": true }),
        ];
        assert!(pick_best_tachyon_v2_release(&mixed_releases, false).is_none());
        let picked_beta = pick_best_tachyon_v2_release(&mixed_releases, true).unwrap();
        assert_eq!(picked_beta["tag_name"], "v2.0.0-beta.10");

        let with_stable = vec![
            json!({ "tag_name": "1.7.30", "prerelease": false, "draft": false }),
            json!({ "tag_name": "v2.0.0-beta.10", "prerelease": true, "draft": false }),
            json!({ "tag_name": "v2.0.0", "prerelease": false, "draft": false }),
            json!({ "tag_name": "v2.0.1-alpha.1", "prerelease": true, "draft": false }),
        ];
        assert_eq!(
            pick_best_tachyon_v2_release(&with_stable, false).unwrap()["tag_name"],
            "v2.0.0"
        );
        assert_eq!(
            pick_best_tachyon_v2_release(&with_stable, true).unwrap()["tag_name"],
            "v2.0.1-alpha.1"
        );

        assert!(!resolve_include_prerelease("auto", "2.0.0"));
        assert!(resolve_include_prerelease("auto", "2.0.0-rc.1"));
        assert!(!resolve_include_prerelease("stable", "2.0.0-rc.1"));
        assert!(resolve_include_prerelease("beta", "2.0.0"));
        assert!(resolve_include_prerelease("rc", "0.6.3"));
        assert!(resolve_component_include_prerelease(
            "auto",
            "0.6.9",
            "2.0.0-rc.7"
        ));
        assert!(!resolve_component_include_prerelease(
            "auto", "0.6.9", "2.0.0"
        ));
        assert!(!resolve_component_include_prerelease(
            "stable",
            "0.6.9",
            "2.0.0-rc.7"
        ));
        assert!(resolve_component_include_prerelease(
            "beta", "0.6.9", "2.0.0"
        ));

        let core_releases = vec![
            json!({ "tag_name": "v0.6.3", "prerelease": false, "draft": false }),
            json!({ "tag_name": "v0.6.4-beta.1", "prerelease": true, "draft": false }),
            json!({ "tag_name": "v0.6.4-rc.1", "prerelease": true, "draft": false }),
        ];
        assert_eq!(
            pick_best_release(&core_releases, false, false).unwrap()["tag_name"],
            "v0.6.3"
        );
        assert_eq!(
            pick_best_release(&core_releases, true, false).unwrap()["tag_name"],
            "v0.6.4-rc.1"
        );
    }

    #[test]
    fn test_select_openwrt_package_asset_all_arches_apk_and_ipk() {
        let mut apk_and_ipk_assets = Vec::new();
        let mut ipk_only_assets = Vec::new();
        let mut apk_only_assets = Vec::new();
        for arch in [
            "x86_64",
            "i386_pentium4",
            "aarch64",
            "armv7",
            "armv6",
            "riscv64",
            "mipsel",
            "mips",
        ] {
            let ipk = json!({
                "name": format!("tachyon-{arch}-v2.0.0-beta.1.ipk"),
                "browser_download_url": format!("https://example/tachyon-{arch}.ipk"),
            });
            let apk = json!({
                "name": format!("tachyon-{arch}-v2.0.0-beta.1.apk"),
                "browser_download_url": format!("https://example/tachyon-{arch}.apk"),
            });
            apk_and_ipk_assets.push(ipk.clone());
            apk_and_ipk_assets.push(apk.clone());
            ipk_only_assets.push(ipk);
            apk_only_assets.push(apk);
        }

        let cases = [
            ("DISTRIB_ARCH='x86_64'", "x86_64"),
            ("DISTRIB_ARCH='i386_pentium4'", "i386_pentium4"),
            ("DISTRIB_ARCH='aarch64_cortex-a53'", "aarch64"),
            ("DISTRIB_ARCH='arm_cortex-a7_neon-vfpv4'", "armv7"),
            ("DISTRIB_ARCH='arm_mpcore'", "armv6"),
            ("DISTRIB_ARCH='riscv64_riscv64'", "riscv64"),
            ("DISTRIB_ARCH='mipsel_24kc'", "mipsel"),
            ("DISTRIB_ARCH='mips_24kc'", "mips"),
        ];
        for (distrib_arch, arch_name) in cases {
            let kws = map_arch_str_to_keywords(distrib_arch);
            assert_eq!(
                select_openwrt_package_asset(&apk_and_ipk_assets, &kws, ".apk")
                    .unwrap()
                    .0,
                format!("tachyon-{arch_name}-v2.0.0-beta.1.apk"),
                "failed apk selection for {distrib_arch}"
            );
            assert_eq!(
                select_openwrt_package_asset(&apk_and_ipk_assets, &kws, ".ipk")
                    .unwrap()
                    .0,
                format!("tachyon-{arch_name}-v2.0.0-beta.1.ipk"),
                "failed ipk selection for {distrib_arch}"
            );
            // Cross-format fallback when only one format is uploaded (no .tar.gz in release)
            assert_eq!(
                select_openwrt_package_asset(&ipk_only_assets, &kws, ".apk")
                    .unwrap()
                    .0,
                format!("tachyon-{arch_name}-v2.0.0-beta.1.ipk"),
            );
            assert_eq!(
                select_openwrt_package_asset(&apk_only_assets, &kws, ".ipk")
                    .unwrap()
                    .0,
                format!("tachyon-{arch_name}-v2.0.0-beta.1.apk"),
            );
        }
    }

    #[test]
    fn test_select_release_asset_all_openwrt_arches() {
        let mut assets = Vec::new();
        for arch in [
            "x86_64",
            "i386_pentium4",
            "aarch64",
            "armv7",
            "armv6",
            "riscv64",
            "mipsel",
            "mips",
        ] {
            assets.push(json!({
                "name": format!("tachyon-{arch}-v2.0.0-beta.1.tar.gz"),
                "browser_download_url": format!("https://example/tachyon-{arch}.tar.gz"),
            }));
            assets.push(json!({
                "name": format!("tachyon_2.0.0~beta.1-1_{arch}.ipk"),
                "browser_download_url": format!("https://example/tachyon-{arch}.ipk"),
            }));
            assets.push(json!({
                "name": format!("tachyon-2.0.0_beta1-r1_{arch}.apk"),
                "browser_download_url": format!("https://example/tachyon-{arch}.apk"),
            }));
        }

        let cases = [
            (
                "DISTRIB_ARCH='x86_64'",
                "tachyon-x86_64-v2.0.0-beta.1.tar.gz",
            ),
            (
                "DISTRIB_ARCH='i386_pentium4'",
                "tachyon-i386_pentium4-v2.0.0-beta.1.tar.gz",
            ),
            (
                "DISTRIB_ARCH='aarch64_cortex-a53'",
                "tachyon-aarch64-v2.0.0-beta.1.tar.gz",
            ),
            (
                "DISTRIB_ARCH='arm_cortex-a7_neon-vfpv4'",
                "tachyon-armv7-v2.0.0-beta.1.tar.gz",
            ),
            (
                "DISTRIB_ARCH='arm_mpcore'",
                "tachyon-armv6-v2.0.0-beta.1.tar.gz",
            ),
            (
                "DISTRIB_ARCH='riscv64_riscv64'",
                "tachyon-riscv64-v2.0.0-beta.1.tar.gz",
            ),
            (
                "DISTRIB_ARCH='mipsel_24kc'",
                "tachyon-mipsel-v2.0.0-beta.1.tar.gz",
            ),
            (
                "DISTRIB_ARCH='mips_24kc'",
                "tachyon-mips-v2.0.0-beta.1.tar.gz",
            ),
        ];
        for (distrib_arch, expected) in cases {
            let kws = map_arch_str_to_keywords(distrib_arch);
            let picked = select_release_asset(&assets, &kws).unwrap();
            assert_eq!(
                picked.0, expected,
                "failed for {distrib_arch} (kws={kws:?})"
            );
        }
    }

    #[cfg(feature = "tg-bot")]
    #[test]
    fn test_should_notify_update_available_respects_auto_update_suppression() {
        let mut d = store::RouterStoreData::default();
        d.telegram.enabled = true;
        d.telegram.notify_update_available = true;
        d.settings.component_auto_update_enabled = false;
        assert!(should_notify_update_available(&d, "tachyon"));
        assert!(should_notify_update_available(&d, "sing_box"));

        // Auto-update active with empty/all targets suppresses notifications
        d.settings.component_auto_update_enabled = true;
        assert!(!should_notify_update_available(&d, "tachyon"));
        assert!(!should_notify_update_available(&d, "sing_box"));

        // Specific target suppresses only matching component
        d.settings.component_auto_update_targets = vec!["tachyon".to_string()];
        assert!(!should_notify_update_available(&d, "tachyon"));
        assert!(should_notify_update_available(&d, "sing_box"));

        d.settings.component_auto_update_enabled = false;
        d.telegram.notify_update_available = false;
        assert!(!should_notify_update_available(&d, "sing_box"));
    }

    #[test]
    fn test_sync_staged_luci_assets_includes_init_and_cgi_with_modes() {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("tachyon_luci_modes_{uniq}"));
        let stage = base.join("stage");
        let root = base.join("root");
        std::fs::create_dir_all(stage.join("etc/init.d")).unwrap();
        std::fs::create_dir_all(stage.join("etc/hotplug.d/iface")).unwrap();
        std::fs::create_dir_all(stage.join("www/cgi-bin")).unwrap();
        std::fs::create_dir_all(stage.join("www/luci-static/resources/view/tachyon")).unwrap();
        std::fs::write(
            stage.join("etc/init.d/tachyon"),
            b"#!/bin/sh /etc/rc.common\n",
        )
        .unwrap();
        std::fs::write(
            stage.join("etc/hotplug.d/iface/99-tachyon-wan-monitor"),
            b"#!/bin/sh\n",
        )
        .unwrap();
        std::fs::write(stage.join("www/cgi-bin/tachyon-sub"), b"#!/bin/sh\n").unwrap();
        std::fs::write(
            stage.join("www/luci-static/resources/view/tachyon/main.js"),
            b"console.log('ok');",
        )
        .unwrap();

        let changed = sync_staged_luci_assets(&stage, &root);
        assert_eq!(changed, 4);
        assert!(root.join("etc/init.d/tachyon").exists());
        assert!(
            root.join("etc/hotplug.d/iface/99-tachyon-wan-monitor")
                .exists()
        );
        assert!(root.join("www/cgi-bin/tachyon-sub").exists());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let init_mode = std::fs::metadata(root.join("etc/init.d/tachyon"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            let hotplug_mode =
                std::fs::metadata(root.join("etc/hotplug.d/iface/99-tachyon-wan-monitor"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777;
            let cgi_mode = std::fs::metadata(root.join("www/cgi-bin/tachyon-sub"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            let js_mode =
                std::fs::metadata(root.join("www/luci-static/resources/view/tachyon/main.js"))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777;
            assert_eq!(init_mode, 0o755);
            assert_eq!(hotplug_mode, 0o755);
            assert_eq!(cgi_mode, 0o755);
            assert_eq!(js_mode, 0o644);
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_normalize_release_tag_treats_latest_and_empty_as_none() {
        assert_eq!(normalize_release_tag(None), None);
        assert_eq!(normalize_release_tag(Some("")), None);
        assert_eq!(normalize_release_tag(Some("   ")), None);
        assert_eq!(normalize_release_tag(Some("latest")), None);
        assert_eq!(normalize_release_tag(Some(" LATEST ")), None);
        assert_eq!(
            normalize_release_tag(Some("v2.0.3-beta.19")),
            Some("v2.0.3-beta.19")
        );
    }

    #[test]
    fn test_select_openwrt_package_asset_for_tachyon_core_prefers_apk_ipk_then_targz() {
        let assets = vec![
            json!({
                "name": "libtachyon-arm64-v8a.so",
                "browser_download_url": "https://example/libtachyon-arm64-v8a.so"
            }),
            json!({
                "name": "tachyon-core-aarch64-linux-android-v0.6.0.tar.gz",
                "browser_download_url": "https://example/tachyon-core-aarch64-linux-android-v0.6.0.tar.gz"
            }),
            json!({
                "name": "tachyon-core-windows-amd64-v0.6.0.zip",
                "browser_download_url": "https://example/tachyon-core-windows-amd64-v0.6.0.zip"
            }),
            json!({
                "name": "tachyon-core-aarch64-v0.6.0.tar.gz",
                "browser_download_url": "https://example/tachyon-core-aarch64-v0.6.0.tar.gz"
            }),
            json!({
                "name": "tachyon-core-aarch64-v0.6.0.ipk",
                "browser_download_url": "https://example/tachyon-core-aarch64-v0.6.0.ipk"
            }),
            json!({
                "name": "tachyon-core-aarch64-v0.6.0.apk",
                "browser_download_url": "https://example/tachyon-core-aarch64-v0.6.0.apk"
            }),
            json!({
                "name": "tachyon-core-mipsel-v0.6.0.tar.gz",
                "browser_download_url": "https://example/tachyon-core-mipsel-v0.6.0.tar.gz"
            }),
        ];

        assert_eq!(
            select_openwrt_package_asset(&assets, &["aarch64", "arm64"], ".apk")
                .unwrap()
                .0,
            "tachyon-core-aarch64-v0.6.0.apk"
        );
        assert_eq!(
            select_openwrt_package_asset(&assets, &["aarch64", "arm64"], ".ipk")
                .unwrap()
                .0,
            "tachyon-core-aarch64-v0.6.0.ipk"
        );
        assert_eq!(
            select_openwrt_package_asset(&assets, &["mipsel"], ".apk")
                .unwrap()
                .0,
            "tachyon-core-mipsel-v0.6.0.tar.gz"
        );
    }

    #[test]
    fn test_resolve_known_component_rejects_unknown_and_legacy() {
        assert_eq!(resolve_known_component("tachyon"), Some("tachyon"));
        assert_eq!(resolve_known_component("luci-app-tachyon"), Some("tachyon"));
        assert_eq!(resolve_known_component("tachyon-core"), Some("sing_box"));
        assert_eq!(resolve_known_component("sing_box"), Some("sing_box"));
        assert_eq!(resolve_known_component("lists"), Some("lists"));
        assert_eq!(resolve_known_component("rulesets"), Some("lists"));
        assert_eq!(
            resolve_known_component("subscriptions"),
            Some("subscriptions")
        );

        for bad in [
            "zapret",
            "zapret2",
            "byedpi",
            "direct_bypass",
            "torrserver_direct",
            "",
            "unknown",
        ] {
            assert_eq!(
                resolve_known_component(bad),
                None,
                "expected None for unsupported component '{bad}'"
            );
        }
    }

    #[test]
    fn test_extract_release_commit_sha_and_fingerprint() {
        let with_hex_target = json!({
            "target_commitish": "ABCDEF1234567890",
            "body": "Commit: 1111111"
        });
        assert_eq!(
            extract_release_commit_sha(&with_hex_target),
            "abcdef1234567890"
        );

        let with_branch_target_and_trailer = json!({
            "target_commitish": "2.0",
            "body": "Fixes bug from /commit/aaaaaaa\nCommit: `6c85a10eb4ca6c0e4c38368e0428212b0b3adee2`\n"
        });
        assert_eq!(
            extract_release_commit_sha(&with_branch_target_and_trailer),
            "6c85a10eb4ca6c0e4c38368e0428212b0b3adee2"
        );

        let with_sha_line = json!({
            "target_commitish": "main",
            "body": "Notes\nSHA: FFFF9999AAAA\n"
        });
        assert_eq!(extract_release_commit_sha(&with_sha_line), "ffff9999aaaa");

        let with_url_only = json!({
            "target_commitish": "2.0",
            "body": "See https://github.com/Dushnilin/tachyon/commit/1234abcd5678 for details"
        });
        assert_eq!(extract_release_commit_sha(&with_url_only), "1234abcd5678");

        let digest_hex = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let rel_with_digest = json!({
            "published_at": "2026-11-23T10:00:00Z",
            "assets": [{
                "name": "tachyon-x86_64-v2.0.0-rc.1.ipk",
                "browser_download_url": "https://example/pkg.ipk",
                "digest": format!("sha256:{digest_hex}"),
                "updated_at": "2026-11-23T10:05:00Z",
                "size": 102400
            }]
        });
        assert_eq!(
            compute_release_build_fingerprint(
                &rel_with_digest,
                &["x86_64"],
                ".ipk",
                "6c85a10eb4ca"
            ),
            "sha:6c85a10eb4ca"
        );
        assert_eq!(
            compute_release_build_fingerprint(&rel_with_digest, &["x86_64"], ".ipk", ""),
            format!("digest:{digest_hex}")
        );

        let rel_with_meta = json!({
            "published_at": "2026-11-23T10:00:00Z",
            "assets": [{
                "name": "tachyon-x86_64-v2.0.0-rc.1.ipk",
                "browser_download_url": "https://example/pkg.ipk",
                "updated_at": "2026-11-23T10:05:00Z",
                "size": 102400
            }]
        });
        assert_eq!(
            compute_release_build_fingerprint(&rel_with_meta, &["x86_64"], ".ipk", ""),
            "build:2026-11-23T10:00:00Z|2026-11-23T10:05:00Z|102400"
        );
    }

    #[test]
    fn test_same_release_build_differs_matrix() {
        for (left, right) in [
            ("sha:1842964c", "build:2026-12-12T13:43:35Z"),
            ("sha:1842964c", "digest:abcd"),
            ("digest:abcd", "build:2026-12-12T13:43:35Z"),
            ("sha:1842964c", "sha:1842964CAAAA"),
        ] {
            assert!(!same_release_build_differs("1842964c", "", left, right));
            assert!(!same_release_build_differs("", "1842964c", right, left));
        }
        assert!(same_release_build_differs(
            "",
            "",
            "digest:aaa",
            "digest:bbb"
        ));
        assert!(same_release_build_differs(
            "",
            "",
            "sha:1842964c",
            "sha:abcdef0"
        ));
        assert!(!same_release_build_differs(
            "6c85a10",
            "6C85A10EB4CA6C0E4C38368E0428212B0B3ADEE2",
            "build:old",
            "build:new"
        ));
        assert!(same_release_build_differs(
            "cc01ab8",
            "6c85a10eb4ca",
            "build:same",
            "build:same"
        ));
        assert!(!same_release_build_differs(
            "",
            "6c85a10eb4ca",
            "digest:aaaa",
            "digest:aaaa"
        ));
        assert!(same_release_build_differs(
            "",
            "",
            "build:t1|u1|100",
            "build:t1|u2|102"
        ));
        assert!(!same_release_build_differs(
            "",
            "6c85a10eb4ca",
            "",
            "sha:6c85a10eb4ca"
        ));
    }

    #[test]
    fn test_build_state_roundtrip_and_version_invalidation() {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let data_dir = std::env::temp_dir().join(format!("tachyon_build_state_{uniq}"));
        std::fs::create_dir_all(&data_dir).unwrap();

        write_installed_build_entry(
            &data_dir,
            "tachyon",
            "2.0.0-rc.1",
            "6C85A10EB4CA",
            "sha:6c85a10eb4ca",
        );
        write_installed_build_entry(
            &data_dir,
            "sing_box",
            "0.5.1",
            "",
            "digest:0123456789abcdef",
        );

        assert_eq!(
            read_installed_build_entry(&data_dir, "tachyon", "v2.0.0-rc.1"),
            ("6c85a10eb4ca".to_string(), "sha:6c85a10eb4ca".to_string())
        );
        assert_eq!(
            read_installed_build_entry(&data_dir, "sing_box", "0.5.1"),
            (String::new(), "digest:0123456789abcdef".to_string())
        );
        assert_eq!(
            read_installed_build_entry(&data_dir, "tachyon", "2.0.0"),
            (String::new(), String::new())
        );

        assert!(is_update_available_status("outdated"));
        assert!(is_update_available_status("outdated_same_release"));
        assert!(!is_update_available_status("latest"));
        assert!(!is_update_available_status("dev"));
        assert!(!is_update_available_status(""));

        let _ = std::fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn test_build_state_persists_asset_and_bin_sha256_with_legacy_compat() {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let data_dir = std::env::temp_dir().join(format!("tachyon_build_state_sha_{uniq}"));
        std::fs::create_dir_all(&data_dir).unwrap();

        let asset_sha = "1c23da5205f2c3e207cba4f13a67d3758ebf4c57ed7561f31c72912ef29e3e74";
        let bin_sha = "a1b2c3d4e5f60718293a4b5c6d7e8f90123456789abcdef0123456789abcdef0";
        write_installed_build_entry_with_hashes(
            &data_dir,
            "tachyon",
            "2.0.5",
            "19bcf9319d5608ba5c4c47434d31807cc3ac0087",
            "sha:19bcf9319d5608ba5c4c47434d31807cc3ac0087",
            &asset_sha.to_ascii_uppercase(),
            &bin_sha.to_ascii_uppercase(),
        );
        let entry = read_installed_build_entry_full(&data_dir, "tachyon", "2.0.5");
        assert_eq!(entry.version, "2.0.5");
        assert_eq!(entry.sha, "19bcf9319d5608ba5c4c47434d31807cc3ac0087");
        assert_eq!(entry.asset_sha256, asset_sha);
        assert_eq!(entry.bin_sha256, bin_sha);

        // Legacy build-state.json without asset_sha256 / bin_sha256 still loads cleanly.
        let legacy_path = build_state_path(&data_dir);
        std::fs::write(
            &legacy_path,
            r#"{"tachyon":{"version":"2.0.5","sha":"19bcf9319","fingerprint":"sha:19bcf9319"}}"#,
        )
        .unwrap();
        let legacy = read_installed_build_entry_full(&data_dir, "tachyon", "2.0.5");
        assert_eq!(legacy.sha, "19bcf9319");
        assert!(legacy.asset_sha256.is_empty());
        assert!(legacy.bin_sha256.is_empty());

        let _ = std::fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn test_same_artifact_already_installed_guard_and_manual_change_invalidation() {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("tachyon_same_artifact_{uniq}"));
        std::fs::create_dir_all(&base).unwrap();
        let bin_path = base.join("tachyon");
        std::fs::write(&bin_path, b"tachyon-binary-v1").unwrap();
        let bin_sha = sha256_hex_file(&bin_path).unwrap();
        let asset_sha = "1c23da5205f2c3e207cba4f13a67d3758ebf4c57ed7561f31c72912ef29e3e74";
        let other_asset_sha = "ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff";

        let entry = InstalledBuildEntry {
            version: "2.0.5".to_string(),
            sha: "19bcf9319".to_string(),
            fingerprint: "sha:19bcf9319".to_string(),
            asset_sha256: asset_sha.to_string(),
            bin_sha256: bin_sha.clone(),
        };

        // Matching archive and on-disk binary skips re-install.
        assert!(is_same_artifact_already_installed(
            &entry,
            Some(&asset_sha.to_ascii_uppercase()),
            Some(&bin_path),
        ));
        // Updated archive digest proceeds with update.
        assert!(!is_same_artifact_already_installed(
            &entry,
            Some(other_asset_sha),
            Some(&bin_path),
        ));
        // Manual downgrade / replacement on disk invalidates the skip guard.
        std::fs::write(&bin_path, b"tachyon-binary-manual").unwrap();
        assert!(!is_same_artifact_already_installed(
            &entry,
            Some(asset_sha),
            Some(&bin_path),
        ));
        // Legacy entry without bin_sha256 falls back to matching archive digest.
        let legacy_entry = InstalledBuildEntry {
            bin_sha256: String::new(),
            ..entry
        };
        assert!(is_same_artifact_already_installed(
            &legacy_entry,
            Some(asset_sha),
            Some(&bin_path),
        ));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_extract_manifest_sha256_and_release_asset_digest() {
        let sha_apk = "1c23da5205f2c3e207cba4f13a67d3758ebf4c57ed7561f31c72912ef29e3e74";
        let sha_ipk = "2222222222222222222222222222222222222222222222222222222222222222";
        let manifest = format!(
            "# comment\n{}  *./tachyon-aarch64-v2.0.5.apk\n{}  dist/tachyon-mipsel-v2.0.5.ipk\n",
            sha_apk.to_ascii_uppercase(),
            sha_ipk
        );
        assert_eq!(
            extract_manifest_sha256(&manifest, "tachyon-aarch64-v2.0.5.apk").as_deref(),
            Some(sha_apk)
        );
        assert_eq!(
            extract_manifest_sha256(&manifest, "tachyon-mipsel-v2.0.5.ipk").as_deref(),
            Some(sha_ipk)
        );
        assert_eq!(
            extract_manifest_sha256(sha_apk, "tachyon-aarch64-v2.0.5.apk").as_deref(),
            Some(sha_apk)
        );
        assert!(extract_manifest_sha256(&manifest, "missing.apk").is_none());

        let assets = vec![json!({
            "name": "tachyon-aarch64-v2.0.5.apk",
            "digest": format!("sha256:{}", sha_apk.to_ascii_uppercase())
        })];
        assert_eq!(
            extract_release_asset_digest(&assets, "tachyon-aarch64-v2.0.5.apk").as_deref(),
            Some(sha_apk)
        );
        assert!(extract_release_asset_digest(&assets, "missing.apk").is_none());
    }

    #[test]
    fn test_extract_tachyon_commit_from_version_json_and_cache_reconcile_stability() {
        let raw = r#"{"version":"2.0.5","edition":"full","commit":"19BCF9319D5608BA5C4C47434D31807CC3AC0087"}"#;
        assert_eq!(
            extract_tachyon_commit_from_version_json(raw).as_deref(),
            Some("19bcf9319d5608ba5c4c47434d31807cc3ac0087")
        );
        assert!(extract_tachyon_commit_from_version_json(r#"{"version":"2.0.5"}"#).is_none());
        assert!(extract_tachyon_commit_from_version_json(r#"{"commit":"not-a-sha"}"#).is_none());

        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("tachyon_cache_skip_stable_{uniq}"));
        std::fs::create_dir_all(&base).unwrap();
        let cache_path = base.join("tachyon.json");
        let now = store::unix_now_secs();
        let entry = json!({
            "status": "latest",
            "changed": false,
            "update_available": false,
            "update_channel": "stable",
            "include_prerelease": false,
            "current_version": "2.0.5",
            "latest_version": "2.0.5",
            "current_sha": "19bcf9319d5608ba5c4c47434d31807cc3ac0087",
            "latest_sha": "7b5c864f8df5468cbb4f3cf59c87be34e24a0235",
            "updated_at": now,
        });
        std::fs::write(&cache_path, serde_json::to_string(&entry).unwrap()).unwrap();
        assert!(!is_check_cache_stale_for(
            &cache_path,
            now + 120,
            3600,
            "tachyon",
            "2.0.5",
            "19bcf9319d5608ba5c4c47434d31807cc3ac0087",
            "stable",
            "2.0.5",
        ));
        assert!(!is_cache_outdated(&cache_path));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_is_cache_outdated_recognizes_same_release() {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("tachyon_cache_outdated_{uniq}"));
        std::fs::create_dir_all(&base).unwrap();

        let p_same = base.join("same.json");
        std::fs::write(&p_same, r#"{"status":"outdated_same_release"}"#).unwrap();
        assert!(is_cache_outdated(&p_same));

        let p_outdated = base.join("outdated.json");
        std::fs::write(&p_outdated, r#"{"status":"outdated"}"#).unwrap();
        assert!(is_cache_outdated(&p_outdated));

        let p_latest = base.join("latest.json");
        std::fs::write(&p_latest, r#"{"status":"latest"}"#).unwrap();
        assert!(!is_cache_outdated(&p_latest));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_entware_arch_mapping_and_opkg_parse() {
        assert_eq!(map_arch_str_to_keywords("mipsel-3.4")[0], "mipsel");
        assert_eq!(map_arch_str_to_keywords("mips-3.4")[0], "mips");
        assert_eq!(map_arch_str_to_keywords("aarch64-3.10")[0], "aarch64");
        assert_eq!(map_arch_str_to_keywords("armv7sf-3.2")[0], "armv7");
        assert_eq!(map_arch_str_to_keywords("x64-3.2")[0], "x86_64");
        assert_eq!(map_arch_str_to_keywords("x86-3.2")[0], "i386_pentium4");

        let opkg_out = "\
arch all 1
arch noarch 1
arch mipsel-3.4 10
arch mipsel-3.4_kn 20
";
        assert_eq!(
            parse_entware_opkg_arch(opkg_out).as_deref(),
            Some("mipsel-3.4_kn")
        );
        assert_eq!(
            map_arch_str_to_keywords(&parse_entware_opkg_arch(opkg_out).unwrap())[0],
            "mipsel"
        );
    }

    #[test]
    fn test_select_entware_tachyon_and_core_assets() {
        let tachyon_assets = vec![
            json!({
                "name": "tachyon-2.0.0-aarch64.apk",
                "browser_download_url": "https://example/tachyon-2.0.0-aarch64.apk"
            }),
            json!({
                "name": "tachyon-2.0.0-mipsel.ipk",
                "browser_download_url": "https://example/tachyon-2.0.0-mipsel.ipk"
            }),
            json!({
                "name": "tachyon-entware-mipsel-v2.0.0.tar.gz",
                "browser_download_url": "https://example/tachyon-entware-mipsel-v2.0.0.tar.gz"
            }),
            json!({
                "name": "tachyon-entware-mips-v2.0.0.tar.gz",
                "browser_download_url": "https://example/tachyon-entware-mips-v2.0.0.tar.gz"
            }),
            json!({
                "name": "tachyon-entware-aarch64-v2.0.0.tar.gz",
                "browser_download_url": "https://example/tachyon-entware-aarch64-v2.0.0.tar.gz"
            }),
            json!({
                "name": "tachyon-entware-armv7-v2.0.0.tar.gz",
                "browser_download_url": "https://example/tachyon-entware-armv7-v2.0.0.tar.gz"
            }),
            json!({
                "name": "tachyon-entware-x86_64-v2.0.0.tar.gz",
                "browser_download_url": "https://example/tachyon-entware-x86_64-v2.0.0.tar.gz"
            }),
            json!({
                "name": "tachyon-entware-i386_pentium4-v2.0.0.tar.gz",
                "browser_download_url": "https://example/tachyon-entware-i386_pentium4-v2.0.0.tar.gz"
            }),
        ];

        for (ent_arch, expected_name) in [
            ("mipsel-3.4", "tachyon-entware-mipsel-v2.0.0.tar.gz"),
            ("mips-3.4", "tachyon-entware-mips-v2.0.0.tar.gz"),
            ("aarch64-3.10", "tachyon-entware-aarch64-v2.0.0.tar.gz"),
            ("armv7sf-3.2", "tachyon-entware-armv7-v2.0.0.tar.gz"),
            ("x64-3.2", "tachyon-entware-x86_64-v2.0.0.tar.gz"),
            ("x86-3.2", "tachyon-entware-i386_pentium4-v2.0.0.tar.gz"),
        ] {
            let kws = map_arch_str_to_keywords(ent_arch);
            let picked = select_entware_tachyon_asset(&tachyon_assets, &kws)
                .unwrap_or_else(|| panic!("no asset picked for {ent_arch} ({kws:?})"));
            assert_eq!(picked.0, expected_name);
        }

        let core_assets = vec![
            json!({
                "name": "tachyon-core-aarch64-v0.6.0.apk",
                "browser_download_url": "https://example/tachyon-core-aarch64-v0.6.0.apk"
            }),
            json!({
                "name": "tachyon-core-aarch64-musl.tar.gz",
                "browser_download_url": "https://example/tachyon-core-aarch64-musl.tar.gz"
            }),
            json!({
                "name": "tachyon-core-mipsel-v0.6.0.tar.gz",
                "browser_download_url": "https://example/tachyon-core-mipsel-v0.6.0.tar.gz"
            }),
        ];
        assert_eq!(
            select_entware_core_asset(&core_assets, &map_arch_str_to_keywords("aarch64-3.10"))
                .unwrap()
                .0,
            "tachyon-core-aarch64-musl.tar.gz"
        );
        assert_eq!(
            select_entware_core_asset(&core_assets, &map_arch_str_to_keywords("mipsel-3.4"))
                .unwrap()
                .0,
            "tachyon-core-mipsel-v0.6.0.tar.gz"
        );
    }

    #[test]
    fn test_sync_staged_entware_assets_durable_and_idempotent() {
        let uniq = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!("tachyon_entware_sync_{uniq}"));
        let stage = base.join("stage");
        let root = base.join("opt");
        std::fs::create_dir_all(stage.join("share/tachyon/www/luci-static/resources/view/tachyon"))
            .unwrap();
        std::fs::create_dir_all(stage.join("share/tachyon/www/luci-static/bootstrap")).unwrap();
        std::fs::create_dir_all(stage.join("etc/init.d")).unwrap();
        std::fs::write(
            stage.join("share/tachyon/www/luci-static/resources/view/tachyon/main.js"),
            b"console.log('tachyon');",
        )
        .unwrap();
        std::fs::write(
            stage.join("share/tachyon/www/luci-static/resources/luci.js"),
            b"window.LuCI = function(){};",
        )
        .unwrap();
        std::fs::write(
            stage.join("share/tachyon/www/luci-static/bootstrap/cascade.css"),
            b"body { color: #111; }",
        )
        .unwrap();
        std::fs::write(stage.join("etc/init.d/S99tachyon"), b"#!/bin/sh\nexit 0\n").unwrap();

        let paths = crate::platform::resolve_paths_for(
            crate::platform::PlatformKind::KeeneticEntware,
            Some(&root.to_string_lossy()),
            None,
            base.join("tmpfs"),
        );

        let first = sync_staged_entware_assets(&stage, &paths);
        assert_eq!(first, 4);
        assert!(
            paths
                .share_dir
                .join("www/luci-static/resources/view/tachyon/main.js")
                .is_file()
        );
        assert!(
            paths
                .share_dir
                .join("www/luci-static/resources/luci.js")
                .is_file()
        );
        assert!(
            paths
                .share_dir
                .join("www/luci-static/bootstrap/cascade.css")
                .is_file()
        );
        assert!(paths.init_script.is_file());

        // Second identical sync must be a zero-write no-op (wear-safe).
        let second = sync_staged_entware_assets(&stage, &paths);
        assert_eq!(second, 0);

        // Real Entware release archive layout stores NDM hooks under `share/tachyon/hooks/ndm/`.
        // Upgrading from a previous release must:
        // 1. Upgrade an unmodified shipped hook in `etc/ndm/` while preserving custom `--root`
        //    and keeping `/opt` in `share/tachyon/hooks/ndm/`.
        // 2. Preserve both completely custom scripts and locally modified copies of the shipped hook.
        let ndm_netfilter = paths.ndm_dir.join("netfilter.d");
        let share_ndm_netfilter = paths.share_dir.join("hooks/ndm/netfilter.d");
        std::fs::create_dir_all(&ndm_netfilter).unwrap();
        std::fs::create_dir_all(&share_ndm_netfilter).unwrap();
        let prev_shipped_tpl = "#!/bin/sh\n\
             # Keenetic NDM netfilter.d hook: re-applies Tachyon iptables/ipset/policy rules\n\
             TACHYON_ROOT=\"${TACHYON_ROOT:-/opt}\"\n\
             FINGERPRINT_FILE=\"/tmp/tachyon-rs/ndm-netfilter.fingerprint\"\n\
             _rules_fingerprint() { :; }\n\
             _partial_flush_detected() { ip -4 rule show | grep -qE '0x0?4000000.*lookup (100|tachyon)'; }\n";
        std::fs::write(share_ndm_netfilter.join("100-tachyon.sh"), prev_shipped_tpl).unwrap();
        let new_shipped_tpl = "#!/bin/sh\n\
             # Keenetic NDM netfilter.d hook: re-applies Tachyon iptables/ipset/policy rules\n\
             TACHYON_ROOT=\"${TACHYON_ROOT:-/opt}\"\n\
             # updated hook 0x20000000\n";
        std::fs::create_dir_all(stage.join("share/tachyon/hooks/ndm/netfilter.d")).unwrap();
        std::fs::write(
            stage.join("share/tachyon/hooks/ndm/netfilter.d/100-tachyon.sh"),
            new_shipped_tpl,
        )
        .unwrap();

        // Case A: completely custom user script -> preserved untouched; only share/ template updates.
        let custom_script = "#!/bin/sh\n# my custom user hook\necho keep-custom\n";
        std::fs::write(ndm_netfilter.join("100-tachyon.sh"), custom_script).unwrap();
        let custom_sync = sync_staged_entware_assets(&stage, &paths);
        assert_eq!(custom_sync, 1);
        assert_eq!(
            std::fs::read_to_string(ndm_netfilter.join("100-tachyon.sh")).unwrap(),
            custom_script
        );

        // Case B: locally modified copy of the shipped hook (retains all markers + user tweak) -> preserved untouched.
        std::fs::write(share_ndm_netfilter.join("100-tachyon.sh"), prev_shipped_tpl).unwrap();
        let modified_shipped = format!(
            "{}# user local tweak\n",
            crate::net_stack_iptables::render_ndm_hook_for_root(prev_shipped_tpl, &paths.root)
        );
        std::fs::write(ndm_netfilter.join("100-tachyon.sh"), &modified_shipped).unwrap();
        let modified_sync = sync_staged_entware_assets(&stage, &paths);
        assert_eq!(modified_sync, 1);
        assert_eq!(
            std::fs::read_to_string(ndm_netfilter.join("100-tachyon.sh")).unwrap(),
            modified_shipped
        );

        // Case C: unmodified shipped hook rendered for custom --root -> upgraded cleanly, preserving --root.
        std::fs::write(share_ndm_netfilter.join("100-tachyon.sh"), prev_shipped_tpl).unwrap();
        let unmodified_shipped =
            crate::net_stack_iptables::render_ndm_hook_for_root(prev_shipped_tpl, &paths.root);
        std::fs::write(ndm_netfilter.join("100-tachyon.sh"), &unmodified_shipped).unwrap();
        let hook_sync = sync_staged_entware_assets(&stage, &paths);
        assert_eq!(hook_sync, 2);
        let live_hook = std::fs::read_to_string(ndm_netfilter.join("100-tachyon.sh")).unwrap();
        assert!(live_hook.contains("0x20000000"));
        assert!(
            live_hook.contains(&format!(
                "TACHYON_ROOT=\"${{TACHYON_ROOT:-{}}}\"",
                root.display()
            )),
            "custom --root must be substituted into installed NDM hook: {live_hook}"
        );
        let template_hook =
            std::fs::read_to_string(paths.share_dir.join("hooks/ndm/netfilter.d/100-tachyon.sh"))
                .unwrap();
        assert!(template_hook.contains("TACHYON_ROOT=\"${TACHYON_ROOT:-/opt}\""));
        assert_eq!(sync_staged_entware_assets(&stage, &paths), 0);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_sync_staged_luci_assets_prunes_stale_assets_and_i18n() {
        let base = std::env::temp_dir().join(format!(
            "tachyon_prune_luci_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let stage = base.join("stage");
        let root = base.join("root");
        let old_ui = root.join("usr/share/tachyon/ui");
        std::fs::create_dir_all(old_ui.join("assets")).unwrap();
        std::fs::create_dir_all(old_ui.join("i18n")).unwrap();
        std::fs::write(old_ui.join("assets/index-OLD.js.gz"), b"old").unwrap();
        std::fs::write(old_ui.join("i18n/ru.json"), b"{}").unwrap();

        let new_ui = stage.join("usr/share/tachyon/ui");
        std::fs::create_dir_all(new_ui.join("assets")).unwrap();
        std::fs::create_dir_all(new_ui.join("i18n")).unwrap();
        std::fs::write(new_ui.join("index.html"), b"<html></html>").unwrap();
        std::fs::write(new_ui.join("assets/index-NEW.js.gz"), b"new").unwrap();
        std::fs::write(new_ui.join("i18n/ru.json.gz"), b"gz-ru").unwrap();

        assert_eq!(sync_staged_luci_assets(&stage, &root), 3);
        assert!(!old_ui.join("assets/index-OLD.js.gz").exists());
        assert!(!old_ui.join("i18n/ru.json").exists());
        assert!(old_ui.join("assets/index-NEW.js.gz").exists());
        assert!(old_ui.join("i18n/ru.json.gz").exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_sync_staged_luci_assets_skips_prune_when_stage_incomplete() {
        let base = std::env::temp_dir().join(format!(
            "tachyon_prune_guard_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let stage = base.join("stage");
        let root = base.join("root");
        let old_ui = root.join("usr/share/tachyon/ui");
        std::fs::create_dir_all(old_ui.join("assets")).unwrap();
        std::fs::create_dir_all(old_ui.join("i18n")).unwrap();
        std::fs::write(old_ui.join("assets/index-KEEP.js.gz"), b"keep").unwrap();
        std::fs::write(old_ui.join("i18n/ru.json"), b"keep-ru").unwrap();

        let partial_ui = stage.join("usr/share/tachyon/ui");
        std::fs::create_dir_all(partial_ui.join("i18n")).unwrap();
        std::fs::write(partial_ui.join("i18n/ru.json.gz"), b"new-ru").unwrap();

        assert_eq!(sync_staged_luci_assets(&stage, &root), 1);
        assert!(old_ui.join("assets/index-KEEP.js.gz").exists());
        assert!(old_ui.join("i18n/ru.json").exists());
        assert!(old_ui.join("i18n/ru.json.gz").exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_sync_staged_entware_assets_prunes_stale_ui_files() {
        let base = std::env::temp_dir().join(format!(
            "tachyon_prune_entware_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let stage = base.join("stage");
        let root = base.join("opt");
        let paths = crate::platform::resolve_paths_for(
            crate::platform::PlatformKind::KeeneticEntware,
            Some(&root.to_string_lossy()),
            None,
            base.join("tmpfs"),
        );
        let old_ui = paths.share_dir.join("www/ui");
        std::fs::create_dir_all(old_ui.join("assets")).unwrap();
        std::fs::create_dir_all(old_ui.join("i18n")).unwrap();
        std::fs::write(old_ui.join("assets/index-OLD.js.gz"), b"old").unwrap();
        std::fs::write(old_ui.join("i18n/ru.json"), b"{}").unwrap();

        let new_ui = stage.join("share/tachyon/www/ui");
        std::fs::create_dir_all(new_ui.join("assets")).unwrap();
        std::fs::create_dir_all(new_ui.join("i18n")).unwrap();
        std::fs::write(new_ui.join("index.html"), b"<html></html>").unwrap();
        std::fs::write(new_ui.join("assets/index-NEW.js.gz"), b"new").unwrap();
        std::fs::write(new_ui.join("i18n/ru.json.gz"), b"gz-ru").unwrap();

        assert_eq!(sync_staged_entware_assets(&stage, &paths), 3);
        assert!(!old_ui.join("assets/index-OLD.js.gz").exists());
        assert!(!old_ui.join("i18n/ru.json").exists());
        assert!(old_ui.join("assets/index-NEW.js.gz").exists());
        assert!(old_ui.join("i18n/ru.json.gz").exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_apply_github_mirror_and_ruleset_fetch_candidates() {
        let raw_url = "https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon/ru_whitelist.trs";
        assert_eq!(
            apply_github_mirror("https://mirror.example/", raw_url),
            "https://mirror.example/https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon/ru_whitelist.trs"
        );
        assert_eq!(
            apply_github_mirror(
                "https://mirror.example",
                "https://mirror.example/https://github.com/a/b"
            ),
            "https://mirror.example/https://github.com/a/b"
        );

        let cands = build_ruleset_fetch_candidates(raw_url, "https://ghproxy.example");
        assert_eq!(
            cands,
            vec![
                "https://ghproxy.example/https://raw.githubusercontent.com/Dushnilin/tachyon-lists/main/release/tachyon/ru_whitelist.trs",
                raw_url,
                "https://cdn.jsdelivr.net/gh/Dushnilin/tachyon-lists@main/release/tachyon/ru_whitelist.trs",
                "https://ghproxy.example/https://github.com/Dushnilin/tachyon-lists/releases/latest/download/ru_whitelist.trs",
                "https://github.com/Dushnilin/tachyon-lists/releases/latest/download/ru_whitelist.trs",
            ]
        );
    }

    #[test]
    fn test_collect_community_sync_targets_scans_rule_set_and_geoip_ru() {
        let mut store = crate::store::RouterStoreData::default();
        store.conditions.push(crate::store::TrafficCondition {
            id: "c_bypass".to_string(),
            enabled: true,
            rule_set: vec!["ru_whitelist".to_string()],
            geoip_codes: vec!["ru".to_string()],
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "sec_block".to_string(),
            enabled: true,
            domain_ip_lists: vec!["telemetry_block".to_string()],
            ..Default::default()
        });

        let (lists, _) = collect_community_sync_targets(&store);
        assert!(lists.contains(&"ru_whitelist".to_string()));
        assert!(lists.contains(&"ru_domains".to_string()));
        assert!(lists.contains(&"telemetry_block".to_string()));
    }

    #[test]
    fn test_collect_remote_plain_list_urls_scans_conditions_and_sections() {
        let mut store = crate::store::RouterStoreData::default();
        store.conditions.push(crate::store::TrafficCondition {
            id: "c_remote".to_string(),
            enabled: true,
            domain_ip_lists: vec![
                "https://example.com/domains.txt".to_string(),
                "https://example.com/already.srs".to_string(),
                "/etc/tachyon/local.lst".to_string(),
            ],
            remote_subnet_lists: vec!["https://example.com/subnets.lst?v=1".to_string()],
            ..Default::default()
        });
        store.conditions.push(crate::store::TrafficCondition {
            id: "c_disabled".to_string(),
            enabled: false,
            domain_ip_lists: vec!["https://example.com/disabled.txt".to_string()],
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "sec_remote".to_string(),
            enabled: true,
            rule_set_urls: vec![
                "https://example.com/domains.txt".to_string(),
                "https://example.com/section.lst".to_string(),
            ],
            ..Default::default()
        });

        let urls = collect_remote_plain_list_urls(&store);
        assert_eq!(
            urls,
            vec![
                "https://example.com/subnets.lst?v=1".to_string(),
                "https://example.com/domains.txt".to_string(),
                "https://example.com/section.lst".to_string(),
            ]
        );
    }

    #[test]
    fn test_list_condition_headers_require_validator_and_existing_file() {
        let v = ListValidator {
            etag: "\"abc123\"".to_string(),
            last_modified: "Wed, 21 Oct 2015 07:28:00 GMT".to_string(),
            checked_at: 1,
        };
        let headers = list_condition_headers(true, Some(&v));
        assert!(headers.contains(&("If-None-Match".to_string(), "\"abc123\"".to_string())));
        assert!(headers.contains(&(
            "If-Modified-Since".to_string(),
            "Wed, 21 Oct 2015 07:28:00 GMT".to_string()
        )));
        // No local copy means a 304 would leave nothing on disk: fetch unconditionally.
        assert!(list_condition_headers(false, Some(&v)).is_empty());
        assert!(list_condition_headers(true, None).is_empty());
    }

    #[test]
    fn test_parse_list_response_304_and_redirected_200() {
        let raw = b"HTTP/1.1 304 Not Modified\r\nETag: \"abc123\"\r\nLast-Modified: Wed, 21 Oct 2015 07:28:00 GMT\r\n\r\n";
        let (status, body, etag, last_modified) = parse_list_response(raw);
        assert_eq!(status, 304);
        assert!(body.is_empty());
        assert_eq!(etag, "\"abc123\"");
        assert_eq!(last_modified, "Wed, 21 Oct 2015 07:28:00 GMT");

        let raw = b"HTTP/1.1 301 Moved Permanently\r\nLocation: https://example/x\r\n\r\nHTTP/2 200\r\netag: W/\"z\"\r\n\r\nTRS\x00body";
        let (status, body, etag, last_modified) = parse_list_response(raw);
        assert_eq!(status, 200);
        assert_eq!(body, b"TRS\x00body");
        assert_eq!(etag, "W/\"z\"");
        assert!(last_modified.is_empty());
    }

    #[test]
    fn test_list_fetch_304_keeps_file_and_identical_200_is_unchanged() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_list_cond_{}_{}",
            std::process::id(),
            store::unix_now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dst = dir.join("ru_whitelist.trs");
        std::fs::write(&dst, b"TRS-old-body").unwrap();

        let not_modified = classify_list_response(304, b"", &dst);
        assert_eq!(not_modified, ListFetchResult::NotModified);
        assert!(!apply_list_fetch(&dst, &not_modified));
        assert_eq!(std::fs::read(&dst).unwrap(), b"TRS-old-body");

        let identical = classify_list_response(200, b"TRS-old-body", &dst);
        assert_eq!(
            identical,
            ListFetchResult::Unchanged(b"TRS-old-body".to_vec())
        );
        assert!(!apply_list_fetch(&dst, &identical));
        assert_eq!(std::fs::read(&dst).unwrap(), b"TRS-old-body");

        let changed = classify_list_response(200, b"TRS-new-body", &dst);
        assert_eq!(changed, ListFetchResult::Changed(b"TRS-new-body".to_vec()));
        assert!(apply_list_fetch(&dst, &changed));
        assert_eq!(std::fs::read(&dst).unwrap(), b"TRS-new-body");

        // A 304 must never create a file when nothing was downloaded.
        let missing = dir.join("missing.trs");
        assert!(!apply_list_fetch(&missing, &ListFetchResult::NotModified));
        assert!(!missing.exists());
    }

    #[test]
    fn test_tdlt_delta_updater_verification_and_fallback() {
        let mut base_c = crate::tdlt::RuleSetCompiler::new();
        base_c.add_suffix("alpha.example.com");
        let base_bytes = base_c.finish();
        let base_sha_bytes = crate::tdlt::sha256_digest(&base_bytes);
        let base_sha_hex = crate::tdlt::sha256_hex(&base_bytes);

        let mut target_c = crate::tdlt::RuleSetCompiler::new();
        target_c.add_suffix("alpha.example.com");
        target_c.add_suffix("beta.example.com");
        let target_bytes = target_c.finish();
        let target_sha_bytes = crate::tdlt::sha256_digest(&target_bytes);
        let target_sha_hex = crate::tdlt::sha256_hex(&target_bytes);

        let domain = b"beta.example.com";
        let mut patch = Vec::new();
        patch.extend_from_slice(crate::tdlt::TDLT_MAGIC);
        patch.extend_from_slice(&crate::tdlt::TDLT_VERSION.to_le_bytes());
        patch.extend_from_slice(&base_sha_bytes);
        patch.extend_from_slice(&target_sha_bytes);
        patch.push(crate::tdlt::OP_ADD_SUFFIX);
        patch.extend_from_slice(&(domain.len() as u16).to_le_bytes());
        patch.extend_from_slice(domain);
        let patch_sha_hex = crate::tdlt::sha256_hex(&patch);

        let entry = crate::tdlt::CatalogEntry {
            id: "test_list".to_string(),
            kind: "domains".to_string(),
            files: crate::tdlt::CatalogFiles {
                trs: Some("release/tachyon/test_list.trs".to_string()),
                trs_delta: Some("release/tachyon/test_list.trs.delta".to_string()),
            },
            sha256_trs: Some(target_sha_hex.clone()),
            size_trs: Some(target_bytes.len() as u64),
            base_sha256_trs_delta: Some(base_sha_hex),
            sha256_trs_delta: Some(patch_sha_hex),
            size_trs_delta: Some(patch.len() as u64),
        };

        let patched = try_apply_tdlt_delta_with_catalog_entry(&base_bytes, &patch, &entry)
            .expect("delta with valid base/patch/target hashes should succeed");
        assert_eq!(patched, target_bytes);

        let mut wrong_base_entry = entry.clone();
        wrong_base_entry.base_sha256_trs_delta =
            Some("0000000000000000000000000000000000000000000000000000000000000000".to_string());
        assert!(
            try_apply_tdlt_delta_with_catalog_entry(&base_bytes, &patch, &wrong_base_entry)
                .is_err()
        );

        let mut wrong_patch = patch.clone();
        wrong_patch[0] = b'X';
        assert!(
            try_apply_tdlt_delta_with_catalog_entry(&base_bytes, &wrong_patch, &entry).is_err()
        );
    }

    #[test]
    fn test_bug007_atomic_swap_binary_replaces_cleanly() {
        let dir = std::env::temp_dir().join(format!("tachyon_bug007_up_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let staged = dir.join("tachyon-core.staged");
        let target = dir.join("tachyon-core");
        std::fs::write(&staged, b"new-elf-binary").unwrap();
        std::fs::write(&target, b"old-elf-binary").unwrap();
        atomic_swap_binary(&staged, &target).expect("atomic swap succeeds");
        assert_eq!(std::fs::read(&target).unwrap(), b"new-elf-binary");
        assert!(!dir.join("tachyon-core.new").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_evaluate_install_precheck_matrix() {
        assert_eq!(
            evaluate_install_precheck("install", "2.0.0-rc.6", "2.0.0-rc.6", false),
            InstallPrecheckDecision::AlreadyLatest
        );
        assert_eq!(
            evaluate_install_precheck("install", "2.0.0-rc.6", "2.0.0-rc.6", true),
            InstallPrecheckDecision::Proceed
        );
        assert_eq!(
            evaluate_install_precheck("install", "2.0.0-rc.7", "2.0.0-rc.6", false),
            InstallPrecheckDecision::InstalledNewerDev
        );
        assert_eq!(
            evaluate_install_precheck("install", "2.0.0-rc.5", "2.0.0-rc.6", false),
            InstallPrecheckDecision::Proceed
        );
        assert_eq!(
            evaluate_install_precheck("reinstall", "2.0.0-rc.6", "2.0.0-rc.6", false),
            InstallPrecheckDecision::Proceed
        );
        assert_eq!(
            evaluate_install_precheck("install_version", "2.0.0-rc.6", "2.0.0-rc.6", false),
            InstallPrecheckDecision::Proceed
        );
        assert_eq!(
            evaluate_install_precheck("install", "not installed", "2.0.0-rc.6", false),
            InstallPrecheckDecision::Proceed
        );
    }

    #[test]
    fn test_resolve_effective_release_tag_pins_current_version_on_reinstall() {
        assert_eq!(
            resolve_effective_release_tag("reinstall", None, "1.9.15").as_deref(),
            Some("v1.9.15")
        );
        assert_eq!(
            resolve_effective_release_tag("reinstall", None, "2.0.4-beta.8 (4bb788a)").as_deref(),
            Some("v2.0.4-beta.8")
        );
        assert_eq!(
            resolve_effective_release_tag("reinstall", None, "v0.7.7-beta.6").as_deref(),
            Some("v0.7.7-beta.6")
        );
        assert_eq!(
            resolve_effective_release_tag("reinstall", Some("v2.0.3"), "2.0.4-beta.8").as_deref(),
            Some("v2.0.3")
        );
        assert_eq!(
            resolve_effective_release_tag("reinstall", None, "not installed"),
            None
        );
        assert_eq!(
            resolve_effective_release_tag("reinstall", None, "0.0.0"),
            None
        );
        assert_eq!(
            resolve_effective_release_tag("install", None, "1.9.15"),
            None
        );
    }

    #[test]
    fn test_reconcile_cached_check_cache_after_out_of_band_opkg_install() {
        let dir = std::env::temp_dir().join(format!("tachyon_issue627_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Forward case (#627): cache recorded outdated_same_release (b83ac7cc -> ff063e49),
        // then user upgraded via opkg to ff063e49. Cache read must report latest without banner.
        let tachyon_cache = dir.join("tachyon.json");
        std::fs::write(
            &tachyon_cache,
            serde_json::to_string(&json!({
                "component": "tachyon",
                "status": "outdated_same_release",
                "changed": true,
                "current_version": "2.0.0-rc.6",
                "latest_version": "2.0.0-rc.6",
                "current_sha": "b83ac7ccc13e1111222233334444555566667777",
                "latest_sha": "ff063e49f2541111222233334444555566667777",
                "updated_at": 1_700_000_000i64
            }))
            .unwrap(),
        )
        .unwrap();

        let res_fwd = read_component_check_cache_from_dir(
            &dir,
            "2.0.0-rc.6",
            "ff063e49f2541111222233334444555566667777",
            None,
            "auto",
        );
        let entry = &res_fwd["results"][0];
        assert_eq!(entry["status"], "latest");
        assert_eq!(entry["changed"], false);
        assert_eq!(
            entry["current_sha"],
            "ff063e49f2541111222233334444555566667777"
        );
        assert!(is_check_cache_stale_for(
            &tachyon_cache,
            1_700_000_010,
            3600,
            "tachyon",
            "2.0.0-rc.6",
            "ff063e49f2541111222233334444555566667777",
            "auto",
            "2.0.0-rc.6",
        ));
        assert!(!is_check_cache_stale_for(
            &tachyon_cache,
            1_700_000_010,
            3600,
            "tachyon",
            "2.0.0-rc.6",
            "b83ac7ccc13e1111222233334444555566667777",
            "auto",
            "2.0.0-rc.6",
        ));

        // Reverse case (#627): cache recorded latest at b83ac7cc, then older 5cca7960 was installed.
        std::fs::write(
            &tachyon_cache,
            serde_json::to_string(&json!({
                "component": "tachyon",
                "status": "latest",
                "changed": false,
                "current_version": "2.0.0-rc.6",
                "latest_version": "2.0.0-rc.6",
                "current_sha": "b83ac7ccc13e1111222233334444555566667777",
                "latest_sha": "b83ac7ccc13e1111222233334444555566667777",
                "updated_at": 1_700_000_000i64
            }))
            .unwrap(),
        )
        .unwrap();
        let res_rev = read_component_check_cache_from_dir(
            &dir,
            "2.0.0-rc.6",
            "5cca7960abcd1111222233334444555566667777",
            None,
            "auto",
        );
        let entry_rev = &res_rev["results"][0];
        assert_eq!(entry_rev["status"], "outdated_same_release");
        assert_eq!(entry_rev["changed"], true);
        assert!(
            entry_rev["message"]
                .as_str()
                .unwrap()
                .contains("5cca7960 -> b83ac7cc")
        );
        assert_eq!(
            entry_rev["compare_url"],
            "https://github.com/Dushnilin/tachyon/compare/5cca796...b83ac7c"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_build_github_compare_url_and_payload_parser() {
        assert_eq!(
            build_github_compare_url(
                "https://github.com/Dushnilin/tachyon/",
                "2679d0c93abcdef1234567890",
                "9aa0d98b1fedcba0987654321",
            ),
            "https://github.com/Dushnilin/tachyon/compare/2679d0c...9aa0d98"
        );
        assert_eq!(
            build_github_compare_url("Dushnilin/tachyon", "aaaaaaa1", "aaaaaaa2"),
            ""
        );
        assert_eq!(
            build_github_compare_url("Dushnilin/tachyon", "not-a-sha", "9aa0d98"),
            ""
        );

        let mut commits = Vec::new();
        for i in 0..30 {
            let sha = format!("{i:07x}1234567890abcdef");
            commits.push(json!({
                "sha": sha,
                "commit": {
                    "message": format!("fix: commit {i}\n\nLong body ignored"),
                    "author": { "date": "2027-01-01T15:00:00Z" }
                }
            }));
        }
        let raw = serde_json::to_vec(&json!({
            "status": "ahead",
            "total_commits": 30,
            "commits": commits,
        }))
        .unwrap();
        let parsed =
            parse_github_compare_payload(&raw, "Dushnilin/tachyon", "2679d0c", "9aa0d98").unwrap();
        assert_eq!(parsed["ok"], true);
        assert_eq!(parsed["total_commits"], 30);
        assert_eq!(
            parsed["compare_url"],
            "https://github.com/Dushnilin/tachyon/compare/2679d0c...9aa0d98"
        );
        let list = parsed["commits"].as_array().unwrap();
        assert_eq!(list.len(), 25);
        assert_eq!(list[0]["message"], "fix: commit 29");
        assert_eq!(list[0]["sha"], "000001d");
        assert_eq!(
            list[0]["url"],
            "https://github.com/Dushnilin/tachyon/commit/000001d1234567890abcdef"
        );
    }

    #[test]
    fn test_reconcile_cached_check_entry_clears_stale_compare_fields() {
        let cached = json!({
            "component": "tachyon",
            "status": "outdated_same_release",
            "changed": true,
            "current_version": "2.0.5",
            "latest_version": "2.0.5",
            "current_sha": "1111111abcdef",
            "latest_sha": "9999999fedcba",
            "compare_url": "https://github.com/Dushnilin/tachyon/compare/1111111...9999999",
            "compare_commits": [{"sha": "2222222", "message": "old"}],
            "compare_total_commits": 1
        });
        let (reconciled_diff, changed_diff) =
            reconcile_cached_check_entry("tachyon", cached.clone(), "2.0.5", "3333333aaaaaa");
        assert!(changed_diff);
        assert_eq!(reconciled_diff["status"], "outdated_same_release");
        assert_eq!(
            reconciled_diff["compare_url"],
            "https://github.com/Dushnilin/tachyon/compare/3333333...9999999"
        );
        assert!(reconciled_diff.get("compare_commits").is_none());
        assert!(reconciled_diff.get("compare_total_commits").is_none());

        let (reconciled_same, changed_same) =
            reconcile_cached_check_entry("tachyon", cached, "2.0.5", "9999999fedcba");
        assert!(changed_same);
        assert_eq!(reconciled_same["status"], "latest");
        assert!(reconciled_same.get("compare_url").is_none());
        assert!(reconciled_same.get("compare_commits").is_none());
    }

    #[test]
    fn test_reconcile_dead_self_update_status_and_apk_no_scripts_flag() {
        assert!(APK_SYNC_ARGS.contains(&"--no-scripts"));
        assert!(!APK_SYNC_ARGS.contains(&"--scripts=no"));

        let mut upgraded = json!({
            "running": true,
            "completed": false,
            "success": true,
            "component": "tachyon",
            "action": "install",
            "current_version": "2.0.0-rc.6",
            "latest_version": "2.0.0-rc.7",
        });
        assert!(reconcile_dead_self_update_status(
            &mut upgraded,
            "2.0.0-rc.7",
            1_700_000_100
        ));
        assert_eq!(upgraded["running"], false);
        assert_eq!(upgraded["completed"], true);
        assert_eq!(upgraded["success"], true);
        assert_eq!(upgraded["exit_code"], 0);
        assert_eq!(upgraded["current_version"], "2.0.0-rc.7");
        assert_eq!(upgraded["changed"], true);

        let mut same_ver = json!({
            "running": true,
            "completed": false,
            "success": true,
            "component": "tachyon",
            "action": "install",
            "current_version": "2.0.0-rc.7",
        });
        assert!(!reconcile_dead_self_update_status(
            &mut same_ver,
            "2.0.0-rc.7",
            1_700_000_100
        ));
        assert_eq!(same_ver["running"], true);

        let mut other_comp = json!({
            "running": true,
            "component": "tachyon-core",
            "action": "install",
            "current_version": "0.6.9",
        });
        assert!(!reconcile_dead_self_update_status(
            &mut other_comp,
            "2.0.0-rc.7",
            1_700_000_100
        ));
    }

    #[test]
    fn test_release_matches_policy_and_fresher_candidate() {
        let stable = json!({ "tag_name": "v2.0.0", "prerelease": false, "draft": false });
        let rc8 = json!({ "tag_name": "v2.0.0-rc.8", "prerelease": true, "draft": false });
        let draft_rc9 = json!({ "tag_name": "v2.0.0-rc.9", "prerelease": true, "draft": true });
        let legacy = json!({ "tag_name": "1.8.9", "prerelease": false, "draft": false });
        let atom_rc9 = json!({ "tag": "v2.0.0-rc.9", "prerelease": true });

        assert!(release_matches_policy(&stable, false, true));
        assert!(!release_matches_policy(&rc8, false, true));
        assert!(release_matches_policy(&rc8, true, true));
        assert!(!release_matches_policy(&draft_rc9, true, true));
        assert!(!release_matches_policy(&legacy, true, true));
        assert!(release_matches_policy(&legacy, false, false));

        // Stale REST (rc.8) vs fresh Atom (rc.9) -> picks Atom
        let (picked, from_atom) =
            pick_fresher_release_candidate(Some(rc8.clone()), Some(atom_rc9.clone())).unwrap();
        assert!(from_atom);
        assert_eq!(picked["tag"], "v2.0.0-rc.9");

        // Equal versions -> keeps REST (preserves SHA256 asset digests and metadata)
        let atom_rc8 = json!({ "tag": "v2.0.0-rc.8", "prerelease": true });
        let (picked_eq, from_atom_eq) =
            pick_fresher_release_candidate(Some(rc8.clone()), Some(atom_rc8)).unwrap();
        assert!(!from_atom_eq);
        assert_eq!(picked_eq["tag_name"], "v2.0.0-rc.8");

        // Atom only -> picks Atom
        let (picked_atom, from_atom_only) =
            pick_fresher_release_candidate(None, Some(atom_rc9)).unwrap();
        assert!(from_atom_only);
        assert_eq!(picked_atom["tag"], "v2.0.0-rc.9");

        assert!(pick_fresher_release_candidate(None, None).is_none());
    }

    #[test]
    fn test_merge_atom_fresh_releases_prepends_newer_without_duplicates() {
        let rest_stale = vec![
            json!({ "tag": "v2.0.0-rc.8" }),
            json!({ "tag": "v2.0.0-rc.7" }),
            json!({ "tag": "v2.0.0-rc.6" }),
            json!({ "tag": "v2.0.0-rc.5" }),
            json!({ "tag": "v2.0.0-rc.3" }),
        ];
        let atom = vec![
            json!({ "tag": "v2.0.0-rc.9" }),
            json!({ "tag": "v2.0.0-rc.8" }),
            json!({ "tag": "v2.0.0-rc.7" }),
        ];

        let merged = merge_atom_fresh_releases(rest_stale, atom.clone(), 5);
        let tags: Vec<&str> = merged.iter().filter_map(|v| v["tag"].as_str()).collect();
        assert_eq!(
            tags,
            vec![
                "v2.0.0-rc.9",
                "v2.0.0-rc.8",
                "v2.0.0-rc.7",
                "v2.0.0-rc.6",
                "v2.0.0-rc.5"
            ]
        );

        let rest_fresh = vec![
            json!({ "tag": "v2.0.0-rc.9" }),
            json!({ "tag": "v2.0.0-rc.8" }),
            json!({ "tag": "v2.0.0-rc.7" }),
            json!({ "tag": "v2.0.0-rc.6" }),
            json!({ "tag": "v2.0.0-rc.5" }),
        ];
        let merged_unchanged = merge_atom_fresh_releases(rest_fresh, atom, 5);
        let tags_unchanged: Vec<&str> = merged_unchanged
            .iter()
            .filter_map(|v| v["tag"].as_str())
            .collect();
        assert_eq!(
            tags_unchanged,
            vec![
                "v2.0.0-rc.9",
                "v2.0.0-rc.8",
                "v2.0.0-rc.7",
                "v2.0.0-rc.6",
                "v2.0.0-rc.5"
            ]
        );

        let reordered_rest = vec![
            json!({ "tag": "v2.0.1-rc.9" }),
            json!({ "tag": "v2.0.1-rc.8" }),
            json!({ "tag": "v2.0.1-rc.10" }),
            json!({ "tag": "v2.0.1-rc.7" }),
        ];
        let sorted = merge_atom_fresh_releases(reordered_rest, vec![], 5);
        let sorted_tags: Vec<&str> = sorted.iter().filter_map(|v| v["tag"].as_str()).collect();
        assert_eq!(
            sorted_tags,
            vec!["v2.0.1-rc.10", "v2.0.1-rc.9", "v2.0.1-rc.8", "v2.0.1-rc.7"]
        );
    }

    #[test]
    fn test_sync_check_cache_updates_stale_rc_cache_to_outdated() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_sync_cache_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let cache_file = dir.join("tachyon.json");
        std::fs::write(
            &cache_file,
            json!({
                "component": "tachyon",
                "current_version": "2.0.1-rc.9",
                "latest_version": "2.0.1-rc.9",
                "status": "latest",
                "changed": false,
                "update_channel": "beta",
                "updated_at": 1_700_000_000i64
            })
            .to_string(),
        )
        .unwrap();

        let updated = sync_check_cache_with_fresher_release_in(
            &dir,
            "tachyon",
            &json!({
                "tag": "v2.0.1-rc.10",
                "prerelease": true,
                "release_url": "https://github.com/Dushnilin/tachyon/releases/tag/v2.0.1-rc.10"
            }),
            "2.0.1-rc.9",
            "beta",
            true,
            1_700_000_500,
        );
        assert!(updated);
        let parsed: Value =
            serde_json::from_str(&std::fs::read_to_string(&cache_file).unwrap()).unwrap();
        assert_eq!(parsed["latest_version"], "2.0.1-rc.10");
        assert_eq!(parsed["status"], "outdated");
        assert_eq!(parsed["changed"], true);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_invalidate_releases_cache_removes_only_target_component() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_rel_cache_inval_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let t1 = dir.join("v3_tachyon_abc_auto_true_5_1.json");
        let t2 = dir.join("v3_tachyon_abc_auto_true_5_2.json");
        let c1 = dir.join("v3_sing_box_def_auto_true_5_1.json");
        std::fs::write(&t1, "[]").unwrap();
        std::fs::write(&t2, "[]").unwrap();
        std::fs::write(&c1, "[]").unwrap();

        invalidate_releases_cache_in_dir(&dir, "tachyon");

        assert!(!t1.exists());
        assert!(!t2.exists());
        assert!(c1.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_check_update_error_payload_reports_failure_for_tachyon_and_core() {
        let t_err = build_check_update_error_payload(
            "tachyon",
            "2.0.0-rc.8",
            "timeout".to_string(),
            Some("job-t"),
            1_700_000_200,
        );
        assert_eq!(t_err["success"], false);
        assert_eq!(t_err["status"], "");
        assert_eq!(t_err["exit_code"], 1);
        assert_eq!(t_err["component"], "tachyon");
        assert_eq!(t_err["current_version"], "2.0.0-rc.8");

        let c_err = build_check_update_error_payload(
            "sing_box",
            "0.7.0-rc.4",
            "rate limit".to_string(),
            Some("job-c"),
            1_700_000_201,
        );
        assert_eq!(c_err["success"], false);
        assert_eq!(c_err["status"], "");
        assert_eq!(c_err["exit_code"], 1);
        assert_eq!(c_err["component"], "tachyon-core");
        assert_eq!(c_err["current_version"], "0.7.0-rc.4");
    }

    #[test]
    fn test_edition_asset_selection_full_vs_light_and_order_independence() {
        assert!(is_light_asset("tachyon-aarch64-v2.0.0_light.apk"));
        assert!(is_light_asset("tachyon-core-aarch64-v0.7.0_light.tar.gz"));
        assert!(is_light_asset("tachyon-entware-mipsel-v2.0.0_light.tar.gz"));
        assert!(!is_light_asset("tachyon-aarch64-v2.0.0.apk"));
        assert!(!is_light_asset("tachyon-light-aarch64-v2.0.0.apk"));

        // Light assets intentionally listed FIRST to verify "full" never accidentally picks _light.
        let owrt_assets = vec![
            json!({
                "name": "tachyon-aarch64-v2.0.0_light.apk",
                "browser_download_url": "https://example/tachyon-aarch64-v2.0.0_light.apk"
            }),
            json!({
                "name": "tachyon-aarch64-v2.0.0_light.ipk",
                "browser_download_url": "https://example/tachyon-aarch64-v2.0.0_light.ipk"
            }),
            json!({
                "name": "tachyon-aarch64-v2.0.0.apk",
                "browser_download_url": "https://example/tachyon-aarch64-v2.0.0.apk"
            }),
            json!({
                "name": "tachyon-aarch64-v2.0.0.ipk",
                "browser_download_url": "https://example/tachyon-aarch64-v2.0.0.ipk"
            }),
        ];
        assert_eq!(
            select_openwrt_package_asset_for_edition(&owrt_assets, &["aarch64"], ".apk", "full")
                .unwrap()
                .0,
            "tachyon-aarch64-v2.0.0.apk"
        );
        assert_eq!(
            select_openwrt_package_asset_for_edition(&owrt_assets, &["aarch64"], ".ipk", "light")
                .unwrap()
                .0,
            "tachyon-aarch64-v2.0.0_light.ipk"
        );
        assert_eq!(
            select_openwrt_package_asset(&owrt_assets, &["aarch64"], ".apk")
                .unwrap()
                .0,
            "tachyon-aarch64-v2.0.0.apk"
        );

        let entware_assets = vec![
            json!({
                "name": "tachyon-entware-mipsel-v2.0.0_light.tar.gz",
                "browser_download_url": "https://example/tachyon-entware-mipsel-v2.0.0_light.tar.gz"
            }),
            json!({
                "name": "tachyon-entware-mipsel-v2.0.0.tar.gz",
                "browser_download_url": "https://example/tachyon-entware-mipsel-v2.0.0.tar.gz"
            }),
        ];
        assert_eq!(
            select_entware_tachyon_asset_for_edition(&entware_assets, &["mipsel"], "full")
                .unwrap()
                .0,
            "tachyon-entware-mipsel-v2.0.0.tar.gz"
        );
        assert_eq!(
            select_entware_tachyon_asset_for_edition(&entware_assets, &["mipsel"], "light")
                .unwrap()
                .0,
            "tachyon-entware-mipsel-v2.0.0_light.tar.gz"
        );

        let core_assets = vec![
            json!({
                "name": "tachyon-core-aarch64-musl_light.tar.gz",
                "browser_download_url": "https://example/tachyon-core-aarch64-musl_light.tar.gz"
            }),
            json!({
                "name": "tachyon-core-aarch64-musl.tar.gz",
                "browser_download_url": "https://example/tachyon-core-aarch64-musl.tar.gz"
            }),
            json!({
                "name": "tachyon-core-mipsel-v0.7.0_light.tar.gz",
                "browser_download_url": "https://example/tachyon-core-mipsel-v0.7.0_light.tar.gz"
            }),
            json!({
                "name": "tachyon-core-mipsel-v0.7.0.tar.gz",
                "browser_download_url": "https://example/tachyon-core-mipsel-v0.7.0.tar.gz"
            }),
        ];
        assert_eq!(
            select_entware_core_asset_for_edition(&core_assets, &["aarch64"], "full")
                .unwrap()
                .0,
            "tachyon-core-aarch64-musl.tar.gz"
        );
        assert_eq!(
            select_entware_core_asset_for_edition(&core_assets, &["aarch64"], "light")
                .unwrap()
                .0,
            "tachyon-core-aarch64-musl_light.tar.gz"
        );
        assert_eq!(
            select_release_asset_for_edition(&core_assets, &["mipsel"], "light")
                .unwrap()
                .0,
            "tachyon-core-mipsel-v0.7.0_light.tar.gz"
        );
    }

    #[tokio::test]
    async fn test_edition_preferences_snapshot_and_restore_on_failure() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_edition_restore_{}_{}",
            std::process::id(),
            store::unix_now_secs()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store_path = dir.join("store.json");
        let state = store::AppState::load_or_create(&store_path).unwrap();
        {
            let mut d = state.data.write().await;
            d.settings.preferred_edition = "full".to_string();
            d.settings.preferred_core_edition = "full".to_string();
        }
        state.save().await.unwrap();

        let (prev_ed, prev_core_ed) = snapshot_edition_preferences(&state).await;
        apply_edition_preferences(&state, "light", true)
            .await
            .unwrap();
        {
            let d = state.data.read().await;
            assert_eq!(d.settings.preferred_edition, "light");
            assert_eq!(d.settings.preferred_core_edition, "light");
        }

        // Core installation failed: both preferences must roll back.
        restore_edition_preferences(&state, &prev_ed, &prev_core_ed, true)
            .await
            .unwrap();
        {
            let d = state.data.read().await;
            assert_eq!(d.settings.preferred_edition, "full");
            assert_eq!(d.settings.preferred_core_edition, "full");
        }

        // Core switched to light, then tachyon package failed: keep new core edition, revert panel edition.
        apply_edition_preferences(&state, "light", true)
            .await
            .unwrap();
        restore_edition_preferences(&state, &prev_ed, &prev_core_ed, false)
            .await
            .unwrap();
        {
            let d = state.data.read().await;
            assert_eq!(d.settings.preferred_edition, "full");
            assert_eq!(d.settings.preferred_core_edition, "light");
        }
        let reloaded = store::AppState::load_or_create(&store_path).unwrap();
        {
            let d_disk = reloaded.data.read().await;
            assert_eq!(d_disk.settings.preferred_edition, "full");
            assert_eq!(d_disk.settings.preferred_core_edition, "light");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_check_cache_invalidates_and_filters_on_update_channel_change() {
        let base = std::env::temp_dir().join(format!(
            "tachyon_channel_cache_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        let check_dir = base.join("checks");
        let rel_dir = base.join("releases");
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&check_dir).unwrap();
        std::fs::create_dir_all(&rel_dir).unwrap();

        let tachyon_cache = check_dir.join("tachyon.json");
        std::fs::write(
            &tachyon_cache,
            serde_json::to_string(&json!({
                "component": "tachyon",
                "status": "latest",
                "changed": false,
                "current_version": "2.0.0",
                "latest_version": "2.0.0",
                "update_channel": "auto",
                "include_prerelease": false,
                "updated_at": 1_700_000_000i64
            }))
            .unwrap(),
        )
        .unwrap();

        let same_channel =
            read_component_check_cache_from_dir(&check_dir, "2.0.0", "", None, "auto");
        assert_eq!(same_channel["update_channel"], "auto");
        assert_eq!(same_channel["results"].as_array().unwrap().len(), 1);
        assert!(!is_check_cache_stale_for(
            &tachyon_cache,
            1_700_000_010,
            3600,
            "tachyon",
            "2.0.0",
            "",
            "auto",
            "2.0.0",
        ));

        // Switching channel to beta must ignore and mark stale the previous auto/stable cache.
        let beta_channel =
            read_component_check_cache_from_dir(&check_dir, "2.0.0", "", None, "beta");
        assert_eq!(beta_channel["update_channel"], "beta");
        assert!(beta_channel["results"].as_array().unwrap().is_empty());
        assert!(is_check_cache_stale_for(
            &tachyon_cache,
            1_700_000_010,
            3600,
            "tachyon",
            "2.0.0",
            "",
            "beta",
            "2.0.0",
        ));

        // Legacy cache entry without explicit include_prerelease must also be rejected under beta.
        std::fs::write(
            &tachyon_cache,
            serde_json::to_string(&json!({
                "component": "tachyon",
                "status": "latest",
                "changed": false,
                "current_version": "2.0.0",
                "latest_version": "2.0.0",
                "updated_at": 1_700_000_000i64
            }))
            .unwrap(),
        )
        .unwrap();
        let legacy_under_beta =
            read_component_check_cache_from_dir(&check_dir, "2.0.0", "", None, "beta");
        assert!(legacy_under_beta["results"].as_array().unwrap().is_empty());
        assert!(is_check_cache_stale_for(
            &tachyon_cache,
            1_700_000_010,
            3600,
            "tachyon",
            "2.0.0",
            "",
            "beta",
            "2.0.0",
        ));

        // Invalidate helper wipes both check and release catalog caches cleanly.
        let rel_file = rel_dir.join("v3_tachyon_abc_auto_false_5_1.json");
        std::fs::write(&rel_file, "[]").unwrap();
        invalidate_all_update_caches_in(&check_dir, &rel_dir);
        assert!(!tachyon_cache.exists());
        assert!(!rel_file.exists());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_safe_update_preflight_checks_backup_config_and_space() {
        let base =
            std::env::temp_dir().join(format!("tachyon-safe-upd-preflight-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let data_dir = base.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let cfg_path = base.join("tachyon.yaml");
        let bin_path = base.join("tachyon-core");

        // 1. Missing everything -> not ready
        let rep1 = evaluate_safe_update_preflight(
            &data_dir,
            &cfg_path,
            "tachyon-core",
            Some(&bin_path),
            Some(1024 * 1024),
            SAFE_UPDATE_MIN_FREE_BYTES,
        );
        assert!(!rep1.ready);
        assert!(!rep1.has_existing_backup);
        assert!(!rep1.has_saved_config);
        assert!(rep1.errors.len() >= 3);

        // 2. Create config + binary (no backup yet) -> ready with no spurious backup warning
        std::fs::write(&cfg_path, "settings: {}\n").unwrap();
        std::fs::write(&bin_path, b"elf-core-binary").unwrap();
        let rep_no_backup = evaluate_safe_update_preflight(
            &data_dir,
            &cfg_path,
            "tachyon-core",
            Some(&bin_path),
            Some(32 * 1024 * 1024),
            SAFE_UPDATE_MIN_FREE_BYTES,
        );
        assert!(
            rep_no_backup.ready,
            "expected preflight ready without prior backup, got: {:?}",
            rep_no_backup.errors
        );
        assert!(!rep_no_backup.has_existing_backup);
        assert!(rep_no_backup.can_create_backup);
        assert!(
            rep_no_backup.warnings.is_empty(),
            "expected no warnings when backup can be created before install, got: {:?}",
            rep_no_backup.warnings
        );

        // 2b. Create backup -> still ready
        snapshots::backup_binary(&data_dir, "tachyon-core", &bin_path, "0.4.8").unwrap();

        let rep2 = evaluate_safe_update_preflight(
            &data_dir,
            &cfg_path,
            "tachyon-core",
            Some(&bin_path),
            Some(32 * 1024 * 1024),
            SAFE_UPDATE_MIN_FREE_BYTES,
        );
        assert!(
            rep2.ready,
            "expected preflight ready, got: {:?}",
            rep2.errors
        );
        assert!(rep2.has_existing_backup);
        assert!(rep2.has_saved_config);

        // 3. Insufficient space -> blocked
        let rep3 = evaluate_safe_update_preflight(
            &data_dir,
            &cfg_path,
            "tachyon-core",
            Some(&bin_path),
            Some(1024),
            SAFE_UPDATE_MIN_FREE_BYTES,
        );
        assert!(!rep3.ready);

        // 4. df -kP parser works
        let df_sample = "Filesystem 1024-blocks Used Available Capacity Mounted on\n/dev/root 32768 12000 20768 37% /\n";
        assert_eq!(parse_df_avail_bytes(df_sample), Some(20768 * 1024));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn test_safe_update_pending_state_and_guard_script_generation() {
        let base =
            std::env::temp_dir().join(format!("tachyon-safe-upd-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let data_dir = base.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();

        let pending = SafeUpdatePendingState {
            component: "tachyon-core".to_string(),
            target_version: "0.4.9".to_string(),
            previous_version: "0.4.8".to_string(),
            target_bin_path: "/usr/bin/tachyon-core".to_string(),
            backup_bin_path: data_dir
                .join("backups/tachyon-core/binary")
                .display()
                .to_string(),
            config_path: "/etc/tachyon/tachyon.yaml".to_string(),
            config_backup_path: safe_update_config_backup_path(&data_dir)
                .display()
                .to_string(),
            started_at: 1_700_000_000,
            deadline_at: 1_700_000_600,
            confirm_mins: 10,
            rollback_attempts: 0,
            max_rollback_attempts: 1,
            status: "pending".to_string(),
            last_error: String::new(),
        };

        let pending_path = write_safe_update_pending(&data_dir, &pending).unwrap();
        assert!(pending_path.is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&pending_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        let loaded = read_safe_update_pending(&data_dir).unwrap();
        assert_eq!(loaded.component, "tachyon-core");
        assert_eq!(loaded.deadline_at, 1_700_000_600);
        assert_eq!(loaded.status, "pending");

        let guard_path = write_safe_update_guard_script(
            &data_dir,
            Path::new("/etc/init.d/tachyon"),
            Path::new("/etc/init.d/tachyon-core"),
        )
        .unwrap();
        assert!(guard_path.is_file());
        let script = std::fs::read_to_string(&guard_path).unwrap();
        assert!(script.starts_with("#!/bin/sh\n"));
        assert!(script.contains("safe_update_pending.json"));
        assert!(script.contains("rollback_attempts"));
        assert!(script.contains("max_rollback_attempts"));
        assert!(script.contains("rolled_back"));
        assert!(script.contains("ui_assets/restore_map.txt"));
        assert!(script.contains("/tmp/luci-indexcache*"));
        assert!(!script.contains("[[ "));

        clear_safe_update_pending(&data_dir);
        assert!(read_safe_update_pending(&data_dir).is_none());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn collect_wg_endpoints_from_config_json_and_conntrack_args() {
        let cfg = json!({
            "endpoints": [
                {
                    "type": "wireguard",
                    "tag": "wg-src_warp",
                    "peers": [
                        { "address": "162.159.192.1", "port": 2408 },
                        { "address": "engage.cloudflareclient.com", "port": 1701 }
                    ]
                },
                {
                    "type": "tun",
                    "tag": "tun-in"
                }
            ],
            "outbounds": [
                {
                    "type": "wireguard",
                    "tag": "wg-legacy",
                    "server": "198.51.100.10",
                    "server_port": 51820
                }
            ]
        });

        let (tags, peers) = collect_wg_endpoints_from_config_json(&cfg);
        assert_eq!(tags, vec!["wg-src_warp", "wg-legacy"]);
        assert_eq!(
            peers,
            vec![
                ("162.159.192.1".to_string(), 2408),
                ("engage.cloudflareclient.com".to_string(), 1701),
                ("198.51.100.10".to_string(), 51820),
            ]
        );
        assert_eq!(
            build_conntrack_udp_delete_args("162.159.192.1", 2408),
            vec![
                "-D",
                "-p",
                "udp",
                "--dst",
                "162.159.192.1",
                "--dport",
                "2408"
            ]
        );
        assert_eq!(
            build_conntrack_udp_delete_args("engage.cloudflareclient.com", 1701),
            vec!["-D", "-p", "udp", "--dport", "1701"]
        );

        let yaml_cfg = crate::yaml_codec::parse_json_or_yaml(
            "schema: tachyon/v1\nupstreams:\n  - id: awg-main\n    type: awg\n    peers:\n      - address: 162.159.193.1\n        port: 2408\n",
        )
        .expect("parse yaml");
        let (yaml_tags, yaml_peers) = collect_wg_endpoints_from_config_json(&yaml_cfg);
        assert_eq!(yaml_tags, vec!["awg-main"]);
        assert_eq!(yaml_peers, vec![("162.159.193.1".to_string(), 2408)]);
    }

    #[test]
    fn updater_uses_effective_yaml_path_over_stale_legacy_core_config_path() {
        let tmp =
            std::env::temp_dir().join(format!("tachyon_updater_eff_yaml_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let yaml_path = tmp.join("tachyon.yaml");
        let state = crate::store::AppState::load_or_create(&yaml_path).expect("state");
        let settings = crate::store::GlobalSettings {
            core_config_path: "/etc/tachyon-core/config.json".to_string(),
            ..Default::default()
        };
        let resolved = CoreManager::effective_core_config_path_for(&state, &settings);
        assert_eq!(resolved, yaml_path);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn pick_best_ready_release_skips_incomplete_and_keeps_atom_entries() {
        let ready_prev = json!({
            "tag_name": "v2.0.1",
            "prerelease": false,
            "draft": false,
            "assets": [
                {
                    "name": "tachyon-aarch64-v2.0.1_light.apk",
                    "browser_download_url": "https://example/tachyon-aarch64-v2.0.1_light.apk"
                }
            ]
        });
        let incomplete_empty = json!({
            "tag_name": "v2.0.2",
            "prerelease": false,
            "draft": false,
            "assets": []
        });
        let incomplete_full_only = json!({
            "tag_name": "v2.0.3",
            "prerelease": false,
            "draft": false,
            "assets": [
                {
                    "name": "tachyon-aarch64-v2.0.3.apk",
                    "browser_download_url": "https://example/tachyon-aarch64-v2.0.3.apk"
                }
            ]
        });
        let ready_new = json!({
            "tag_name": "v2.0.4",
            "prerelease": false,
            "draft": false,
            "assets": [
                {
                    "name": "tachyon-aarch64-v2.0.4.apk",
                    "browser_download_url": "https://example/tachyon-aarch64-v2.0.4.apk"
                },
                {
                    "name": "tachyon-aarch64-v2.0.4_light.apk",
                    "browser_download_url": "https://example/tachyon-aarch64-v2.0.4_light.apk"
                }
            ]
        });
        let atom_entry = json!({
            "tag": "v2.0.5",
            "version": "2.0.5",
            "prerelease": false,
            "draft": false
        });

        // Empty or full-only assets must be skipped in favor of earlier complete light release.
        let picked_fallback = pick_best_release_filtered(
            &[
                incomplete_empty.clone(),
                incomplete_full_only.clone(),
                ready_prev.clone(),
            ],
            false,
            true,
            |rel| {
                release_has_asset_for_target_with_env(
                    rel,
                    "tachyon",
                    &["aarch64", "arm64"],
                    ".apk",
                    "light",
                    false,
                )
            },
        )
        .expect("must fall back to complete light release");
        assert_eq!(picked_fallback["tag_name"], "v2.0.1");

        // When target _light asset is present, the newer release is selected.
        let picked_new = pick_best_release_filtered(
            &[incomplete_full_only, ready_new.clone(), ready_prev.clone()],
            false,
            true,
            |rel| {
                release_has_asset_for_target_with_env(
                    rel,
                    "tachyon",
                    &["aarch64", "arm64"],
                    ".apk",
                    "light",
                    false,
                )
            },
        )
        .expect("must select complete newer light release");
        assert_eq!(picked_new["tag_name"], "v2.0.4");

        // Atom entries carry no assets array and must remain eligible.
        let picked_atom = pick_best_ready_release(
            &[ready_new, atom_entry],
            false,
            true,
            "tachyon",
            &["aarch64", "arm64"],
            "light",
        )
        .expect("must keep Atom candidate without assets field");
        assert_eq!(picked_atom["tag"], "v2.0.5");
    }

    #[test]
    fn test_stable_vs_beta_selection_and_tag_candidates() {
        let releases = vec![
            json!({
                "tag_name": "v2.0.2-beta.1",
                "prerelease": true,
                "draft": false,
                "assets": [{ "name": "tachyon-aarch64-linux-musl.tar.gz" }]
            }),
            json!({
                "tag_name": "v2.0.1",
                "prerelease": false,
                "draft": false,
                "assets": [{ "name": "tachyon-aarch64-linux-musl.tar.gz" }]
            }),
        ];
        let stable = pick_best_release(&releases, false, true).expect("stable release");
        assert_eq!(stable["tag_name"], "v2.0.1");
        let beta = pick_best_release(&releases, true, true).expect("beta release");
        assert_eq!(beta["tag_name"], "v2.0.2-beta.1");

        assert_eq!(expand_tag_candidates("2.0.1"), vec!["2.0.1", "v2.0.1"]);
        assert_eq!(expand_tag_candidates("v2.0.1"), vec!["v2.0.1", "2.0.1"]);
        assert!(expand_tag_candidates("   ").is_empty());
    }

    #[test]
    fn test_tachyon_service_restart_script_waits_for_old_pid_and_verifies_start() {
        let script = build_tachyon_service_restart_script();
        assert!(script.contains("/opt/sbin:/opt/bin"));
        assert!(script.contains("trap '' HUP TERM INT"));
        assert!(script.contains("/sys/fs/cgroup/cgroup.procs"));
        assert!(script.contains("\"$INIT\" stop"));
        assert!(script.contains("old_alive"));
        assert!(script.contains("\"$INIT\" start"));
        assert!(script.contains("daemon_ready"));
        assert!(script.contains(" (deleted)"));
        assert!(script.contains("SELF_BIN=\"$5\""));
        assert!(script.contains("sh \"$INIT\" start"));
        assert!(script.contains("while [ \"$_w\" -lt 12 ]"));
        #[cfg(unix)]
        {
            assert_eq!(
                select_detached_shell_bin_for(true, true, true),
                "/opt/bin/sh"
            );
            assert_eq!(select_detached_shell_bin_for(true, false, true), "/bin/sh");
            assert_eq!(select_detached_shell_bin_for(false, true, true), "/bin/sh");
            assert_eq!(
                select_detached_shell_bin_for(false, true, false),
                "/opt/bin/sh"
            );
            assert_eq!(select_detached_shell_bin_for(true, false, false), "sh");
        }
        assert!(script.contains("ubus call service delete '{\"name\":\"tachyon\"}'"));
        assert!(
            !script.contains("/proc/[0-9]*"),
            "daemon_ready must require PID_FILE after panel bind rather than any /proc tachyon process"
        );
        assert!(!script.contains("exec \"$1\" restart"));
        assert!(!script.contains("sleep 0.2"));

        let guard_launch = build_safe_update_guard_launch_script();
        assert!(guard_launch.contains("trap '' HUP TERM INT"));
        assert!(guard_launch.contains("/sys/fs/cgroup/cgroup.procs"));
        assert!(guard_launch.contains("exec /bin/sh \"$1\" daemon"));
    }

    #[cfg(unix)]
    #[test]
    fn test_restart_script_daemon_ready_requires_new_live_pid_file_and_detached_shell_closes_fds() {
        use std::os::fd::AsRawFd;

        unsafe extern "C" {
            fn dup2(oldfd: i32, newfd: i32) -> i32;
            fn close(fd: i32) -> i32;
        }

        let dir = std::env::temp_dir().join(format!(
            "tachyon_restart_ready_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let pid_file = dir.join("daemon.pid");

        // Extract `daemon_ready() { ... };` from the production restart script and run it via /bin/sh.
        let full = build_tachyon_service_restart_script();
        let start_idx = full.find("daemon_ready() {").expect("daemon_ready start");
        let end_idx = full[start_idx..]
            .find("sleep 3;")
            .map(|off| start_idx + off)
            .expect("daemon_ready end");
        let daemon_ready_def = &full[start_idx..end_idx];

        let eval_ready = |old_pid: &str, pf: &Path| -> bool {
            std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(format!(
                    "OLD_PID=\"$1\"; PID_FILE=\"$2\"; {daemon_ready_def} daemon_ready"
                ))
                .arg("_")
                .arg(old_pid)
                .arg(pf)
                .status()
                .expect("run /bin/sh daemon_ready")
                .success()
        };

        // 1. Missing PID_FILE -> not ready.
        assert!(!eval_ready("111", &pid_file));

        // 2. PID_FILE still pointing at OLD_PID -> not ready.
        let own_pid_str = std::process::id().to_string();
        std::fs::write(&pid_file, format!("{own_pid_str}\n")).unwrap();
        assert!(!eval_ready(&own_pid_str, &pid_file));

        // 3. PID_FILE pointing at non-existent/dead PID -> not ready.
        std::fs::write(&pid_file, "99999999\n").unwrap();
        assert!(!eval_ready("111", &pid_file));

        // 4. Spawn a short-lived process named `tachyon` (symlink to `/bin/sleep`) vs plain `sleep`.
        if Path::new("/bin/sleep").exists() {
            let mut wrong_comm = std::process::Command::new("/bin/sleep")
                .arg("5")
                .spawn()
                .expect("spawn sleep");
            std::fs::write(&pid_file, format!("{}\n", wrong_comm.id())).unwrap();
            if Path::new(&format!("/proc/{}/comm", wrong_comm.id())).exists() {
                assert!(
                    !eval_ready("111", &pid_file),
                    "PID reused by non-tachyon process must not count as daemon_ready"
                );
            }
            let _ = wrong_comm.kill();
            let _ = wrong_comm.wait();

            let fake_tachyon = dir.join("tachyon");
            std::os::unix::fs::symlink("/bin/sleep", &fake_tachyon).expect("symlink tachyon");
            let mut right_comm = std::process::Command::new(&fake_tachyon)
                .arg("5")
                .spawn()
                .expect("spawn fake tachyon");
            std::fs::write(&pid_file, format!("{}\n", right_comm.id())).unwrap();
            assert!(
                eval_ready("111", &pid_file),
                "new live tachyon PID written to PID_FILE must satisfy daemon_ready"
            );
            let _ = right_comm.kill();
            let _ = right_comm.wait();
        }

        // 5. Verify `spawn_detached_unix_shell` does not inherit non-CLOEXEC `fd 1001`.
        let leak_probe = std::fs::File::create(dir.join("leak.lock")).unwrap();
        let leaked_fd = 1001;
        assert_eq!(
            unsafe { dup2(leak_probe.as_raw_fd(), leaked_fd) },
            leaked_fd
        );
        drop(leak_probe);

        let out_marker = dir.join("detached_fd_check");
        let out_str = out_marker.to_string_lossy().into_owned();
        spawn_detached_unix_shell(
            "if [ -e /proc/self/fd/1001 ]; then printf leaked > \"$1\"; else printf clean > \"$1\"; fi",
            &[&out_str],
        )
        .expect("spawn detached shell");
        unsafe {
            let _ = close(leaked_fd);
        }

        // The shell creates the file before printf writes the verdict. Wait for
        // either complete result so a leaked descriptor fails immediately.
        let mut verdict = std::fs::read_to_string(&out_marker);
        for _ in 0..40 {
            if matches!(verdict.as_deref(), Ok("clean" | "leaked")) {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
            verdict = std::fs::read_to_string(&out_marker);
        }
        assert_eq!(verdict.expect("read detached shell verdict"), "clean");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_sigill_detection_streaming_sha256_and_armv6_fallback_asset_issue_773() {
        assert!(is_armv7_asset_name("tachyon-armv7-v2.0.2.apk"));
        assert!(!is_armv7_asset_name("tachyon-armv6-v2.0.2.apk"));

        assert!(is_sigill_error_msg(
            "Прервано сигналом 4 (SIGILL — несовместимые инструкции CPU (например VFP/NEON))"
        ));
        assert!(!is_sigill_error_msg("Код выхода 1"));

        let tmp = std::env::temp_dir().join(format!(
            "tachyon_updater_sha_{}_{:08x}.bin",
            std::process::id(),
            rand::random::<u32>()
        ));
        let payload = vec![0x5Au8; 100_000];
        std::fs::write(&tmp, &payload).unwrap();
        assert_eq!(sha256_hex_file(&tmp).unwrap(), sha256_hex_bytes(&payload));
        let _ = std::fs::remove_file(&tmp);

        let assets = vec![
            json!({
                "name": "tachyon-armv7-v2.0.2.apk",
                "browser_download_url": "https://example/tachyon-armv7-v2.0.2.apk"
            }),
            json!({
                "name": "tachyon-armv6-v2.0.2.apk",
                "browser_download_url": "https://example/tachyon-armv6-v2.0.2.apk"
            }),
        ];
        let fb = select_target_asset_for_component(
            &assets,
            "tachyon",
            &["armv6", "armel", "arm"],
            "full",
        )
        .unwrap();
        assert_eq!(fb.0, "tachyon-armv6-v2.0.2.apk");
    }

    #[test]
    fn test_list_host_tracker_requires_two_consecutive_failures() {
        let mut tracker = ListHostTracker::default();
        tracker.record_failure("raw.githubusercontent.com", "timeout");
        assert!(!tracker.is_dead("raw.githubusercontent.com"));
        tracker.record_success("raw.githubusercontent.com");
        tracker.record_failure("raw.githubusercontent.com", "timeout");
        assert!(!tracker.is_dead("raw.githubusercontent.com"));
        tracker.record_failure("raw.githubusercontent.com", "timeout");
        assert!(tracker.is_dead("raw.githubusercontent.com"));
    }

    #[test]
    fn test_collect_remote_subnet_ruleset_urls_includes_all_fields() {
        let mut store = crate::store::RouterStoreData::default();
        store.conditions.push(crate::store::TrafficCondition {
            id: "c1".into(),
            enabled: true,
            rule_set: vec!["https://ex.invalid/a.trs".into()],
            remote_domain_lists: vec!["https://ex.invalid/b.srs".into()],
            domain_ip_lists: vec!["https://ex.invalid/c.json".into()],
            rule_set_with_subnets: vec!["https://ex.invalid/d.adblock".into()],
            remote_subnet_lists: vec!["https://ex.invalid/e.hosts".into()],
            ..Default::default()
        });
        store.sections.push(crate::store::RoutingSection {
            id: "s1".into(),
            enabled: true,
            rule_set_urls: vec!["https://ex.invalid/f.trs".into()],
            domain_ip_lists: vec!["https://ex.invalid/g.json".into()],
            ..Default::default()
        });
        let urls = collect_remote_subnet_ruleset_urls(&store);
        for expected in [
            "https://ex.invalid/a.trs",
            "https://ex.invalid/b.srs",
            "https://ex.invalid/c.json",
            "https://ex.invalid/d.adblock",
            "https://ex.invalid/e.hosts",
            "https://ex.invalid/f.trs",
            "https://ex.invalid/g.json",
        ] {
            assert!(
                urls.iter().any(|u| u == expected),
                "missing {expected} in {urls:?}"
            );
        }
    }

    #[tokio::test]
    async fn test_sync_remote_lists_keeps_files_over_512kb_without_tmp_collapse() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let mut plain_payload = String::new();
        while plain_payload.len() <= 540_000 {
            plain_payload.push_str("example-large-list-entry.test\n");
        }
        let mut trs_payload = vec![0u8; 540_000];
        trs_payload[0..4].copy_from_slice(b"TSRS");
        trs_payload[4..8].copy_from_slice(&2u32.to_le_bytes());

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let plain_bytes = plain_payload.into_bytes();
        let plain_c = plain_bytes.clone();
        let trs_c = trs_payload.clone();
        let srv = tokio::spawn(async move {
            for _ in 0..4 {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let body = if req.contains("big.trs") {
                    &trs_c
                } else {
                    &plain_c
                };
                let hdr = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = sock.write_all(hdr.as_bytes()).await;
                let _ = sock.write_all(body).await;
            }
        });

        let tmp_dir = std::env::temp_dir().join(format!(
            "tachyon_large_list_test_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let state = crate::store::AppState::load_or_create(tmp_dir.join("tachyon.json")).unwrap();
        let core = CoreManager::new(state);
        let rulesets_dir = tmp_dir.join("rulesets");

        let plain_url = format!("http://{addr}/big.lst");
        let trs_url = format!("http://{addr}/big.trs");
        let mut tracker = ListHostTracker::default();
        let mut validators = ListValidatorMap::new();

        // Direct persist path for /etc/tachyon/rulesets must NOT collapse to /tmp/tachyon-core/rulesets.
        let etc_dir = Path::new("/etc/tachyon/rulesets");
        let etc_plain = etc_dir.join(format!(
            "{}.lst",
            crate::config_gen::custom_ruleset_tag("remote", &plain_url)
        ));
        assert_ne!(
            etc_plain,
            crate::config_gen::remote_plain_ruleset_tmp_path(&plain_url)
        );
        let etc_trs = etc_dir.join(format!(
            "{}.trs",
            crate::config_gen::custom_ruleset_tag("remote", &trs_url)
        ));
        assert_ne!(
            Some(etc_trs),
            crate::config_gen::remote_ruleset_tmp_path(&trs_url)
        );

        let p_out = sync_remote_plain_lists(
            &core,
            &rulesets_dir,
            "",
            None,
            None,
            std::slice::from_ref(&plain_url),
            &mut tracker,
            &mut validators,
        )
        .await;
        assert_eq!(p_out.downloaded, 1);
        assert!(p_out.any_changed);
        let saved_plain = rulesets_dir.join(format!(
            "{}.lst",
            crate::config_gen::custom_ruleset_tag("remote", &plain_url)
        ));
        let tmp_plain = crate::config_gen::remote_plain_ruleset_tmp_path(&plain_url);
        if cfg!(target_os = "linux") && tmp_plain != saved_plain {
            assert!(
                std::fs::metadata(&tmp_plain).is_ok_and(|m| m.len() > 524_288),
                "large plain list must be kept in tmpfs"
            );
            assert!(
                !saved_plain.exists(),
                "large plain list must not be duplicated on flash"
            );
        } else {
            assert!(
                std::fs::metadata(&saved_plain).is_ok_and(|m| m.len() > 524_288),
                "large plain list must not be deleted"
            );
        }

        let s_out = sync_remote_subnet_rulesets(
            &core,
            &rulesets_dir,
            "",
            None,
            None,
            std::slice::from_ref(&trs_url),
            &mut tracker,
            &mut validators,
            None,
        )
        .await;
        assert_eq!(s_out.downloaded, 1);
        assert!(s_out.any_changed);
        let saved_trs = rulesets_dir.join(format!(
            "{}.trs",
            crate::config_gen::custom_ruleset_tag("remote", &trs_url)
        ));
        let tmp_trs = crate::config_gen::remote_ruleset_tmp_path(&trs_url);
        if cfg!(target_os = "linux")
            && let Some(ref tt) = tmp_trs
            && tt != &saved_trs
        {
            assert!(
                std::fs::metadata(tt).is_ok_and(|m| m.len() > 524_288),
                "large .trs ruleset must be kept in tmpfs"
            );
            assert!(
                !saved_trs.exists(),
                "large .trs ruleset must not be duplicated on flash"
            );
        } else {
            assert!(
                std::fs::metadata(&saved_trs).is_ok_and(|m| m.len() > 524_288),
                "large .trs ruleset must not be deleted"
            );
        }

        srv.abort();
        let _ = std::fs::remove_file(&tmp_plain);
        if let Some(tt) = tmp_trs {
            let _ = std::fs::remove_file(&tt);
        }
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}

pub(crate) fn collect_wg_endpoints_from_config_json(
    cfg: &Value,
) -> (Vec<String>, Vec<(String, u16)>) {
    let mut tags: Vec<String> = Vec::new();
    let mut seen_tags = std::collections::HashSet::new();
    let mut peers: Vec<(String, u16)> = Vec::new();
    let mut seen_peers = std::collections::HashSet::new();

    let push_peer =
        |host: &str,
         port: u16,
         peers: &mut Vec<(String, u16)>,
         seen_peers: &mut std::collections::HashSet<(String, u16)>| {
            let h = host.trim().to_string();
            if port == 0 || h.is_empty() {
                return;
            }
            if seen_peers.insert((h.clone(), port)) {
                peers.push((h, port));
            }
        };

    for section_key in ["endpoints", "outbounds", "upstreams"] {
        let Some(arr) = cfg.get(section_key).and_then(Value::as_array) else {
            continue;
        };
        for item in arr {
            let ty = item
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            if ty != "wireguard" && ty != "awg" {
                continue;
            }
            if let Some(tag) = item
                .get("tag")
                .or_else(|| item.get("id"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                && seen_tags.insert(tag.to_string())
            {
                tags.push(tag.to_string());
            }
            if let Some(plist) = item.get("peers").and_then(Value::as_array) {
                for peer in plist {
                    let host = peer.get("address").and_then(Value::as_str).unwrap_or("");
                    let port = peer.get("port").and_then(Value::as_u64).unwrap_or(0) as u16;
                    push_peer(host, port, &mut peers, &mut seen_peers);
                }
            }
            let host = item.get("server").and_then(Value::as_str).unwrap_or("");
            let port = item.get("server_port").and_then(Value::as_u64).unwrap_or(0) as u16;
            if port > 0 {
                push_peer(host, port, &mut peers, &mut seen_peers);
            } else if let Some((h, p_str)) = host.rsplit_once(':')
                && let Ok(p) = p_str.parse::<u16>()
            {
                push_peer(
                    h.trim_matches(|c| c == '[' || c == ']'),
                    p,
                    &mut peers,
                    &mut seen_peers,
                );
            }
        }
    }

    (tags, peers)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn build_conntrack_udp_delete_args(host: &str, port: u16) -> Vec<String> {
    let trimmed = host.trim();
    if trimmed.parse::<std::net::IpAddr>().is_ok() {
        vec![
            "-D".to_string(),
            "-p".to_string(),
            "udp".to_string(),
            "--dst".to_string(),
            trimmed.to_string(),
            "--dport".to_string(),
            port.to_string(),
        ]
    } else {
        vec![
            "-D".to_string(),
            "-p".to_string(),
            "udp".to_string(),
            "--dport".to_string(),
            port.to_string(),
        ]
    }
}

fn flush_stale_wg_udp_conntrack(cfg_path: &Path) -> usize {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = cfg_path;
        0
    }
    #[cfg(target_os = "linux")]
    {
        let Ok(raw) = std::fs::read_to_string(cfg_path) else {
            return 0;
        };
        let Some(cfg) = crate::yaml_codec::parse_json_or_yaml(&raw) else {
            return 0;
        };
        let (_, peers) = collect_wg_endpoints_from_config_json(&cfg);
        if peers.is_empty() {
            return 0;
        }
        let mut flushed = 0usize;
        for (host, port) in peers.into_iter().take(16) {
            let args = build_conntrack_udp_delete_args(&host, port);
            if let Ok(out) = std::process::Command::new("conntrack").args(&args).output()
                && out.status.success()
            {
                flushed += 1;
            }
        }
        flushed
    }
}

async fn rebind_wg_endpoints_after_core_upgrade(core: &Arc<CoreManager>, tags: &[String]) {
    if tags.is_empty() {
        return;
    }
    let mut clash_ready = false;
    for _ in 0..20 {
        if core.clash_request("GET", "/version", None).await.is_ok() {
            clash_ready = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    }
    if !clash_ready {
        return;
    }
    let _ = core.flush_core_dns("all").await;
    for tag in tags.iter().take(32) {
        let _ = core.reset_core_outbound(tag, true, None).await;
    }
}
