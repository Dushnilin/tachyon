//! Typed configuration patches with strict whitelist validation, dry-run diff preview,
//! post-apply verification, and automatic rollback on failure or regression.

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::core_mgr::CoreManager;
use crate::diagnostics::{self, DryRunChange, DryRunPreview, VerifiedFixResult};
use crate::store::{AppState, RouterStoreData};
use crate::transaction;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum TypedConfigPatch {
    SetSectionFallback {
        section_id: String,
        fallback_outbound: String,
    },
    SetSectionFakeip {
        section_id: String,
        disable_fakeip: bool,
    },
    SetSectionOutbound {
        section_id: String,
        outbound_tag: String,
    },
    SelectBalancerNode {
        balancer_id: String,
        node_tag: String,
    },
    SetDnsServers {
        #[serde(default)]
        dns_type: Option<String>,
        servers: Vec<String>,
    },
    SetBootstrapDns {
        servers: Vec<String>,
    },
    SetDesyncOption {
        source_id: String,
        key: String,
        value: String,
    },
}

const VALID_DNS_TYPES: &[&str] = &[
    "doh", "dot", "doq", "udp", "tcp", "https", "tls", "quic", "h3", "auto", "system",
];

const VALID_DESYNC_PRESETS: &[&str] = &[
    "",
    "adaptive",
    "auto",
    "tls_split",
    "multisplit",
    "disorder",
    "fake_split",
    "custom",
    "balanced",
    "aggressive",
    "safe",
];

const VALID_DESYNC_MODES: &[&str] = &[
    "",
    "none",
    "split",
    "multisplit",
    "disorder",
    "multidisorder",
    "fake",
    "fakedsplit",
    "fakeddisorder",
    "hostfakesplit",
    "tlsrec",
    "adaptive",
    "auto",
];

const VALID_DESYNC_FOOLING_TOKENS: &[&str] = &[
    "none",
    "md5sig",
    "badsum",
    "badseq",
    "datanoack",
    "ts",
    "hopbyhop",
    "destopt",
    "fakedsplit",
];

fn is_safe_token(raw: &str, max_len: usize) -> bool {
    let t = raw.trim();
    !t.is_empty() && t.len() <= max_len && !t.chars().any(|c| c.is_whitespace() || c.is_control())
}

pub(crate) fn is_valid_host_or_domain(raw: &str) -> bool {
    let t = raw.trim().trim_end_matches('.');
    if t.is_empty() || t.len() > 253 {
        return false;
    }
    if t.chars().any(|c| {
        c.is_whitespace() || c.is_control() || matches!(c, '/' | '\\' | '?' | '#' | '@' | ';' | ',')
    }) {
        return false;
    }
    if t.parse::<IpAddr>().is_ok() {
        return true;
    }
    if t.contains(':') {
        return false;
    }
    t.split('.').all(|lbl| {
        !lbl.is_empty()
            && lbl.len() <= 63
            && !lbl.starts_with('-')
            && !lbl.ends_with('-')
            && lbl
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

fn is_valid_dns_server_entry(raw: &str) -> bool {
    let t = raw.trim();
    if t.is_empty()
        || t.len() > 256
        || t.chars().any(|c| {
            c.is_whitespace()
                || c.is_control()
                || matches!(c, '@' | ';' | '\'' | '"' | '\\' | '<' | '>' | '{' | '}')
        })
    {
        return false;
    }
    if t.parse::<IpAddr>().is_ok() || t.parse::<SocketAddr>().is_ok() {
        return true;
    }
    let lower = t.to_ascii_lowercase();
    for prefix in [
        "https://", "tls://", "quic://", "tcp://", "udp://", "sdns://", "h3://",
    ] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            return !rest.is_empty()
                && !rest.starts_with('/')
                && !rest.starts_with('-')
                && (prefix == "sdns://" || rest.contains('.') || rest.contains(':'));
        }
    }
    if let Some((host, port_str)) = t.rsplit_once(':')
        && let Ok(port) = port_str.parse::<u16>()
        && port > 0
    {
        return is_valid_host_or_domain(host);
    }
    false
}

fn parse_strict_bool(raw: &str) -> anyhow::Result<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        other => anyhow::bail!("Ожидалось булево значение (true/false), получено '{other}'"),
    }
}

