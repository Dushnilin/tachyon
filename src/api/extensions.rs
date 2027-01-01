//! Browser userscript hosting, install-ticket issuance, and batch domain routing helpers.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, OnceLock};

use serde_json::Value;

use crate::crypto_gen;
use crate::store::{RouterStoreData, unix_now_secs};

const USERSCRIPT_TEMPLATE: &str = include_str!("../../assets/tachyon-helper.user.js");
const USERSCRIPT_REV: &str = "6";
pub(super) const USERSCRIPT_TICKET_TTL_SECS: i64 = 300;
const MAX_ACTIVE_TICKETS: usize = 16;
const MAX_BATCH_DOMAINS: usize = 64;

fn ticket_store() -> &'static Mutex<HashMap<String, i64>> {
    static STORE: OnceLock<Mutex<HashMap<String, i64>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn issue_userscript_ticket() -> String {
    let now = unix_now_secs();
    let ticket = crypto_gen::generate_hex(24);
    let mut map = ticket_store().lock().unwrap_or_else(|e| e.into_inner());
    map.retain(|_, &mut exp| exp > now);
    while map.len() >= MAX_ACTIVE_TICKETS {
        if let Some(oldest_key) = map
            .iter()
            .min_by_key(|(_, exp)| **exp)
            .map(|(k, _)| k.clone())
        {
            map.remove(&oldest_key);
        } else {
            break;
        }
    }
    map.insert(ticket.clone(), now + USERSCRIPT_TICKET_TTL_SECS);
    ticket
}

pub(super) fn validate_userscript_ticket(ticket: &str) -> bool {
    let t = ticket.trim();
    if t.is_empty() || t.len() > 128 || !t.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    let now = unix_now_secs();
    let mut map = ticket_store().lock().unwrap_or_else(|e| e.into_inner());
    map.retain(|_, &mut exp| exp > now);
    map.keys()
        .any(|stored| crypto_gen::constant_time_eq(stored, t))
}

fn extract_origin_host(clean_origin: &str) -> String {
    let without_scheme = clean_origin
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(clean_origin);
    let authority = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .trim();
    if authority.is_empty() {
        return String::new();
    }
    if let Some(rest) = authority.strip_prefix('[') {
        return rest
            .split_once(']')
            .map(|(ip, _)| ip.to_string())
            .unwrap_or_default();
    }
    authority
        .split_once(':')
        .map(|(h, _)| h)
        .unwrap_or(authority)
        .trim()
        .to_string()
}

pub(super) fn render_userscript_js(origin: &str, embedded_token: Option<&str>) -> String {
    let clean_origin = origin.trim().trim_end_matches('/');
    let connect_host = extract_origin_host(clean_origin);
    let connect_line = if connect_host.is_empty() {
        String::new()
    } else {
        format!("// @connect      {connect_host}\n")
    };
    let update_url = if clean_origin.is_empty() {
        String::new()
    } else {
        format!("{clean_origin}/api/extensions/tachyon-helper.user.js")
    };
    let default_url_json =
        serde_json::to_string(clean_origin).unwrap_or_else(|_| "\"\"".to_string());
    let default_token_json =
        serde_json::to_string(embedded_token.unwrap_or("")).unwrap_or_else(|_| "\"\"".to_string());

    let version = format!("{}.{USERSCRIPT_REV}", env!("CARGO_PKG_VERSION"));
    USERSCRIPT_TEMPLATE
        .replace("__TACHYON_VERSION__", &version)
        .replace("__TACHYON_UPDATE_URL__", &update_url)
        .replace("__TACHYON_CONNECT_LINE__\n", &connect_line)
        .replace("__TACHYON_CONNECT_LINE__", &connect_line)
        .replace("__TACHYON_DEFAULT_URL_JSON__", &default_url_json)
        .replace("__TACHYON_DEFAULT_TOKEN_JSON__", &default_token_json)
}

pub(super) fn normalize_domain_token(raw: &str) -> Option<String> {
    let trimmed = raw.split('#').next().unwrap_or("").trim();
    if trimmed.is_empty() {
        return None;
    }
    let no_scheme = trimmed
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(trimmed);
    let authority = no_scheme.split(['/', '?', '#']).next().unwrap_or(no_scheme);
    if authority.starts_with('[') {
        return None;
    }
    let host = authority
        .split(':')
        .next()
        .unwrap_or(authority)
        .trim()
        .to_ascii_lowercase();
    let cleaned = host
        .trim_start_matches("*.")
        .trim_start_matches('.')
        .trim_end_matches('.');
    if cleaned.is_empty() || cleaned.len() > 253 || !cleaned.contains('.') {
        return None;
    }
    if cleaned.parse::<std::net::IpAddr>().is_ok() {
        return None;
    }
    if !cleaned
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.')
    {
        return None;
    }
    if cleaned
        .split('.')
        .any(|lbl| lbl.is_empty() || lbl.len() > 63 || lbl.starts_with('-') || lbl.ends_with('-'))
    {
        return None;
    }
    Some(cleaned.to_string())
}

