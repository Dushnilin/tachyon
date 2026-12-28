//! Per-uplink route selection cache and staging candidate verification.
//!
//! Remembers which outbound node performed best for a given upstream link
//! (`{iface}|{gateway}`) so failover between WAN/LTE links or router reboots
//! can verify and restore the best route in staging before switching traffic.

use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const MAX_UPLINKS: usize = 16;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CachedRouteEntry {
    pub node_tag: String,
    pub rtt_ms: u32,
    pub updated_at: i64,
    pub verified_count: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UplinkEntry {
    pub uplink_key: String,
    pub updated_at: i64,
    pub selectors: HashMap<String, CachedRouteEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct UplinkRouteCache {
    pub version: u32,
    pub uplinks: HashMap<String, UplinkEntry>,
}

impl Default for UplinkRouteCache {
    fn default() -> Self {
        Self {
            version: 1,
            uplinks: HashMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StagingDecision {
    pub target_node: String,
    pub rtt_ms: u32,
    pub from_cache: bool,
    pub reason: String,
}

pub fn default_cache_path() -> PathBuf {
    crate::platform::paths()
        .data_dir
        .join("uplink_route_cache.json")
}

pub fn cache_path_for_state(state: &crate::store::AppState) -> PathBuf {
    match state.path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join("uplink_route_cache.json"),
        _ => default_cache_path(),
    }
}

/// Parse `/proc/net/route` and return `"{iface}|{gateway_ipv4}"` for the active
/// default route with the lowest metric.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn parse_uplink_key_from_proc_route(content: &str) -> Option<String> {
    let mut best: Option<(u32, String)> = None;
    for line in content.lines().skip(1) {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 8 {
            continue;
        }
        let iface = cols[0].trim();
        let dest = cols[1].trim();
        let gw_hex = cols[2].trim();
        let flags_hex = cols[3].trim();
        let metric = cols[6].trim().parse::<u32>().unwrap_or(u32::MAX);

        if iface.is_empty() || dest != "00000000" {
            continue;
        }
        let Ok(flags) = u32::from_str_radix(flags_hex, 16) else {
            continue;
        };
        // RTF_UP = 0x1
        if (flags & 0x1) == 0 {
            continue;
        }
        let Ok(gw_raw) = u32::from_str_radix(gw_hex, 16) else {
            continue;
        };
        let gw_ip = Ipv4Addr::from(gw_raw.to_ne_bytes());
        let key = format!("{iface}|{gw_ip}");
        match &best {
            Some((best_metric, _)) if metric >= *best_metric => {}
            _ => best = Some((metric, key)),
        }
    }
    best.map(|(_, k)| k)
}

#[cfg(target_os = "linux")]
pub fn detect_current_uplink_key() -> Option<String> {
    let raw = std::fs::read_to_string("/proc/net/route").ok()?;
    parse_uplink_key_from_proc_route(&raw)
}

#[cfg(not(target_os = "linux"))]
pub fn detect_current_uplink_key() -> Option<String> {
    None
}

pub fn load_uplink_cache(path: &Path) -> UplinkRouteCache {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return UplinkRouteCache::default();
    };
    crate::store::from_json_str_via_value::<UplinkRouteCache>(&raw).unwrap_or_default()
}

fn trim_uplinks_lru(cache: &mut UplinkRouteCache) {
    if cache.uplinks.len() <= MAX_UPLINKS {
        return;
    }
    let mut order: Vec<(i64, String)> = cache
        .uplinks
        .iter()
        .map(|(k, v)| (v.updated_at, k.clone()))
        .collect();
    order.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let to_remove = cache.uplinks.len().saturating_sub(MAX_UPLINKS);
    for (_, key) in order.into_iter().take(to_remove) {
        cache.uplinks.remove(&key);
    }
}

pub fn save_uplink_cache(path: &Path, cache: &mut UplinkRouteCache) -> anyhow::Result<bool> {
    if cache.version == 0 {
        cache.version = 1;
    }
    trim_uplinks_lru(cache);
    crate::crypto_gen::write_json_if_changed(path, cache)
}

pub fn record_winner(
    cache: &mut UplinkRouteCache,
    uplink_key: &str,
    selector: &str,
    node_tag: &str,
    rtt_ms: u32,
    now: i64,
) {
    let uplink_clean = uplink_key.trim();
    let sel_clean = selector.trim();
    let node_clean = node_tag.trim();
    if uplink_clean.is_empty() || sel_clean.is_empty() || node_clean.is_empty() {
        return;
    }

    let uplink_entry = cache
        .uplinks
        .entry(uplink_clean.to_string())
        .or_insert_with(|| UplinkEntry {
            uplink_key: uplink_clean.to_string(),
            updated_at: now,
            selectors: HashMap::new(),
        });
    uplink_entry.updated_at = now;

    match uplink_entry.selectors.get_mut(sel_clean) {
        Some(existing) if existing.node_tag == node_clean => {
            if rtt_ms > 0 {
                existing.rtt_ms = rtt_ms;
            }
            existing.updated_at = now;
            existing.verified_count = existing.verified_count.saturating_add(1);
        }
        _ => {
            uplink_entry.selectors.insert(
                sel_clean.to_string(),
                CachedRouteEntry {
                    node_tag: node_clean.to_string(),
                    rtt_ms,
                    updated_at: now,
                    verified_count: 1,
                },
            );
        }
    }

    trim_uplinks_lru(cache);
}

fn is_uplink_switch_reason(reason: &str) -> bool {
    let lc = reason.trim().to_ascii_lowercase();
    lc.contains("wan_failover")
        || lc.contains("wan_change")
        || lc.contains("uplink")
        || lc.contains("ifup")
        || lc.contains("manual")
}

/// Choose a verified winning candidate from staging probe results.
/// Returns `None` when no switch is needed or when all candidates failed probing.
pub fn pick_staging_winner(
    current_node: Option<&str>,
    cached_node: Option<&str>,
    probe_rtts: &HashMap<String, u32>,
    reason: &str,
) -> Option<StagingDecision> {
    if probe_rtts.is_empty() {
        return None;
    }

    let current_clean = current_node.map(str::trim).filter(|s| !s.is_empty());
    let cached_clean = cached_node.map(str::trim).filter(|s| !s.is_empty());
    let current_alive = current_clean.is_some_and(|c| probe_rtts.get(c).is_some_and(|&ms| ms > 0));
    let uplink_changed = is_uplink_switch_reason(reason);

    if let Some(cached) = cached_clean
        && let Some(&cached_ms) = probe_rtts.get(cached)
        && cached_ms > 0
    {
        if current_clean == Some(cached) {
            return None;
        }
        if uplink_changed || !current_alive {
            return Some(StagingDecision {
                target_node: cached.to_string(),
                rtt_ms: cached_ms,
                from_cache: true,
                reason: if !current_alive {
                    "cached_recovery".to_string()
                } else {
                    "cached_uplink_preference".to_string()
                },
            });
        }
    }

    if !current_alive {
        let best = probe_rtts
            .iter()
            .filter(|(_, ms)| **ms > 0)
            .min_by(|(a_tag, a_ms), (b_tag, b_ms)| a_ms.cmp(b_ms).then_with(|| a_tag.cmp(b_tag)));
        if let Some((tag, ms)) = best {
            return Some(StagingDecision {
                target_node: tag.clone(),
                rtt_ms: *ms,
                from_cache: false,
                reason: "staging_lowest_rtt".to_string(),
            });
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_uplink_key_from_proc_route_picks_lowest_metric() {
        let sample = "\
Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT
eth0\t00000000\t0101A8C0\t0003\t0\t0\t200\t00000000\t0\t0\t0
wwan0\t00000000\t01000A0A\t0003\t0\t0\t50\t00000000\t0\t0\t0
br-lan\t0001A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0
eth1\t00000000\t0201A8C0\t0002\t0\t0\t10\t00000000\t0\t0\t0
";
        let expected_gw = Ipv4Addr::from(0x01000A0Au32.to_ne_bytes());
        assert_eq!(
            parse_uplink_key_from_proc_route(sample).as_deref(),
            Some(format!("wwan0|{expected_gw}").as_str())
        );
    }

    #[test]
    fn test_uplink_cache_lru_eviction_and_write_if_changed() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_uplink_cache_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).expect("mkdir");
        let path = dir.join("uplink_route_cache.json");

        let mut cache = UplinkRouteCache::default();
        for i in 0..=MAX_UPLINKS {
            record_winner(
                &mut cache,
                &format!("wan{i}|10.0.0.1"),
                "sel-main",
                &format!("node-{i}"),
                40 + i as u32,
                1000 + i as i64,
            );
        }
        assert_eq!(cache.uplinks.len(), MAX_UPLINKS);
        assert!(
            !cache.uplinks.contains_key("wan0|10.0.0.1"),
            "oldest uplink entry must be evicted"
        );
        assert!(
            cache
                .uplinks
                .contains_key(&format!("wan{MAX_UPLINKS}|10.0.0.1"))
        );

        let wrote_first = save_uplink_cache(&path, &mut cache).expect("save first");
        assert!(wrote_first);
        let wrote_second = save_uplink_cache(&path, &mut cache).expect("save identical");
        assert!(!wrote_second, "identical JSON must not rewrite flash");

        let loaded = load_uplink_cache(&path);
        assert_eq!(loaded, cache);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_pick_staging_winner_uses_verified_cache_on_uplink_change() {
        let mut rtts = HashMap::new();
        rtts.insert("node-a".to_string(), 140);
        rtts.insert("node-b".to_string(), 85);

        let dec = pick_staging_winner(Some("node-a"), Some("node-b"), &rtts, "wan_failover")
            .expect("must switch to verified cached node on uplink change");
        assert_eq!(dec.target_node, "node-b");
        assert_eq!(dec.rtt_ms, 85);
        assert!(dec.from_cache);
    }

    #[test]
    fn test_pick_staging_winner_falls_back_when_cached_dead() {
        let mut rtts = HashMap::new();
        rtts.insert("node-c".to_string(), 62);
        rtts.insert("node-d".to_string(), 115);

        let dec = pick_staging_winner(Some("node-a"), Some("node-b"), &rtts, "wan_failover")
            .expect("must pick fastest alive candidate when cached and current are dead");
        assert_eq!(dec.target_node, "node-c");
        assert_eq!(dec.rtt_ms, 62);
        assert!(!dec.from_cache);
    }

    #[test]
    fn test_pick_staging_winner_keeps_current_when_all_probes_fail() {
        let rtts = HashMap::new();
        assert!(
            pick_staging_winner(Some("node-a"), Some("node-b"), &rtts, "wan_failover").is_none(),
            "must never switch when all staging probes fail"
        );
    }

    #[test]
    fn test_pick_staging_winner_no_churn_when_current_healthy_same_uplink() {
        let mut rtts = HashMap::new();
        rtts.insert("node-a".to_string(), 95);
        rtts.insert("node-b".to_string(), 80);

        assert!(
            pick_staging_winner(Some("node-a"), Some("node-b"), &rtts, "periodic").is_none(),
            "must not churn healthy current route on same uplink"
        );
        assert!(
            pick_staging_winner(Some("node-b"), Some("node-b"), &rtts, "wan_failover").is_none(),
            "must return None if already on cached winner"
        );
    }
}