fn validate_and_parse_u8(key: &str, raw: &str, max: u8) -> anyhow::Result<u8> {
    let val: u8 = raw
        .trim()
        .parse()
        .map_err(|_| anyhow::anyhow!("Некорректное числовое значение для '{key}': '{raw}'"))?;
    anyhow::ensure!(
        val <= max,
        "Значение '{key}' ({val}) превышает допустимый максимум {max}"
    );
    Ok(val)
}

fn validate_and_parse_u16(key: &str, raw: &str, max: u16) -> anyhow::Result<u16> {
    let val: u16 = raw
        .trim()
        .parse()
        .map_err(|_| anyhow::anyhow!("Некорректное числовое значение для '{key}': '{raw}'"))?;
    anyhow::ensure!(
        val <= max,
        "Значение '{key}' ({val}) превышает допустимый максимум {max}"
    );
    Ok(val)
}

pub fn typed_patch_fix_id(patch: &TypedConfigPatch) -> String {
    match patch {
        TypedConfigPatch::SetSectionFallback { section_id, .. } => {
            format!("patch:set_section_fallback:{}", section_id.trim())
        }
        TypedConfigPatch::SetSectionFakeip { section_id, .. } => {
            format!("patch:set_section_fakeip:{}", section_id.trim())
        }
        TypedConfigPatch::SetSectionOutbound { section_id, .. } => {
            format!("patch:set_section_outbound:{}", section_id.trim())
        }
        TypedConfigPatch::SelectBalancerNode { balancer_id, .. } => {
            format!("patch:select_balancer_node:{}", balancer_id.trim())
        }
        TypedConfigPatch::SetDnsServers { .. } => "patch:set_dns_servers".to_string(),
        TypedConfigPatch::SetBootstrapDns { .. } => "patch:set_bootstrap_dns".to_string(),
        TypedConfigPatch::SetDesyncOption { source_id, key, .. } => {
            format!(
                "patch:set_desync_option:{}:{}",
                source_id.trim(),
                key.trim()
            )
        }
    }
}

pub fn typed_patch_label(patch: &TypedConfigPatch) -> String {
    match patch {
        TypedConfigPatch::SetSectionFallback {
            section_id,
            fallback_outbound,
        } => {
            if fallback_outbound.trim().is_empty()
                || fallback_outbound.eq_ignore_ascii_case("none")
                || fallback_outbound.eq_ignore_ascii_case("off")
            {
                format!("Отключить fallback у секции «{section_id}»")
            } else {
                format!("Fallback секции «{section_id}» -> «{fallback_outbound}»")
            }
        }
        TypedConfigPatch::SetSectionFakeip {
            section_id,
            disable_fakeip,
        } => {
            if *disable_fakeip {
                format!("Отключить FakeIP для секции «{section_id}»")
            } else {
                format!("Включить FakeIP для секции «{section_id}»")
            }
        }
        TypedConfigPatch::SetSectionOutbound {
            section_id,
            outbound_tag,
        } => format!("Назначить outbound «{outbound_tag}» секции «{section_id}»"),
        TypedConfigPatch::SelectBalancerNode {
            balancer_id,
            node_tag,
        } => format!("Переключить «{balancer_id}» на «{node_tag}»"),
        TypedConfigPatch::SetDnsServers { dns_type, servers } => {
            let kind = dns_type.as_deref().unwrap_or("current");
            format!("Обновить DNS ({kind}): {}", servers.join(", "))
        }
        TypedConfigPatch::SetBootstrapDns { servers } => {
            format!("Обновить Bootstrap DNS: {}", servers.join(", "))
        }
        TypedConfigPatch::SetDesyncOption {
            source_id,
            key,
            value,
        } => format!("Desync «{source_id}»: {key} = {value}"),
    }
}