pub(super) fn normalize_batch_domains(raw: &[Value]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for v in raw {
        let Some(s) = v.as_str() else {
            continue;
        };
        if let Some(norm) = normalize_domain_token(s)
            && seen.insert(norm.clone())
        {
            out.push(norm);
            if out.len() >= MAX_BATCH_DOMAINS {
                break;
            }
        }
    }
    out
}

pub(super) fn apply_route_domains_batch(
    candidate: &mut RouterStoreData,
    action: &str,
    section_id: &str,
    domains: &[String],
) -> Result<usize, String> {
    if domains.is_empty() {
        return Err("domains list is empty".to_string());
    }
    let act = action.trim().to_ascii_lowercase();
    let sid = section_id.trim();
    let mut changed = 0usize;

    match act.as_str() {
        "add" => {
            if sid.is_empty() {
                return Err("section_id is required for add".to_string());
            }
            let Some(sec) = candidate.sections.iter_mut().find(|s| s.id == sid) else {
                return Err(format!("section '{sid}' not found"));
            };
            let first_cond_ref = sec.condition_refs.first().cloned();
            for dom in domains {
                let prev_excl = sec.exclude_domains.len();
                sec.exclude_domains
                    .retain(|d| !d.trim().eq_ignore_ascii_case(dom));
                if sec.exclude_domains.len() != prev_excl {
                    changed += 1;
                }
                if !sec
                    .domains
                    .iter()
                    .chain(sec.user_domains.iter())
                    .any(|d| d.trim().eq_ignore_ascii_case(dom))
                {
                    sec.user_domains.push(dom.clone());
                    changed += 1;
                }
            }
            if let Some(cref) = first_cond_ref
                && let Some(cond) = candidate.conditions.iter_mut().find(|c| c.id == cref)
                && !cond.is_composite()
            {
                for dom in domains {
                    if !cond
                        .domains
                        .iter()
                        .chain(cond.user_domains.iter())
                        .any(|d| d.trim().eq_ignore_ascii_case(dom))
                    {
                        cond.user_domains.push(dom.clone());
                        changed += 1;
                    }
                }
            }
        }
        "remove" => {
            let mut cond_ids = HashSet::new();
            for sec in &mut candidate.sections {
                if !sid.is_empty() && sec.id != sid {
                    continue;
                }
                for dom in domains {
                    let b1 = sec.user_domains.len();
                    sec.user_domains
                        .retain(|d| !d.trim().eq_ignore_ascii_case(dom));
                    changed += b1 - sec.user_domains.len();
                    let b2 = sec.domains.len();
                    sec.domains.retain(|d| !d.trim().eq_ignore_ascii_case(dom));
                    changed += b2 - sec.domains.len();
                }
                for cref in &sec.condition_refs {
                    cond_ids.insert(cref.clone());
                }
            }
            for cond in &mut candidate.conditions {
                if cond.is_composite() || !cond_ids.contains(&cond.id) {
                    continue;
                }
                for dom in domains {
                    let b1 = cond.user_domains.len();
                    cond.user_domains
                        .retain(|d| !d.trim().eq_ignore_ascii_case(dom));
                    changed += b1 - cond.user_domains.len();
                    let b2 = cond.domains.len();
                    cond.domains.retain(|d| !d.trim().eq_ignore_ascii_case(dom));
                    changed += b2 - cond.domains.len();
                }
            }
        }
        "exclude" => {
            for sec in &mut candidate.sections {
                let target_match = if !sid.is_empty() {
                    sec.id == sid
                } else {
                    sec.enabled
                        && !matches!(
                            sec.action.trim().to_ascii_lowercase().as_str(),
                            "direct" | "bypass" | "block" | "reject" | "dns" | "hosts"
                        )
                };
                if !target_match {
                    continue;
                }
                for dom in domains {
                    if !sec
                        .exclude_domains
                        .iter()
                        .any(|d| d.trim().eq_ignore_ascii_case(dom))
                    {
                        sec.exclude_domains.push(dom.clone());
                        changed += 1;
                    }
                }
            }
        }
        "unexclude" => {
            for sec in &mut candidate.sections {
                if !sid.is_empty() && sec.id != sid {
                    continue;
                }
                for dom in domains {
                    let before = sec.exclude_domains.len();
                    sec.exclude_domains
                        .retain(|d| !d.trim().eq_ignore_ascii_case(dom));
                    changed += before - sec.exclude_domains.len();
                }
            }
        }
        "block_exclude" => {
            for dom in domains {
                for sec in &mut candidate.sections {
                    if sec.enabled
                        && matches!(sec.action.as_str(), "block" | "reject")
                        && !sec
                            .exclude_domains
                            .iter()
                            .any(|d| d.trim().eq_ignore_ascii_case(dom))
                    {
                        sec.exclude_domains.push(dom.clone());
                        changed += 1;
                    }
                }
                let allow_rule = format!("@@||{dom}^$important");
                if !candidate
                    .settings
                    .static_hosts
                    .iter()
                    .any(|l| l.trim().eq_ignore_ascii_case(&allow_rule))
                {
                    candidate.settings.static_hosts.push(allow_rule);
                    candidate.settings.hosts_enabled = true;
                    changed += 1;
                }
            }
        }
        _ => return Err(format!("unsupported action '{action}'")),
    }

    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::RoutingSection;
    use serde_json::json;

    #[test]
    fn ticket_lifecycle_and_userscript_rendering() {
        let ticket = issue_userscript_ticket();
        assert!(validate_userscript_ticket(&ticket));
        assert!(!validate_userscript_ticket("deadbeef"));
        assert!(!validate_userscript_ticket("../etc/passwd"));

        let public_js = render_userscript_js("http://192.168.1.1:1680", None);
        assert!(public_js.contains("@name         Tachyon Router Helper"));
        assert!(
            public_js.contains("http://192.168.1.1:1680/api/extensions/tachyon-helper.user.js")
        );
        assert!(public_js.contains("const DEFAULT_API_TOKEN = \"\";"));
        assert!(public_js.contains("tachyon_fab_hotkey"));
        assert!(public_js.contains("Ctrl+Alt+KeyH"));
        assert!(public_js.contains("el.style.cssText = String(v);"));
        assert!(public_js.contains("shadow.adoptedStyleSheets = [sheet];"));
        assert!(public_js.contains(&format!("@version      {}.6", env!("CARGO_PKG_VERSION"))));

        let install_js = render_userscript_js("http://192.168.1.1:1680", Some("tok\"123\\abc"));
        assert!(install_js.contains("\"tok\\\"123\\\\abc\""));
    }

    #[test]
    fn normalize_and_apply_route_domains_batch_all_actions() {
        let raw = vec![
            json!("https://Sub.Example.COM:8443/path?a=1"),
            json!("*.example.org."),
            json!("192.168.1.1"),
            json!("example.com"),
            json!("sub.example.com"),
        ];
        let domains = normalize_batch_domains(&raw);
        assert_eq!(
            domains,
            vec!["sub.example.com", "example.org", "example.com"]
        );

        let mut store = RouterStoreData::default();
        store.sections.push(RoutingSection {
            id: "main".to_string(),
            enabled: true,
            action: "proxy".to_string(),
            ..Default::default()
        });
        store.sections.push(RoutingSection {
            id: "block".to_string(),
            enabled: true,
            action: "block".to_string(),
            ..Default::default()
        });

        let c1 = apply_route_domains_batch(&mut store, "add", "main", &["example.com".into()])
            .expect("add");
        assert_eq!(c1, 1);
        let c_dup = apply_route_domains_batch(&mut store, "add", "main", &["example.com".into()])
            .expect("dup add");
        assert_eq!(c_dup, 0);

        let c_exc =
            apply_route_domains_batch(&mut store, "exclude", "main", &["skip.example".into()])
                .expect("exclude");
        assert_eq!(c_exc, 1);
        let c_unexc =
            apply_route_domains_batch(&mut store, "unexclude", "main", &["skip.example".into()])
                .expect("unexclude");
        assert_eq!(c_unexc, 1);

        let c_blk =
            apply_route_domains_batch(&mut store, "block_exclude", "", &["ads.example".into()])
                .expect("block_exclude");
        assert_eq!(c_blk, 2);
        assert!(store.settings.hosts_enabled);
        assert!(
            store
                .settings
                .static_hosts
                .contains(&"@@||ads.example^$important".to_string())
        );

        let c_rm = apply_route_domains_batch(&mut store, "remove", "main", &["example.com".into()])
            .expect("remove");
        assert_eq!(c_rm, 1);
        assert!(store.sections[0].user_domains.is_empty());
    }
}