#[cfg_attr(not(feature = "ai-doctor"), allow(dead_code))]
pub fn typed_patch_schema_summary() -> &'static str {
    "Опционально вместо fix_id можно передать объект \"patch\" с одной из операций:\n\
- {\"op\":\"set_section_fallback\",\"section_id\":\"<id>\",\"fallback_outbound\":\"<direct|block|reject|section_id|balancer_id|source_id|none>\"}\n\
- {\"op\":\"set_section_fakeip\",\"section_id\":\"<id>\",\"disable_fakeip\":true|false}\n\
- {\"op\":\"set_section_outbound\",\"section_id\":\"<id>\",\"outbound_tag\":\"<direct|block|reject|balancer_id|group_id|source_id>\"}\n\
- {\"op\":\"select_balancer_node\",\"balancer_id\":\"<balancer_id|sel-section_id>\",\"node_tag\":\"<tag>\"}\n\
- {\"op\":\"set_dns_servers\",\"dns_type\":\"doh|dot|doq|udp|tcp|auto\",\"servers\":[\"...\"]}\n\
- {\"op\":\"set_bootstrap_dns\",\"servers\":[\"77.88.8.8\",\"1.1.1.1\"]}\n\
- {\"op\":\"set_desync_option\",\"source_id\":\"<id>\",\"key\":\"<desync_preset|desync_auto_tune|desync_mode|desync_fooling|desync_split_pos|desync_ttl|desync_fake_sni|desync_repeats|desync_split_delay_ms|desync_tlsrec_first|desync_seqovl|desync_syndata|desync_wsize|desync_ipfrag|desync_quic_fake|desync_udplen|desync_udp_repeats|desync_udp_fake_ttl|desync_host_fake|desync_wscale>\",\"value\":\"<val>\"}"
}

pub fn validate_typed_patch(
    store: &RouterStoreData,
    patch: &TypedConfigPatch,
) -> anyhow::Result<()> {
    match patch {
        TypedConfigPatch::SetSectionFallback {
            section_id,
            fallback_outbound,
        } => {
            let sid = section_id.trim();
            anyhow::ensure!(
                store.sections.iter().any(|s| s.id == sid),
                "Секция '{sid}' не найдена"
            );
            let fb = fallback_outbound.trim();
            if fb.is_empty() || fb.eq_ignore_ascii_case("none") || fb.eq_ignore_ascii_case("off") {
                return Ok(());
            }
            let valid_builtin = matches!(
                fb.to_ascii_lowercase().as_str(),
                "direct" | "block" | "reject"
            );
            let valid_section = store.sections.iter().any(|s| s.id == fb && s.id != sid);
            let valid_balancer = store.balancers.iter().any(|b| b.id == fb);
            let valid_source = store.outbound_sources.iter().any(|s| s.id == fb);
            anyhow::ensure!(
                valid_builtin || valid_section || valid_balancer || valid_source,
                "Целевой fallback '{fb}' не найден среди секций, балансировщиков, источников или direct/block/reject"
            );
            Ok(())
        }
        TypedConfigPatch::SetSectionFakeip { section_id, .. } => {
            let sid = section_id.trim();
            anyhow::ensure!(
                store.sections.iter().any(|s| s.id == sid),
                "Секция '{sid}' не найдена"
            );
            Ok(())
        }
        TypedConfigPatch::SetSectionOutbound {
            section_id,
            outbound_tag,
        } => {
            let sid = section_id.trim();
            anyhow::ensure!(
                store.sections.iter().any(|s| s.id == sid),
                "Секция '{sid}' не найдена"
            );
            let tag = outbound_tag.trim();
            anyhow::ensure!(!tag.is_empty(), "Пустой outbound_tag");
            let lc = tag.to_ascii_lowercase();
            let valid_builtin = matches!(lc.as_str(), "direct" | "block" | "reject");
            let bal_id = tag.strip_prefix("bal:").unwrap_or(tag);
            let valid_balancer = store.balancers.iter().any(|b| b.id == bal_id);
            let valid_group = store.outbound_groups.iter().any(|g| g.id == tag);
            let valid_source = store
                .outbound_sources
                .iter()
                .any(|s| s.id == tag && !matches!(s.source_type.as_str(), "dns" | "hosts"));
            anyhow::ensure!(
                valid_builtin || valid_balancer || valid_group || valid_source,
                "Outbound '{tag}' не найден среди балансировщиков, групп, совместимых источников или direct/block/reject"
            );
            Ok(())
        }
        TypedConfigPatch::SelectBalancerNode {
            balancer_id,
            node_tag,
        } => {
            let bid = balancer_id.trim();
            let is_bal = store.balancers.iter().any(|b| b.id == bid);
            let is_sec_sel = bid
                .strip_prefix("sel-")
                .is_some_and(|sid| store.sections.iter().any(|s| s.id == sid));
            anyhow::ensure!(
                is_bal || is_sec_sel,
                "Балансировщик или селектор '{bid}' не найден"
            );
            anyhow::ensure!(
                is_safe_token(node_tag, 128),
                "Недопустимый node_tag '{node_tag}'"
            );
            Ok(())
        }
        TypedConfigPatch::SetDnsServers { dns_type, servers } => {
            if let Some(dt) = dns_type {
                let lc = dt.trim().to_ascii_lowercase();
                anyhow::ensure!(
                    VALID_DNS_TYPES.contains(&lc.as_str()),
                    "Недопустимый dns_type '{dt}'"
                );
            }
            anyhow::ensure!(
                !servers.is_empty() && servers.len() <= 8,
                "Список DNS-серверов должен содержать от 1 до 8 адресов"
            );
            for srv in servers {
                anyhow::ensure!(
                    is_valid_dns_server_entry(srv),
                    "Недопустимый адрес DNS-сервера '{srv}'"
                );
            }
            Ok(())
        }
        TypedConfigPatch::SetBootstrapDns { servers } => {
            anyhow::ensure!(
                !servers.is_empty() && servers.len() <= 6,
                "Список Bootstrap DNS должен содержать от 1 до 6 статических IP"
            );
            for srv in servers {
                let t = srv.trim();
                anyhow::ensure!(
                    t.parse::<IpAddr>().is_ok() || t.parse::<SocketAddr>().is_ok(),
                    "Bootstrap DNS должен быть статическим IP или ip:port, получено '{srv}'"
                );
            }
            Ok(())
        }
        TypedConfigPatch::SetDesyncOption {
            source_id,
            key,
            value,
        } => {
            let sid = source_id.trim();
            let Some(src) = store.outbound_sources.iter().find(|s| s.id == sid) else {
                anyhow::bail!("Источник '{sid}' не найден");
            };
            anyhow::ensure!(
                matches!(
                    src.source_type.as_str(),
                    "desync" | "zapret" | "zapret2" | "byedpi"
                ),
                "Источник '{sid}' не является источником десинхронизации ({})",
                src.source_type
            );
            let k = key.trim();
            let v = value.trim();
            match k {
                "desync_preset" => {
                    let lc = v.to_ascii_lowercase();
                    anyhow::ensure!(
                        VALID_DESYNC_PRESETS.contains(&lc.as_str()),
                        "Недопустимый desync_preset '{v}'"
                    );
                }
                "desync_mode" => {
                    let lc = v.to_ascii_lowercase();
                    anyhow::ensure!(
                        VALID_DESYNC_MODES.contains(&lc.as_str()),
                        "Недопустимый desync_mode '{v}'"
                    );
                }
                "desync_fooling" => {
                    if !v.is_empty() {
                        for tok in v.split(',').map(str::trim) {
                            let lc = tok.to_ascii_lowercase();
                            anyhow::ensure!(
                                VALID_DESYNC_FOOLING_TOKENS.contains(&lc.as_str()),
                                "Недопустимый токен desync_fooling '{tok}'"
                            );
                        }
                    }
                }
                "desync_split_pos" => {
                    anyhow::ensure!(
                        v.is_empty()
                            || (v.len() <= 64
                                && v.bytes().all(|b| {
                                    b.is_ascii_alphanumeric()
                                        || matches!(b, b',' | b'+' | b'-' | b'_')
                                })),
                        "Недопустимый desync_split_pos '{v}'"
                    );
                }
                "desync_fake_sni" => {
                    anyhow::ensure!(
                        v.is_empty() || (v.len() <= 128 && is_valid_host_or_domain(v)),
                        "Недопустимый desync_fake_sni '{v}'"
                    );
                }
                "desync_auto_tune"
                | "desync_tlsrec_first"
                | "desync_syndata"
                | "desync_ipfrag"
                | "desync_quic_fake"
                | "desync_host_fake" => {
                    parse_strict_bool(v)?;
                }
                "desync_ttl" | "desync_udp_fake_ttl" => {
                    validate_and_parse_u8(k, v, 64)?;
                }
                "desync_repeats" | "desync_udp_repeats" => {
                    validate_and_parse_u8(k, v, 16)?;
                }
                "desync_split_delay_ms" => {
                    validate_and_parse_u16(k, v, 500)?;
                }
                "desync_seqovl" | "desync_udplen" => {
                    validate_and_parse_u16(k, v, 1500)?;
                }
                "desync_wsize" => {
                    validate_and_parse_u16(k, v, u16::MAX)?;
                }
                "desync_wscale" => {
                    if !v.is_empty() && !v.eq_ignore_ascii_case("none") {
                        validate_and_parse_u8(k, v, 14)?;
                    }
                }
                other => {
                    anyhow::bail!(
                        "Поле '{other}' не входит в разрешённый список параметров desync"
                    );
                }
            }
            Ok(())
        }
    }
}

pub fn apply_typed_patch_to_store(
    store: &mut RouterStoreData,
    patch: &TypedConfigPatch,
) -> anyhow::Result<()> {
    validate_typed_patch(store, patch)?;
    match patch {
        TypedConfigPatch::SetSectionFallback {
            section_id,
            fallback_outbound,
        } => {
            let sid = section_id.trim();
            let fb = fallback_outbound.trim();
            if let Some(sec) = store.sections.iter_mut().find(|s| s.id == sid) {
                if fb.is_empty()
                    || fb.eq_ignore_ascii_case("none")
                    || fb.eq_ignore_ascii_case("off")
                {
                    sec.outbound_detour_enabled = false;
                    sec.outbound_detour_section.clear();
                } else {
                    sec.outbound_detour_enabled = true;
                    sec.outbound_detour_section = fb.to_string();
                }
            }
        }
        TypedConfigPatch::SetSectionFakeip {
            section_id,
            disable_fakeip,
        } => {
            let sid = section_id.trim();
            if let Some(sec) = store.sections.iter_mut().find(|s| s.id == sid) {
                sec.disable_fakeip = *disable_fakeip;
            }
        }
        TypedConfigPatch::SetSectionOutbound {
            section_id,
            outbound_tag,
        } => {
            let sid = section_id.trim();
            let tag = outbound_tag.trim();
            let lc = tag.to_ascii_lowercase();
            let bal_id = tag.strip_prefix("bal:").unwrap_or(tag).to_string();
            let is_bal = store.balancers.iter().any(|b| b.id == bal_id);
            let is_grp = store.outbound_groups.iter().any(|g| g.id == tag);
            let src_type = store
                .outbound_sources
                .iter()
                .find(|s| s.id == tag)
                .map(|s| s.source_type.clone());
            if let Some(sec) = store.sections.iter_mut().find(|s| s.id == sid) {
                if matches!(lc.as_str(), "direct" | "block" | "reject") {
                    sec.action = lc.clone();
                    sec.connection_type = lc;
                    sec.outbound_source_refs.clear();
                    sec.outbound_group_ref.clear();
                    sec.balancer_refs.clear();
                } else if is_bal {
                    sec.action = "proxy".to_string();
                    sec.connection_type = "proxy".to_string();
                    sec.balancer_refs = vec![bal_id];
                    sec.outbound_source_refs.clear();
                    sec.outbound_group_ref.clear();
                } else if is_grp {
                    sec.action = "proxy".to_string();
                    sec.connection_type = "proxy".to_string();
                    sec.outbound_group_ref = tag.to_string();
                    sec.outbound_source_refs.clear();
                    sec.balancer_refs.clear();
                } else if let Some(st) = src_type {
                    let mode = if matches!(st.as_str(), "desync" | "zapret" | "zapret2" | "byedpi")
                    {
                        "desync"
                    } else {
                        "proxy"
                    };
                    sec.action = mode.to_string();
                    sec.connection_type = mode.to_string();
                    sec.outbound_source_refs = vec![tag.to_string()];
                    sec.outbound_group_ref.clear();
                    sec.balancer_refs.clear();
                }
            }
        }
        TypedConfigPatch::SelectBalancerNode {
            balancer_id,
            node_tag,
        } => {
            if let Some(sid) = balancer_id.trim().strip_prefix("sel-")
                && let Some(sec) = store.sections.iter_mut().find(|s| s.id == sid)
            {
                sec.active_selected_tag = node_tag.trim().to_string();
            }
        }
        TypedConfigPatch::SetDnsServers { dns_type, servers } => {
            if let Some(dt) = dns_type {
                let norm = match dt.trim().to_ascii_lowercase().as_str() {
                    "https" => "doh".to_string(),
                    "tls" => "dot".to_string(),
                    "quic" => "doq".to_string(),
                    other => other.to_string(),
                };
                store.settings.dns_type = norm;
            }
            store.settings.dns_servers = servers.iter().map(|s| s.trim().to_string()).collect();
        }
        TypedConfigPatch::SetBootstrapDns { servers } => {
            store.settings.bootstrap_dns_servers =
                servers.iter().map(|s| s.trim().to_string()).collect();
        }
        TypedConfigPatch::SetDesyncOption {
            source_id,
            key,
            value,
        } => {
            let sid = source_id.trim();
            let k = key.trim();
            let v = value.trim();
            if let Some(src) = store.outbound_sources.iter_mut().find(|s| s.id == sid) {
                match k {
                    "desync_preset" => src.desync_preset = v.to_ascii_lowercase(),
                    "desync_mode" => src.desync_mode = v.to_ascii_lowercase(),
                    "desync_fooling" => src.desync_fooling = v.to_ascii_lowercase(),
                    "desync_split_pos" => src.desync_split_pos = v.to_string(),
                    "desync_fake_sni" => src.desync_fake_sni = v.to_string(),
                    "desync_auto_tune" => src.desync_auto_tune = parse_strict_bool(v)?,
                    "desync_tlsrec_first" => src.desync_tlsrec_first = parse_strict_bool(v)?,
                    "desync_syndata" => src.desync_syndata = parse_strict_bool(v)?,
                    "desync_ipfrag" => src.desync_ipfrag = parse_strict_bool(v)?,
                    "desync_quic_fake" => src.desync_quic_fake = parse_strict_bool(v)?,
                    "desync_host_fake" => src.desync_host_fake = parse_strict_bool(v)?,
                    "desync_ttl" => src.desync_ttl = validate_and_parse_u8(k, v, 64)?,
                    "desync_udp_fake_ttl" => {
                        src.desync_udp_fake_ttl = validate_and_parse_u8(k, v, 64)?;
                    }
                    "desync_repeats" => src.desync_repeats = validate_and_parse_u8(k, v, 16)?,
                    "desync_udp_repeats" => {
                        src.desync_udp_repeats = validate_and_parse_u8(k, v, 16)?;
                    }
                    "desync_split_delay_ms" => {
                        src.desync_split_delay_ms = validate_and_parse_u16(k, v, 500)?;
                    }
                    "desync_seqovl" => src.desync_seqovl = validate_and_parse_u16(k, v, 1500)?,
                    "desync_udplen" => src.desync_udplen = validate_and_parse_u16(k, v, 1500)?,
                    "desync_wsize" => src.desync_wsize = validate_and_parse_u16(k, v, u16::MAX)?,
                    "desync_wscale" => {
                        src.desync_wscale = if v.is_empty() || v.eq_ignore_ascii_case("none") {
                            None
                        } else {
                            Some(validate_and_parse_u8(k, v, 14)?)
                        };
                    }
                    _ => anyhow::bail!("Неподдерживаемый ключ desync: '{k}'"),
                }
            }
        }
    }
    Ok(())
}

pub fn build_typed_patch_dry_run_preview(
    before: &RouterStoreData,
    patch: &TypedConfigPatch,
) -> anyhow::Result<DryRunPreview> {
    let mut candidate = before.clone();
    apply_typed_patch_to_store(&mut candidate, patch)?;

    if let TypedConfigPatch::SelectBalancerNode {
        balancer_id,
        node_tag,
    } = patch
    {
        let bid = balancer_id.trim();
        let is_sec_sel = bid.starts_with("sel-");
        let changes = if is_sec_sel {
            diagnostics::diff_store_changes(before, &candidate)
        } else {
            vec![DryRunChange {
                path: format!("clash:/proxies/{bid}"),
                label: format!("Балансировщик «{bid}» активный узел"),
                before: "(текущий в ядре)".to_string(),
                after: node_tag.trim().to_string(),
            }]
        };
        return Ok(DryRunPreview {
            changes,
            restart_impact: "none".to_string(),
            writes_flash: is_sec_sel,
        });
    }

    let changes = diagnostics::diff_store_changes(before, &candidate);
    let impact = if changes.is_empty() {
        "none"
    } else {
        transaction::compute_restart_impact(before, &candidate)
    };
    Ok(DryRunPreview {
        writes_flash: !changes.is_empty(),
        changes,
        restart_impact: impact.to_string(),
    })
}

pub async fn apply_typed_config_patch_verified(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    patch: &TypedConfigPatch,
    dry_run: bool,
    trigger: &str,
) -> anyhow::Result<VerifiedFixResult> {
    let fix_id = typed_patch_fix_id(patch);
    let label = typed_patch_label(patch);
    let before_store = diagnostics::clone_state_data_boxed(state).await;
    validate_typed_patch(&before_store, patch)?;

    if dry_run {
        let preview = build_typed_patch_dry_run_preview(&before_store, patch)?;
        let report = diagnostics::run_local_doctor_report_boxed(state, core).await;
        let active_findings = report
            .findings
            .iter()
            .filter(|f| f.suppressed_by.is_none())
            .count();
        let changes_count = preview.changes.len();
        let impact = preview.restart_impact.clone();
        let wf = preview.writes_flash;
        return Ok(VerifiedFixResult {
            ok: true,
            fix_id,
            risk_tier: "config_change".to_string(),
            dry_run: true,
            message: format!(
                "Dry-Run: '{label}' (изменений: {changes_count}, перезапуск: {impact}, запись на flash: {wf})"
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
        });
    }

    let started = Instant::now();
    let before_report = diagnostics::run_local_doctor_report_boxed(state, core).await;
    let before_count = before_report
        .findings
        .iter()
        .filter(|f| f.suppressed_by.is_none())
        .count();
    let before_critical = before_report
        .findings
        .iter()
        .filter(|f| f.suppressed_by.is_none() && f.severity == "critical")
        .count();
    let before_healthy = before_report.healthy;

    let is_balancer_only = matches!(
        patch,
        TypedConfigPatch::SelectBalancerNode { balancer_id, .. }
            if !balancer_id.trim().starts_with("sel-")
    );

    let mut prev_balancer_node: Option<(String, String)> = None;
    let exec_res: anyhow::Result<String> = match patch {
        TypedConfigPatch::SelectBalancerNode {
            balancer_id,
            node_tag,
        } => {
            let bid = balancer_id.trim();
            let tag = node_tag.trim();
            if let Some(sid) = bid.strip_prefix("sel-") {
                Box::pin(core.select_section_node(sid, tag)).await?;
                Ok(format!("Секция '{sid}' переключена на '{tag}'"))
            } else {
                let encoded = crate::store::url_encode_component(bid);
                let prev_now = core
                    .clash_request("GET", &format!("/proxies/{encoded}"), None)
                    .await
                    .ok()
                    .and_then(|v| {
                        v.get("now")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                    });
                let body = json!({ "name": tag }).to_string();
                let resp = core
                    .clash_request("PUT", &format!("/proxies/{encoded}"), Some(&body))
                    .await
                    .map_err(|e| {
                        anyhow::anyhow!("Не удалось переключить группу '{bid}' на '{tag}': {e}")
                    })?;
                if let Some(ok_flag) = resp.get("ok").and_then(Value::as_bool)
                    && !ok_flag
                {
                    let err = resp
                        .get("message")
                        .or_else(|| resp.get("error"))
                        .and_then(Value::as_str)
                        .unwrap_or("отклонено ядром");
                    anyhow::bail!("Ядро отклонило переключение '{bid}' -> '{tag}': {err}");
                }
                if let Some(prev) = prev_now
                    && prev != tag
                {
                    prev_balancer_node = Some((encoded, prev));
                }
                Ok(format!("Балансировщик '{bid}' переключён на '{tag}'"))
            }
        }
        _ => {
            let mut candidate = diagnostics::clone_store_boxed_sync(&before_store);
            apply_typed_patch_to_store(&mut candidate, patch)?;
            Box::pin(transaction::commit_transaction(state, *candidate)).await?;
            match Box::pin(core.apply_or_reload()).await {
                Ok(()) => Ok(format!("Применён патч: {label}")),
                Err(e) => Err(anyhow::anyhow!("Ошибка перезагрузки ядра после патча: {e}")),
            }
        }
    };

    let (exec_ok, mut message) = match exec_res {
        Ok(m) => (true, m),
        Err(e) => (false, e.to_string()),
    };

    if exec_ok {
        let settle_ms = if cfg!(test) { 20 } else { 1500 };
        tokio::time::sleep(Duration::from_millis(settle_ms)).await;
    }

    diagnostics::poll_telemetry_and_reconcile_boxed(core).await;
    let after_report = diagnostics::run_local_doctor_report_boxed(state, core).await;
    let after_count = after_report
        .findings
        .iter()
        .filter(|f| f.suppressed_by.is_none())
        .count();
    let after_critical = after_report
        .findings
        .iter()
        .filter(|f| f.suppressed_by.is_none() && f.severity == "critical")
        .count();
    let new_critical_findings = after_critical.saturating_sub(before_critical);
    let after_healthy = after_report.healthy;

    let regressed = !exec_ok
        || new_critical_findings > 0
        || (before_healthy && !after_healthy)
        || after_count > before_count;
    let mut rolled_back = false;
    if is_balancer_only && regressed {
        if let Some((encoded, prev_node)) = prev_balancer_node {
            let rb_body = json!({ "name": prev_node }).to_string();
            let rb_ok = core
                .clash_request("PUT", &format!("/proxies/{encoded}"), Some(&rb_body))
                .await
                .is_ok_and(|v| v.get("ok").and_then(Value::as_bool).unwrap_or(true));
            if rb_ok {
                rolled_back = true;
                message = format!(
                    "{message}. Обнаружено ухудшение ({before_count} -> {after_count} проблем); возвращён прежний узел '{prev_node}'."
                );
            }
        }
    } else if !is_balancer_only && regressed {
        let cur_snapshot = diagnostics::clone_state_data_boxed(state).await;
        if diagnostics::store_data_changed(&before_store, &cur_snapshot)
            && diagnostics::rollback_snapshot_pinned(state, core, before_store).await
        {
            rolled_back = true;
            message = format!(
                "{message}. Обнаружена ошибка или ухудшение ({before_count} -> {after_count} проблем); выполнен автоматический откат конфигурации."
            );
        }
    }

    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let (status, final_ok, outcome) = if rolled_back {
        ("rolled_back", false, "rolled_back")
    } else if !exec_ok {
        ("failed", false, "failed")
    } else if regressed {
        ("failed", false, "regressed")
    } else {
        ("resolved", true, "verified_ok")
    };

    let subsystem = before_report
        .findings
        .iter()
        .find(|f| f.suppressed_by.is_none())
        .map(|f| f.subsystem.clone())
        .unwrap_or_else(|| "config".to_string());
    let root_cause_str = before_report
        .root_causes
        .first()
        .cloned()
        .unwrap_or_else(|| label.clone());

    diagnostics::record_quick_fix_incident_boxed(
        state,
        &fix_id,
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

    Ok(VerifiedFixResult {
        ok: final_ok,
        fix_id,
        risk_tier: "config_change".to_string(),
        dry_run: false,
        message,
        before_healthy,
        after_healthy,
        before_findings: before_count,
        after_findings: after_count,
        rolled_back,
        cooldown_blocked: false,
        duration_ms,
        target_resolved: final_ok && after_count <= before_count,
        cooldown_remaining_secs: 0,
        new_critical_findings,
        label,
        trigger: trigger.to_string(),
        status: status.to_string(),
        preview: None,
    })
}
