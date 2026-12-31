//! AI Doctor v4: Multi-provider async LLM diagnostics agent with read-only tools,
//! RAII `curl -K` secret isolation (no API keys in `argv`), secret redaction,
//! tool-calling + single-shot + local fallbacks, typed config patch validation,
//! and conversational `/api/diagnostics/ai-chat`.

use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::process::Command;

use crate::core_mgr::CoreManager;
use crate::crypto_gen;
use crate::diagnostics::{self, DoctorReport};
use crate::remediation::{self, TypedConfigPatch};
use crate::store::{AppState, RouterStoreData};
use crate::sys_info;
use crate::transaction;

const MAX_TOOL_STEPS: usize = 4;
const MAX_TOOL_OUTPUT_BYTES: usize = 6144;
const TOOL_TRUNCATED_MARKER: &str = "...[truncated]";
const MAX_CHAT_HISTORY_LEN: usize = 8;
const MAX_CHAT_MSG_CHARS: usize = 2000;

struct TempFileGuard {
    path: PathBuf,
}

impl TempFileGuard {
    fn new(prefix: &str, ext: &str) -> Self {
        let name = format!(
            "{prefix}-{}-{}.{ext}",
            std::process::id(),
            crypto_gen::generate_hex(4)
        );
        Self {
            path: std::env::temp_dir().join(name),
        }
    }

    fn write_bytes(&self, bytes: &[u8], restrict_perms: bool) -> anyhow::Result<()> {
        use std::io::Write as _;
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(if restrict_perms { 0o600 } else { 0o644 });
        }
        let _ = restrict_perms;
        let mut file = opts.open(&self.path)?;
        file.write_all(bytes)?;
        Ok(())
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

fn truncate_utf8_bytes(s: String, max_bytes: usize) -> String {
    if s.len() <= max_bytes {
        return s;
    }
    let budget = max_bytes.saturating_sub(TOOL_TRUNCATED_MARKER.len());
    let mut end = budget.min(s.len());
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    let mut out = s[..end].to_string();
    out.push_str(TOOL_TRUNCATED_MARKER);
    out
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for (idx, ch) in s.chars().enumerate() {
        if idx >= max_chars {
            break;
        }
        out.push(ch);
    }
    out
}

fn ai_doctor_cache_path() -> PathBuf {
    crate::store::runtime_state_dir()
        .join("ui-state")
        .join("ai-doctor-last.json")
}

fn save_ai_doctor_last_cache(payload: &Value) {
    let cache_path = ai_doctor_cache_path();
    if let Ok(bytes) = serde_json::to_vec(payload) {
        let _ = crypto_gen::write_bytes_with_mode_if_changed(&cache_path, &bytes, 0o600);
    }
}

fn load_cached_doctor_summary() -> Value {
    let cache_path = ai_doctor_cache_path();
    let Ok(raw) = std::fs::read_to_string(&cache_path) else {
        return json!({ "cached": false });
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return json!({ "cached": false });
    };
    if !val.is_object() {
        return json!({ "cached": false });
    }
    json!({
        "cached": true,
        "healthy": val.get("healthy").cloned().unwrap_or(Value::Null),
        "root_cause": val.get("root_cause").cloned().unwrap_or(Value::Null),
        "mode": val.get("mode").cloned().unwrap_or(Value::Null),
        "pipeline_nodes": val.get("pipeline_nodes").cloned().unwrap_or_else(|| json!([])),
        "remediation_plan": val.get("remediation_plan").cloned().unwrap_or_else(|| json!([])),
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProviderKind {
    OpenAiCompat,
    Anthropic,
    Gemini,
}

struct ProviderTarget {
    kind: ProviderKind,
    provider_name: String,
    model: String,
    model_adjusted: Option<String>,
    url: String,
    api_key: String,
    key_required: bool,
    timeout_secs: u64,
    temperature: f32,
    max_tokens: u32,
    lang_en: bool,
    enable_rag: bool,
    enable_ai_doctor: bool,
}

fn default_model_for_provider(provider: &str) -> &'static str {
    match provider {
        "openai" => "gpt-4o-mini",
        "anthropic" => "claude-3-5-sonnet-latest",
        "gemini" => "gemini-2.0-flash",
        "openrouter" => "deepseek/deepseek-chat-v3-0324",
        "ollama" => "qwen2.5:7b",
        "lmstudio" => "local-model",
        _ => "deepseek-chat",
    }
}

fn is_model_incompatible_with_provider(
    provider: &str,
    model: &str,
    has_custom_endpoint: bool,
) -> bool {
    let m = model.trim().to_ascii_lowercase();
    if m.is_empty() {
        return false;
    }
    let is_deepseek = m == "deepseek-chat"
        || m == "deepseek-reasoner"
        || (m.starts_with("deepseek-") && !m.contains('/'));
    let is_openai = m.starts_with("gpt-")
        || m.starts_with("o1-")
        || m.starts_with("o3-")
        || m.starts_with("o4-");
    let is_anthropic = m.starts_with("claude-");
    let is_gemini = m.starts_with("gemini-");

    match provider {
        "openai" => is_deepseek || is_anthropic || is_gemini,
        "anthropic" => is_deepseek || is_openai || is_gemini,
        "gemini" => is_deepseek || is_openai || is_anthropic,
        "deepseek" => {
            if has_custom_endpoint {
                is_openai || is_anthropic || is_gemini
            } else {
                !is_deepseek
            }
        }
        "lmstudio" | "ollama" => is_deepseek,
        _ => false,
    }
}

fn is_loopback_url(url: &str) -> bool {
    url.starts_with("http://127.0.0.1")
        || url.starts_with("http://localhost")
        || url.starts_with("http://[::1]")
}

fn normalize_openai_compat_url(raw: &str) -> String {
    let trimmed = raw.trim();
    let (base, suffix) = match trimmed.find(['?', '#']) {
        Some(idx) => (&trimmed[..idx], &trimmed[idx..]),
        None => (trimmed, ""),
    };
    let clean_base = base.trim_end_matches('/');
    if clean_base.ends_with("/chat/completions") || clean_base.ends_with("/completions") {
        return trimmed.to_string();
    }
    let path = clean_base
        .split_once("://")
        .and_then(|(_, rest)| rest.find('/').map(|idx| &rest[idx..]))
        .unwrap_or("");
    if path.is_empty() {
        format!("{clean_base}/v1/chat/completions{suffix}")
    } else {
        format!("{clean_base}/chat/completions{suffix}")
    }
}

fn resolve_provider_target(d: &RouterStoreData, endpoint_override: Option<&str>) -> ProviderTarget {
    let raw_provider = d.settings.ai_doctor_provider.trim().to_ascii_lowercase();
    let provider = if raw_provider.is_empty() {
        "deepseek".to_string()
    } else {
        raw_provider
    };
    let custom_url = d.settings.ai_doctor_custom_url.trim();
    let has_custom_endpoint =
        !custom_url.is_empty() || endpoint_override.is_some_and(|s| !s.is_empty());
    let configured_model = d.settings.ai_doctor_model.trim();
    let (model, model_adjusted) = if configured_model.is_empty() {
        (default_model_for_provider(&provider).to_string(), None)
    } else if is_model_incompatible_with_provider(&provider, configured_model, has_custom_endpoint)
    {
        let fallback = default_model_for_provider(&provider);
        (
            fallback.to_string(),
            Some(format!("{configured_model} -> {fallback}")),
        )
    } else {
        (configured_model.to_string(), None)
    };

    let kind = match provider.as_str() {
        "anthropic" => ProviderKind::Anthropic,
        "gemini" => ProviderKind::Gemini,
        _ => ProviderKind::OpenAiCompat,
    };

    let url = if let Some(ov) = endpoint_override.filter(|s| !s.is_empty()) {
        ov.to_string()
    } else if !custom_url.is_empty() {
        if kind == ProviderKind::OpenAiCompat {
            normalize_openai_compat_url(custom_url)
        } else {
            custom_url.to_string()
        }
    } else {
        match provider.as_str() {
            "openai" => "https://api.openai.com/v1/chat/completions".to_string(),
            "openrouter" => "https://openrouter.ai/api/v1/chat/completions".to_string(),
            "ollama" => "http://127.0.0.1:11434/v1/chat/completions".to_string(),
            "lmstudio" => "http://127.0.0.1:1234/v1/chat/completions".to_string(),
            "anthropic" => "https://api.anthropic.com/v1/messages".to_string(),
            "gemini" => format!(
                "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
            ),
            _ => "https://api.deepseek.com/v1/chat/completions".to_string(),
        }
    };

    let key_required = provider != "ollama" && provider != "lmstudio" && !is_loopback_url(&url);
    let timeout_secs = d.settings.ai_doctor_timeout.clamp(10, 300);
    let raw_temp = d.settings.ai_temperature;
    let temperature = if raw_temp.is_finite() {
        raw_temp.clamp(0.0, 1.0)
    } else {
        0.3
    };
    let max_tokens = d.settings.ai_max_tokens.clamp(256, 8192);
    let lang_en = d.settings.ai_doctor_lang.trim().eq_ignore_ascii_case("en");
    ProviderTarget {
        kind,
        provider_name: provider,
        model,
        model_adjusted,
        url,
        api_key: d.settings.ai_doctor_api_key.trim().to_string(),
        key_required,
        timeout_secs,
        temperature,
        max_tokens,
        lang_en,
        enable_rag: d.settings.enable_rag,
        enable_ai_doctor: d.settings.enable_ai_doctor,
    }
}

fn quote_curl_cfg_val(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        if ch == '\r' || ch == '\n' {
            continue;
        }
        if ch == '\\' || ch == '"' {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

fn validate_ai_endpoint_url(url: &str) -> anyhow::Result<&str> {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('-')
        || trimmed.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        anyhow::bail!("Недопустимый URL LLM-провайдера");
    }
    let lower = trimmed.to_ascii_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        anyhow::bail!("URL LLM-провайдера должен использовать схему http:// или https://");
    }
    Ok(trimmed)
}

async fn post_json_via_curl(
    url: &str,
    headers: &[(String, String)],
    payload: &Value,
    timeout_secs: u64,
) -> anyhow::Result<(u16, String)> {
    let clamped_timeout = timeout_secs.clamp(10, 300);
    let wait_timeout = clamped_timeout.saturating_add(5);
    let max_time_arg = clamped_timeout.to_string();
    let clean_url = validate_ai_endpoint_url(url)?;
    let payload_guard = TempFileGuard::new("tachyon-ai-payload", "json");
    let payload_bytes = serde_json::to_vec(payload)?;
    payload_guard.write_bytes(&payload_bytes, false)?;

    let cfg_guard = TempFileGuard::new("tachyon-ai-curlcfg", "cfg");
    let mut cfg_lines = String::new();
    for (k, v) in headers {
        let header_line = format!("{k}: {v}");
        cfg_lines.push_str("header = ");
        cfg_lines.push_str(&quote_curl_cfg_val(&header_line));
        cfg_lines.push('\n');
    }
    cfg_guard.write_bytes(cfg_lines.as_bytes(), true)?;

    let payload_arg = format!("@{}", payload_guard.path().display());
    let output = tokio::time::timeout(
        Duration::from_secs(wait_timeout),
        Command::new("curl")
            .args([
                "-sS",
                "--connect-timeout",
                "15",
                "--max-time",
                max_time_arg.as_str(),
                "-X",
                "POST",
                "-K",
                &cfg_guard.path().to_string_lossy(),
                "-H",
                "Content-Type: application/json",
                "-H",
                "Accept: application/json",
                "--data-binary",
                &payload_arg,
                "-w",
                "\n%{http_code}",
                "--",
                clean_url,
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output(),
    )
    .await
    .map_err(|_| {
        anyhow::anyhow!("Таймаут ожидания ответа от LLM-провайдера ({wait_timeout} с)")
    })??;

    if !output.status.success() && output.stdout.is_empty() {
        let err_txt = crypto_gen::redact_string(&String::from_utf8_lossy(&output.stderr));
        anyhow::bail!("Ошибка curl при обращении к LLM: {}", err_txt.trim());
    }

    let raw_out = String::from_utf8_lossy(&output.stdout);
    let (body_part, code_part) = raw_out.rsplit_once('\n').unwrap_or(("", &raw_out));
    let status: u16 = code_part.trim().parse().unwrap_or(0);
    if status == 0 {
        let err_txt = crypto_gen::redact_string(&String::from_utf8_lossy(&output.stderr));
        anyhow::bail!("Не удалось получить HTTP-статус LLM: {}", err_txt.trim());
    }
    Ok((status, body_part.to_string()))
}

fn build_auth_headers(target: &ProviderTarget) -> Vec<(String, String)> {
    let mut headers = Vec::new();
    match target.kind {
        ProviderKind::OpenAiCompat => {
            if !target.api_key.is_empty() {
                headers.push((
                    "Authorization".to_string(),
                    format!("Bearer {}", target.api_key),
                ));
            }
        }
        ProviderKind::Anthropic => {
            if !target.api_key.is_empty() {
                headers.push(("x-api-key".to_string(), target.api_key.clone()));
            }
            headers.push(("anthropic-version".to_string(), "2023-06-01".to_string()));
        }
        ProviderKind::Gemini => {
            if !target.api_key.is_empty() {
                headers.push(("x-goog-api-key".to_string(), target.api_key.clone()));
            }
        }
    }
    headers
}

fn build_store_summary(d: &RouterStoreData) -> Value {
    let sections: Vec<Value> = d
        .sections
        .iter()
        .take(40)
        .map(|s| {
            let outbound = if !s.balancer_refs.is_empty() {
                format!("bal:{}", s.balancer_refs.join(","))
            } else if !s.outbound_group_ref.trim().is_empty() {
                format!("grp:{}", s.outbound_group_ref.trim())
            } else if !s.outbound_source_refs.is_empty() {
                s.outbound_source_refs.join(",")
            } else if !s.active_selected_tag.trim().is_empty() {
                s.active_selected_tag.trim().to_string()
            } else {
                String::new()
            };
            let fallback = if s.outbound_detour_enabled {
                s.outbound_detour_section.trim().to_string()
            } else {
                String::new()
            };
            json!({
                "id": s.id,
                "label": s.label,
                "enabled": s.enabled,
                "action": s.action,
                "connection_type": s.connection_type,
                "outbound": outbound,
                "fallback": fallback,
                "disable_fakeip": s.disable_fakeip,
            })
        })
        .collect();

    let outbound_sources: Vec<Value> = d
        .outbound_sources
        .iter()
        .take(40)
        .map(|src| {
            json!({
                "id": src.id,
                "label": src.name,
                "kind": src.source_type,
                "enabled": src.enabled,
            })
        })
        .collect();

    let warp_auto_ids: Vec<String> = d
        .outbound_sources
        .iter()
        .filter(|src| src.source_type == "warp_auto")
        .map(|src| src.id.clone())
        .collect();

    let balancers: Vec<Value> = d
        .balancers
        .iter()
        .take(30)
        .map(|b| {
            let mut members = b.balancer_pool.clone();
            if members.is_empty() {
                members = b.outbound_group_levels.clone();
            }
            members.truncate(20);
            json!({
                "id": b.id,
                "strategy": if b.mode.is_empty() { &b.balancer_type } else { &b.mode },
                "members": members,
                "selected": b.fallback_section,
            })
        })
        .collect();

    crypto_gen::redact_json_value(&json!({
        "proxy_mode": d.settings.proxy_mode,
        "selective_tproxy": d.settings.selective_tproxy,
        "dns_type": d.settings.dns_type,
        "dns_servers": d.settings.dns_servers,
        "bootstrap_dns_servers": d.settings.bootstrap_dns_servers,
        "fakeip_enabled": d.settings.fakeip_enabled,
        "fakeip_inet4_range": d.settings.fakeip_inet4_range,
        "ipv6_mode": d.settings.ipv6_mode,
        "sections": sections,
        "outbound_sources": outbound_sources,
        "balancers": balancers,
        "warp_auto_ids": warp_auto_ids,
    }))
}

fn compact_subsystems(subsystems: &[Value]) -> Vec<Value> {
    subsystems
        .iter()
        .take(24)
        .enumerate()
        .map(|(idx, s)| {
            let name = s.get("name").and_then(Value::as_str).unwrap_or("");
            let id = s
                .get("id")
                .and_then(Value::as_str)
                .filter(|v| !v.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| format!("sub_{}", idx + 1));
            json!({
                "id": id,
                "title": name,
                "status": s.get("status").and_then(Value::as_str).unwrap_or(""),
                "summary": s.get("detail").or_else(|| s.get("summary")).and_then(Value::as_str).unwrap_or(""),
                "fix_id": s.get("fix_id").and_then(Value::as_str).unwrap_or(""),
            })
        })
        .collect()
}

fn tool_definitions_openai() -> Vec<Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "get_core_health",
                "description": "Получить телеметрию ядра tachyon-core: память, FD, UDP NAT, FakeIP, DNS-серверы и метрики подключений по outbound.",
                "parameters": { "type": "object", "properties": {} }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "get_flight_failures",
                "description": "Получить записи сессий из Flight Recorder с фильтрацией по host, outbound, inbound и статусу (по умолчанию только отказы).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "host": { "type": "string", "description": "Фильтр по домену или IP" },
                        "outbound": { "type": "string", "description": "Фильтр по тегу outbound" },
                        "inbound": { "type": "string", "description": "Фильтр по тегу inbound" },
                        "only_failed": { "type": "boolean", "description": "Только неудавшиеся сессии (default true)" },
                        "limit": { "type": "integer", "description": "Максимум записей (до 40)" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "get_anomalies",
                "description": "Получить домены с аномальной долей отказов за последние 5 минут.",
                "parameters": { "type": "object", "properties": {} }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "get_recent_logs",
                "description": "Получить последние структурированные логи ядра уровня warn/error/info.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "level": { "type": "string", "description": "Минимальный уровень: warn, error, info, debug" },
                        "limit": { "type": "integer", "description": "Количество строк (до 80)" }
                    }
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "explain_route",
                "description": "Проверить трассировку маршрута и секции для указанного домена или IP.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "target": { "type": "string" },
                        "client_ip": { "type": "string" },
                        "port": { "type": "integer" },
                        "protocol": { "type": "string" },
                        "inbound": { "type": "string" },
                        "auth_user": { "type": "string" }
                    },
                    "required": ["target"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "get_compiled_core_section",
                "description": "Получить отредактированный фрагмент скомпилированного конфига ядра: dns, route, inbounds, outbounds или outbound:<tag>.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "section": { "type": "string", "description": "dns | route | inbounds | outbounds | outbound:<tag>" }
                    },
                    "required": ["section"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "get_desync_and_failover",
                "description": "Получить кэш стратегий desync (/tachyon/desync/domains), статус failover и сводку outbound_health.",
                "parameters": { "type": "object", "properties": {} }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "run_live_probe",
                "description": "Выполнить read-only проверку хоста: DNS-резолвинг, explain_route и замер задержки (при активном Clash API).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "host": { "type": "string", "description": "Публичный домен или IP" },
                        "outbound": { "type": "string", "description": "Опциональный тег outbound для замера задержки" }
                    },
                    "required": ["host"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "get_firewall_summary",
                "description": "Получить компактную сводку proxy_mode, firewall_backend, flow_offloading, статуса nft/iptables и таблицы маршрутизации.",
                "parameters": { "type": "object", "properties": {} }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "search_kb",
                "description": "Поиск по встроенной инженерной базе знаний Tachyon 2.0.",
                "parameters": {
                    "type": "object",
                    "properties": { "query": { "type": "string" } },
                    "required": ["query"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "get_config_diff",
                "description": "Проверить расхождение desired/applied config_digest (config_drift) и валидацию плана.",
                "parameters": { "type": "object", "properties": {} }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "get_recent_incidents",
                "description": "Посмотреть историю недавних исправлений и откатов из памяти инцидентов (tmpfs).",
                "parameters": { "type": "object", "properties": {} }
            }
        }),
    ]
}

fn is_forbidden_probe_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                || v4.octets()[0] == 0
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_forbidden_probe_ip(IpAddr::V4(v4));
            }
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || v6.is_unicast_link_local()
                || v6.is_unique_local()
        }
    }
}

fn is_fakeip_v4_literal(ip: IpAddr) -> bool {
    let mapped = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        other => other,
    };
    let IpAddr::V4(v4) = mapped else {
        return false;
    };
    let oct = v4.octets();
    oct[0] == 198 && (oct[1] == 18 || oct[1] == 19)
}

fn is_forbidden_probe_hostname(host_lc: &str) -> bool {
    host_lc == "localhost"
        || host_lc.ends_with(".localhost")
        || host_lc.ends_with(".local")
        || host_lc.ends_with(".lan")
        || host_lc.ends_with(".internal")
        || host_lc.ends_with(".home.arpa")
}

fn sanitize_probe_host(raw: &str) -> anyhow::Result<String> {
    let mut t = raw.trim();
    if let Some(rest) = t.strip_prefix("https://") {
        t = rest;
    } else if let Some(rest) = t.strip_prefix("http://") {
        t = rest;
    }
    if let Some((before_slash, _)) = t.split_once('/') {
        t = before_slash;
    }
    if let Some((before_q, _)) = t.split_once('?') {
        t = before_q;
    }
    let host = if t.starts_with('[') {
        t.strip_prefix('[')
            .and_then(|s| s.split_once(']').map(|(ip, _)| ip))
            .unwrap_or(t)
    } else if let Some((h, p)) = t.rsplit_once(':')
        && p.chars().all(|c| c.is_ascii_digit())
        && !h.contains(':')
    {
        h
    } else {
        t
    };
    let clean = host.trim().trim_end_matches('.');
    anyhow::ensure!(
        remediation::is_valid_host_or_domain(clean),
        "Недопустимое имя хоста для проверки: '{raw}'"
    );
    let clean_lc = clean.to_ascii_lowercase();
    anyhow::ensure!(
        !is_forbidden_probe_hostname(&clean_lc),
        "Проверка локального имени хоста '{clean}' запрещена"
    );
    if let Ok(ip) = clean.parse::<IpAddr>() {
        anyhow::ensure!(
            !is_forbidden_probe_ip(ip) && !is_fakeip_v4_literal(ip),
            "Проверка локальных/приватных/FakeIP адресов ({ip}) запрещена"
        );
    }
    Ok(clean.to_string())
}

fn extract_compiled_section(compiled: &Value, section: &str) -> Value {
    let sec = section.trim();
    if let Some(tag) = sec.strip_prefix("outbound:") {
        let want = tag.trim();
        let found = compiled
            .get("upstreams")
            .or_else(|| compiled.get("outbounds"))
            .and_then(Value::as_array)
            .and_then(|arr| {
                arr.iter().find(|item| {
                    item.get("id")
                        .or_else(|| item.get("tag"))
                        .and_then(Value::as_str)
                        .is_some_and(|t| t == want)
                })
            })
            .cloned();
        return match found {
            Some(v) => json!({ "section": sec, "data": v }),
            None => {
                json!({ "section": sec, "error": format!("Outbound '{want}' не найден в скомпилированном конфиге") })
            }
        };
    }
    match sec {
        "dns" => {
            let data = compiled.get("dns").cloned().unwrap_or(Value::Null);
            json!({ "section": sec, "data": data })
        }
        "route" => {
            let data = compiled
                .get("routing")
                .or_else(|| compiled.get("route"))
                .cloned()
                .unwrap_or(Value::Null);
            json!({ "section": sec, "data": data })
        }
        "inbounds" => {
            let data = compiled
                .get("listeners")
                .or_else(|| compiled.get("inbounds"))
                .cloned()
                .unwrap_or(Value::Null);
            json!({ "section": sec, "data": data })
        }
        "outbounds" => {
            let data = compiled
                .get("upstreams")
                .or_else(|| compiled.get("outbounds"))
                .cloned()
                .unwrap_or(Value::Null);
            json!({ "section": sec, "data": data })
        }
        other => {
            json!({ "error": format!("Неподдерживаемая секция '{other}': ожидается dns, route, inbounds, outbounds или outbound:<tag>") })
        }
    }
}

async fn execute_readonly_tool(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    name: &str,
    args: &Value,
) -> (Value, String) {
    let raw = match name {
        "get_core_health" => match core.get_core_health().await {
            Ok(v) => v,
            Err(e) => {
                let live = state.live.read().await.clone();
                json!({
                    "error": e.to_string(),
                    "core_running": live.core_running,
                    "wan_healthy": live.wan_healthy,
                    "dns_healthy": live.dns_healthy,
                    "outbound_health": live.outbound_health,
                })
            }
        },
        "get_flight_failures" => {
            let outbound = args
                .get("outbound")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let inbound = args
                .get("inbound")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let host = args
                .get("host")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let only_failed = args
                .get("only_failed")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(15)
                .clamp(1, 40) as usize;
            core.get_core_flight_query(only_failed, outbound, inbound, host, None, None, limit)
                .await
                .unwrap_or_else(|e| json!({ "error": e.to_string(), "entries": [] }))
        }
        "get_anomalies" => core
            .get_core_anomalies()
            .await
            .unwrap_or_else(|e| json!({ "error": e.to_string(), "hosts": [] })),
        "get_recent_logs" => {
            let level = args.get("level").and_then(Value::as_str).unwrap_or("warn");
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(40)
                .clamp(1, 80) as usize;
            core.get_core_recent_logs(level, limit)
                .await
                .unwrap_or_else(|e| json!({ "error": e.to_string(), "entries": [] }))
        }
        "explain_route" => {
            let d = Box::new(state.data.read().await.clone());
            let target = args
                .get("target")
                .and_then(Value::as_str)
                .unwrap_or("www.youtube.com");
            let client_ip = args
                .get("client_ip")
                .and_then(Value::as_str)
                .unwrap_or("192.168.1.100");
            let port = args.get("port").and_then(Value::as_u64).unwrap_or(443) as u16;
            let proto = args
                .get("protocol")
                .and_then(Value::as_str)
                .unwrap_or("tcp");
            let inbound = args
                .get("inbound")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let auth_user = args
                .get("auth_user")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            Box::pin(diagnostics::explain_route_with_engine_ctx(
                core, &d, client_ip, target, port, proto, inbound, auth_user,
            ))
            .await
        }
        "get_compiled_core_section" => {
            let sec = args
                .get("section")
                .and_then(Value::as_str)
                .unwrap_or("dns")
                .trim()
                .to_string();
            let d = Box::new(state.data.read().await.clone());
            match crate::config_gen::compile_core_config_v1_yaml(&d)
                .or_else(|_| crate::config_gen::compile_core_config(&d))
            {
                Ok(compiled) => extract_compiled_section(&compiled, &sec),
                Err(e) => json!({ "section": sec, "error": e.to_string() }),
            }
        }
        "get_desync_and_failover" => {
            let desync = core
                .clash_request("GET", "/tachyon/desync/domains", None)
                .await
                .unwrap_or_else(|e| json!({ "error": e.to_string() }));
            let failover = core
                .clash_request("GET", "/tachyon/failover", None)
                .await
                .unwrap_or_else(|e| json!({ "error": e.to_string() }));
            let oh: Vec<Value> = {
                let live = state.live.read().await;
                live.outbound_health
                    .iter()
                    .take(20)
                    .map(|e| {
                        json!({
                            "tag": e.tag,
                            "kind": e.kind,
                            "dial_ok": e.dial_ok,
                            "dial_fail": e.dial_fail,
                            "ewma_handshake_ms": e.ewma_handshake_ms,
                            "last_err_class": e.last_err_class,
                            "last_err_detail": e.last_err_detail,
                            "wg_up": e.wg_up,
                            "selected": e.selected,
                        })
                    })
                    .collect()
            };
            json!({
                "desync": desync,
                "failover": failover,
                "outbound_health": oh,
            })
        }
        "run_live_probe" => {
            let raw_host = args.get("host").and_then(Value::as_str).unwrap_or("");
            let outbound = args
                .get("outbound")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            match sanitize_probe_host(raw_host) {
                Err(e) => json!({ "ok": false, "error": e.to_string() }),
                Ok(host) => {
                    let dns_res = tokio::time::timeout(
                        Duration::from_secs(2),
                        tokio::net::lookup_host((host.as_str(), 443)),
                    )
                    .await;
                    let resolved_addrs: Vec<IpAddr> = match dns_res {
                        Ok(Ok(addrs)) => addrs.map(|a| a.ip()).take(6).collect(),
                        _ => Vec::new(),
                    };
                    let resolved_ips: Vec<String> =
                        resolved_addrs.iter().map(ToString::to_string).collect();
                    if resolved_addrs.iter().any(|ip| is_forbidden_probe_ip(*ip)) {
                        json!({
                            "ok": false,
                            "host": host,
                            "dns_resolved": true,
                            "resolved_ips": resolved_ips,
                            "error": "Запрещённый внутренний IP в DNS-ответе",
                        })
                    } else {
                        let d = Box::new(state.data.read().await.clone());
                        let route = Box::pin(diagnostics::explain_route_with_engine_ctx(
                            core,
                            &d,
                            "192.168.1.100",
                            &host,
                            443,
                            "tcp",
                            None,
                            None,
                        ))
                        .await;
                        let probe_url = format!("https://{host}/");
                        let target_outbound = outbound.map(str::to_string).unwrap_or_else(|| {
                            route
                                .get("resolved_outbound")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string()
                        });
                        let mut batch_payload = json!({
                            "url": probe_url,
                            "timeout": 3500,
                            "record_health": false,
                        });
                        if !target_outbound.is_empty()
                            && let Some(m) = batch_payload.as_object_mut()
                        {
                            m.insert("outbounds".to_string(), json!([target_outbound]));
                        }
                        let batch_body = batch_payload.to_string();
                        let delay_probe = tokio::time::timeout(
                            Duration::from_secs(4),
                            core.clash_request("POST", "/tachyon/delay-batch", Some(&batch_body)),
                        )
                        .await;
                        let delay_val = match delay_probe {
                            Ok(Ok(v)) => v,
                            Ok(Err(e)) => json!({ "error": e.to_string() }),
                            Err(_) => json!({ "error": "timeout (4s)" }),
                        };
                        json!({
                            "ok": true,
                            "host": host,
                            "dns_resolved": !resolved_ips.is_empty(),
                            "resolved_ips": resolved_ips,
                            "route_outbound": route.get("resolved_outbound").cloned().unwrap_or(Value::Null),
                            "matched_section": route.get("matched_section").cloned().unwrap_or(Value::Null),
                            "delay_probe": delay_val,
                        })
                    }
                }
            }
        }
        "get_firewall_summary" => {
            let (proxy_mode, selective_tproxy) = {
                let d = state.data.read().await;
                (d.settings.proxy_mode.clone(), d.settings.selective_tproxy)
            };
            let sys = sys_info::collect_host_info();
            let (sw_offload, hw_offload) = diagnostics::read_firewall_flow_offloading_public();
            let table_active = crate::net_stack::check_nft_table_active_for_mode(&proxy_mode).await;
            let routing_rules = {
                #[cfg(target_os = "linux")]
                {
                    let out = tokio::time::timeout(
                        Duration::from_secs(2),
                        Command::new("ip").args(["rule", "show"]).output(),
                    )
                    .await;
                    match out {
                        Ok(Ok(o)) if o.status.success() => {
                            let txt = String::from_utf8_lossy(&o.stdout).to_string();
                            truncate_utf8_bytes(txt, 1500)
                        }
                        _ => "unavailable".to_string(),
                    }
                }
                #[cfg(not(target_os = "linux"))]
                {
                    "unavailable_on_host".to_string()
                }
            };
            json!({
                "proxy_mode": proxy_mode,
                "selective_tproxy": selective_tproxy,
                "firewall_backend": sys.firewall_backend,
                "table_active": table_active,
                "flow_offloading": {
                    "sw": sw_offload,
                    "hw": hw_offload,
                },
                "ip_rules": routing_rules,
            })
        }
        "search_kb" => {
            let q = args.get("query").and_then(Value::as_str).unwrap_or("");
            json!({ "hits": diagnostics::search_knowledge_docs(q) })
        }
        "get_config_diff" => {
            let (plan_valid, plan_errors, plan_warnings) = {
                let d = state.data.read().await;
                let plan = transaction::analyze_config_plan(&d);
                (plan.valid, plan.errors, plan.warnings)
            };
            let live = state.live.read().await.clone();
            json!({
                "config_drift": live.config_drift,
                "desired_digest": live.desired_config_digest,
                "applied_digest": live.applied_config_digest,
                "plan_valid": plan_valid,
                "plan_errors": plan_errors,
                "plan_warnings": plan_warnings,
            })
        }
        "get_recent_incidents" => {
            let list = diagnostics::load_incidents();
            let tail: Vec<_> = list.into_iter().rev().take(10).collect();
            json!({ "count": tail.len(), "incidents": tail })
        }
        other => json!({ "error": format!("Неизвестный инструмент read-only: {other}") }),
    };

    let redacted = crypto_gen::redact_json_value(&raw);
    let summary = match name {
        "get_core_health" => format!(
            "outbounds: {}, dns_servers: {}",
            redacted
                .get("outbounds")
                .and_then(Value::as_array)
                .map_or(0, Vec::len),
            redacted
                .pointer("/dns/servers")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
        ),
        "get_flight_failures" | "get_recent_logs" => format!(
            "entries: {}",
            redacted
                .get("entries")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
        ),
        "get_anomalies" => format!(
            "hosts: {}",
            redacted
                .get("hosts")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
        ),
        "search_kb" => format!(
            "hits: {}",
            redacted
                .get("hits")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
        ),
        "get_config_diff" => format!(
            "drift: {}",
            redacted
                .get("config_drift")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        ),
        "get_recent_incidents" => format!(
            "incidents: {}",
            redacted.get("count").and_then(Value::as_u64).unwrap_or(0)
        ),
        "run_live_probe" => format!(
            "dns: {}",
            redacted
                .get("dns_resolved")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        ),
        "get_firewall_summary" => format!(
            "active: {}",
            redacted
                .get("table_active")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        ),
        _ => "ok".to_string(),
    };
    (redacted, summary)
}

fn format_tool_result_string(val: &Value) -> String {
    truncate_utf8_bytes(
        serde_json::to_string(val).unwrap_or_default(),
        MAX_TOOL_OUTPUT_BYTES,
    )
}

fn valid_store_tags_summary(store_summary: &Value) -> String {
    let pick_ids = |key: &str| -> String {
        store_summary
            .get(key)
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|v| v.get("id").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "-".to_string())
    };
    let warp_ids = store_summary
        .get("warp_auto_ids")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "-".to_string());
    format!(
        "sections: [{}] | outbound_sources: [{}] | balancers: [{}] | warp_auto: [{}]",
        pick_ids("sections"),
        pick_ids("outbound_sources"),
        pick_ids("balancers"),
        warp_ids
    )
}

fn system_prompt_for_lang(lang_en: bool, store_summary: &Value, chat_mode: bool) -> String {
    let is_entware = crate::platform::is_entware();
    let catalog = remediation::ai_doctor_allowed_fixes_catalog(is_entware, lang_en);
    let tags = valid_store_tags_summary(store_summary);
    let patch_schema = remediation::typed_patch_schema_summary();
    let mode_line = if lang_en {
        if chat_mode {
            "Answer the user's question concisely in English Markdown inside \"analysis\" and provide optional validated remediation steps."
        } else {
            "Diagnose the root cause following the dependency graph (WAN -> Clock -> Binary -> Core -> Config -> Firewall -> DNS -> Outbounds -> Resources) and reply in English Markdown inside \"analysis\"."
        }
    } else if chat_mode {
        "Ответь пользователю по делу на русском языке (Markdown внутри \"analysis\") и при необходимости предложи валидируемые шаги исправления."
    } else {
        "Сначала определи первопричину по графу зависимостей (WAN -> Время -> Бинарник -> Ядро -> Конфиг -> Firewall -> DNS -> Узлы -> Ресурсы), затем предложи план исправления на русском языке."
    };

    if lang_en {
        format!(
            "You are an engineering AI Doctor for the Tachyon 2.0 router orchestrator and tachyon-core.\n\
Use strictly neutral networking terminology (transit nodes, intermediate network equipment, packet desynchronization, route filtering). Do not use emojis.\n\
Respect `platform_info`: OpenWrt uses nftables/fw4/dnsmasq/odhcpd; Entware (Keenetic, Merlin, Padavan) uses iptables/ipset.\n\
{mode_line}\n\
Return strictly a JSON object (optionally inside ```json):\n\
{{\n\
  \"root_cause\": \"brief technical summary\",\n\
  \"confidence\": 0.85,\n\
  \"analysis\": \"detailed engineering explanation in Markdown\",\n\
  \"remediation_plan\": [\n\
    {{\n\
      \"fix_id\": \"id from allowed catalog (omit when using patch)\",\n\
      \"label\": \"short action title\",\n\
      \"reason\": \"why this helps\",\n\
      \"risk_tier\": \"safe\"\n\
    }}\n\
  ]\n\
}}\n\
Allowed fixes (id | risk_tier | description | arg):\n{catalog}\n\
Valid tags in current config: {tags}\n\
{patch_schema}"
        )
    } else {
        format!(
            "Ты инженерный AI Doctor для роутерного оркестратора Tachyon 2.0 и ядра tachyon-core.\n\
Используй ТОЛЬКО нейтральную сетевую терминологию (промежуточные/транзитные узлы, десинхронизация пакетов, фильтрация на маршруте). Никогда не упоминай названия регуляторов и не используй эмодзи.\n\
Учитывай платформу из контекста (`platform_info`): на OpenWrt используется nftables/fw4/dnsmasq/odhcpd, на Entware (Keenetic, Merlin, Padavan) используется iptables/ipset, USB/внутреннее хранилище и RAM tmpfs.\n\
{mode_line}\n\
Верни строго JSON-объект следующей структуры (без лишнего текста вне JSON, можно внутри ```json):\n\
{{\n\
  \"root_cause\": \"краткая техническая формулировка первопричины\",\n\
  \"confidence\": 0.85,\n\
  \"analysis\": \"подробное инженерное объяснение в Markdown\",\n\
  \"remediation_plan\": [\n\
    {{\n\
      \"fix_id\": \"идентификатор из разрешённого каталога (или не указывать при использовании patch)\",\n\
      \"label\": \"краткое название действия\",\n\
      \"reason\": \"почему это поможет\",\n\
      \"risk_tier\": \"safe\"\n\
    }}\n\
  ]\n\
}}\n\
Доступные фиксы (id | risk_tier | описание | arg):\n{catalog}\n\
Валидные теги текущей конфигурации: {tags}\n\
{patch_schema}"
        )
    }
}

fn extract_json_object_from_text(text: &str) -> Option<Value> {
    let trimmed = text.trim();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed)
        && v.is_object()
    {
        return Some(v);
    }
    if let Some(start) = trimmed.find("```json") {
        let after = &trimmed[start + 7..];
        if let Some(end) = after.find("```")
            && let Ok(v) = serde_json::from_str::<Value>(after[..end].trim())
            && v.is_object()
        {
            return Some(v);
        }
    }
    if let Some(start) = trimmed.find("```") {
        let after = &trimmed[start + 3..];
        if let Some(end) = after.find("```")
            && let Ok(v) = serde_json::from_str::<Value>(after[..end].trim())
            && v.is_object()
        {
            return Some(v);
        }
    }
    if let (Some(l), Some(r)) = (trimmed.find('{'), trimmed.rfind('}'))
        && r > l
        && let Ok(v) = serde_json::from_str::<Value>(&trimmed[l..=r])
        && v.is_object()
    {
        return Some(v);
    }
    None
}

fn group_or_tag_exists(store: &RouterStoreData, live_tags: &[String], arg: &str) -> bool {
    let clean = arg.trim();
    if clean.is_empty() {
        return false;
    }
    if live_tags.iter().any(|t| t == clean) {
        return true;
    }
    if store
        .balancers
        .iter()
        .any(|b| b.id == clean || b.name == clean)
    {
        return true;
    }
    if store
        .outbound_sources
        .iter()
        .any(|s| s.id == clean || s.name == clean)
    {
        return true;
    }
    if store
        .outbound_groups
        .iter()
        .any(|g| g.id == clean || g.name == clean)
    {
        return true;
    }
    let stripped = clean.strip_prefix("sel-").unwrap_or(clean);
    store
        .sections
        .iter()
        .any(|s| s.id == stripped || s.label == stripped)
}

fn validate_parametric_arg(
    base_id: &str,
    arg: Option<&str>,
    store: &RouterStoreData,
    live_tags: &[String],
) -> Result<(), String> {
    let Some(raw) = arg.map(str::trim).filter(|s| !s.is_empty()) else {
        return Err(format!("Для '{base_id}' требуется аргумент"));
    };
    match base_id {
        "reset_outbound_pool" | "reselect_outbound_group" | "stabilize_flapping_group" => {
            if group_or_tag_exists(store, live_tags, raw) {
                Ok(())
            } else {
                Err(format!(
                    "Тег или группа '{raw}' не найдены в конфигурации или телеметрии"
                ))
            }
        }
        "repair_warp_auto" => {
            if store
                .outbound_sources
                .iter()
                .any(|s| s.id == raw && s.source_type == "warp_auto")
            {
                Ok(())
            } else {
                Err(format!("Источник WARP Auto '{raw}' не найден"))
            }
        }
        "fix_quic_urltest" => {
            if store.balancers.iter().any(|b| b.id == raw || b.name == raw) {
                Ok(())
            } else {
                Err(format!("Балансировщик '{raw}' не найден"))
            }
        }
        "reset_desync_host" => {
            if remediation::is_valid_host_or_domain(raw) {
                Ok(())
            } else {
                Err(format!("Некорректный домен для reset_desync_host: '{raw}'"))
            }
        }
        _ => Ok(()),
    }
}

fn validate_remediation_steps(
    raw_steps: Option<&Vec<Value>>,
    store: &RouterStoreData,
    live_outbound_tags: &[String],
) -> Vec<Value> {
    let mut validated = Vec::new();
    let Some(items) = raw_steps else {
        return validated;
    };
    let is_entware = crate::platform::is_entware();
    let is_keenetic = crate::platform::is_keenetic();

    for step in items.iter().take(8) {
        if let Some(patch_val) = step.get("patch").filter(|v| v.is_object()) {
            let fallback_label = step
                .get("label")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let base_reason = step
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            match serde_json::from_value::<TypedConfigPatch>(patch_val.clone()) {
                Ok(patch) => {
                    let fix_id = remediation::typed_patch_fix_id(&patch);
                    let label = fallback_label
                        .map(str::to_string)
                        .unwrap_or_else(|| remediation::typed_patch_label(&patch));
                    match remediation::validate_typed_patch(store, &patch) {
                        Ok(()) => {
                            validated.push(json!({
                                "fix_id": fix_id,
                                "label": label,
                                "reason": base_reason,
                                "risk_tier": "config_change",
                                "advisory_only": false,
                                "patch": patch_val,
                            }));
                        }
                        Err(e) => {
                            validated.push(json!({
                                "fix_id": fix_id,
                                "label": label,
                                "reason": format!("Патч отклонён: {e}"),
                                "risk_tier": "advisory",
                                "advisory_only": true,
                                "patch": patch_val,
                            }));
                        }
                    }
                }
                Err(e) => {
                    validated.push(json!({
                        "fix_id": "invalid_patch",
                        "label": fallback_label.unwrap_or("Конфиг-патч"),
                        "reason": format!("Некорректный формат TypedConfigPatch: {e}"),
                        "risk_tier": "advisory",
                        "advisory_only": true,
                    }));
                }
            }
            continue;
        }

        let fix_id = step
            .get("fix_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if fix_id.is_empty() {
            continue;
        }
        let label = step
            .get("label")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(fix_id);
        let orig_reason = step
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();

        let (actionable, enforced_risk, reject_reason) = match remediation::lookup_fix(fix_id) {
            None => (
                false,
                "advisory",
                Some(format!("Неизвестное действие '{fix_id}'")),
            ),
            Some((spec, arg_opt)) => {
                if !spec.ai_exposed {
                    (
                        false,
                        "advisory",
                        Some(format!("Действие '{fix_id}' не разрешено для ИИ-доктора")),
                    )
                } else if !remediation::is_applicable_for_platform(spec, is_entware, is_keenetic) {
                    (
                        false,
                        "advisory",
                        Some(format!(
                            "Действие '{fix_id}' неприменимо на текущей платформе"
                        )),
                    )
                } else if !remediation::is_applicable_for_edition(spec) {
                    (
                        false,
                        "advisory",
                        Some(format!("Действие '{fix_id}' недоступно в текущей редакции")),
                    )
                } else if spec.accepts_arg {
                    match validate_parametric_arg(spec.id, arg_opt, store, live_outbound_tags) {
                        Ok(()) => (true, spec.risk_tier.as_str(), None),
                        Err(why) => (false, "advisory", Some(why)),
                    }
                } else {
                    (true, spec.risk_tier.as_str(), None)
                }
            }
        };

        let final_reason = match reject_reason {
            Some(why) => {
                if orig_reason.is_empty() {
                    why
                } else {
                    format!("{orig_reason} ({why})")
                }
            }
            None => orig_reason.to_string(),
        };

        validated.push(json!({
            "fix_id": fix_id,
            "label": label,
            "reason": final_reason,
            "risk_tier": enforced_risk,
            "advisory_only": !actionable,
        }));
    }
    validated
}

fn fallback_plan_from_report(report: &DoctorReport) -> (String, Vec<Value>) {
    let root_cause = report.root_causes.first().cloned().unwrap_or_else(|| {
        if report.healthy {
            "Критических аномалий не выявлено".to_string()
        } else {
            report.summary.clone()
        }
    });
    let mut steps = Vec::new();
    let is_entware = crate::platform::is_entware();
    let is_keenetic = crate::platform::is_keenetic();
    for f in report.findings.iter().filter(|f| f.suppressed_by.is_none()) {
        let applicable = if f.quick_fix_id.is_empty() {
            false
        } else {
            remediation::lookup_fix(&f.quick_fix_id)
                .map(|(spec, _)| {
                    remediation::is_applicable_for_platform(spec, is_entware, is_keenetic)
                        && remediation::is_applicable_for_edition(spec)
                })
                .unwrap_or_else(|| diagnostics::is_known_quick_fix(&f.quick_fix_id))
        };
        let actionable = diagnostics::is_known_quick_fix(&f.quick_fix_id) && applicable;
        let risk = if actionable {
            remediation::risk_tier_str(&f.quick_fix_id)
        } else {
            "advisory"
        };
        steps.push(json!({
            "fix_id": f.quick_fix_id,
            "label": f.quick_fix_label,
            "reason": f.title,
            "risk_tier": risk,
            "advisory_only": !actionable,
        }));
    }
    (root_cause, steps)
}

fn extract_openai_message_text(msg: &Value) -> String {
    if let Some(s) = msg.get("content").and_then(Value::as_str)
        && !s.trim().is_empty()
    {
        return s.to_string();
    }
    if let Some(parts) = msg.get("content").and_then(Value::as_array) {
        let joined = parts
            .iter()
            .filter_map(|item| {
                item.as_str()
                    .or_else(|| item.get("text").and_then(Value::as_str))
            })
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if !joined.is_empty() {
            return joined;
        }
    }
    for key in ["reasoning_content", "reasoning"] {
        if let Some(s) = msg.get(key).and_then(Value::as_str)
            && !s.trim().is_empty()
        {
            return s.to_string();
        }
    }
    String::new()
}

fn parse_openai_tool_arguments(raw: Option<&Value>) -> Value {
    match raw {
        Some(Value::Object(map)) => Value::Object(map.clone()),
        Some(Value::String(s)) => serde_json::from_str::<Value>(s).unwrap_or_else(|_| json!({})),
        _ => json!({}),
    }
}

async fn gather_single_shot_supplement(core: &Arc<CoreManager>) -> String {
    let flight = core
        .get_core_flight_query(true, None, None, None, None, None, 5)
        .await
        .ok()
        .map(|v| crypto_gen::redact_json_value(&v));
    let anomalies = core
        .get_core_anomalies()
        .await
        .ok()
        .map(|v| crypto_gen::redact_json_value(&v));
    let logs = core
        .get_core_recent_logs("warn", 15)
        .await
        .ok()
        .map(|v| crypto_gen::redact_json_value(&v));

    let supplement = json!({
        "flight_failures_top5": flight.unwrap_or(Value::Null),
        "anomalies": anomalies.unwrap_or(Value::Null),
        "recent_logs_last15": logs.unwrap_or(Value::Null),
    });
    truncate_utf8_bytes(
        serde_json::to_string(&supplement).unwrap_or_default(),
        MAX_TOOL_OUTPUT_BYTES,
    )
}

async fn post_openai_chat_with_temp_fallback(
    target: &ProviderTarget,
    auth_headers: &[(String, String)],
    messages: &[Value],
) -> anyhow::Result<(u16, String)> {
    let req_with_temp = json!({
        "model": target.model,
        "messages": messages,
        "temperature": target.temperature,
        "max_tokens": target.max_tokens,
    });
    let (status, resp_raw) = post_json_via_curl(
        &target.url,
        auth_headers,
        &req_with_temp,
        target.timeout_secs,
    )
    .await?;
    if status == 400 {
        let req_no_temp = json!({
            "model": target.model,
            "messages": messages,
            "max_tokens": target.max_tokens,
        });
        return post_json_via_curl(&target.url, auth_headers, &req_no_temp, target.timeout_secs)
            .await;
    }
    Ok((status, resp_raw))
}

async fn run_openai_compat_loop(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    target: &ProviderTarget,
    system_prompt: &str,
    user_messages: &[Value],
    tool_trace: &mut Vec<Value>,
) -> anyhow::Result<(String, &'static str)> {
    let auth_headers = build_auth_headers(target);
    let mut messages = Vec::with_capacity(user_messages.len() + 1);
    messages.push(json!({ "role": "system", "content": system_prompt }));
    messages.extend(user_messages.iter().cloned());
    let base_len = messages.len();
    let tools = tool_definitions_openai();

    for step in 0..MAX_TOOL_STEPS {
        let req_payload = json!({
            "model": target.model,
            "messages": messages,
            "tools": tools,
            "tool_choice": "auto",
            "temperature": target.temperature,
            "max_tokens": target.max_tokens,
        });
        let (status, resp_raw) = post_json_via_curl(
            &target.url,
            &auth_headers,
            &req_payload,
            target.timeout_secs,
        )
        .await?;
        if status >= 400 {
            if step == 0 {
                let mut fallback_msgs = messages[..base_len].to_vec();
                let supp = gather_single_shot_supplement(core).await;
                if let Some(last) = fallback_msgs.last_mut()
                    && let Some(content) = last.get("content").and_then(Value::as_str)
                {
                    let enriched = format!("{content}\n\nДополнительный срез телеметрии:\n{supp}");
                    *last = json!({ "role": "user", "content": enriched });
                }
                return run_openai_single_shot(target, &auth_headers, &fallback_msgs).await;
            }
            anyhow::bail!(
                "HTTP {status} от LLM: {}",
                crypto_gen::redact_string(&resp_raw)
            );
        }

        let resp_json: Value = serde_json::from_str(&resp_raw)
            .map_err(|e| anyhow::anyhow!("Некорректный JSON от LLM: {e}"))?;
        let Some(choice_msg) = resp_json.pointer("/choices/0/message").cloned() else {
            anyhow::bail!("В ответе LLM отсутствует choices[0].message");
        };

        if let Some(tool_calls) = choice_msg.get("tool_calls").and_then(Value::as_array)
            && !tool_calls.is_empty()
        {
            messages.push(choice_msg.clone());
            for tc in tool_calls {
                let call_id = tc.get("id").and_then(Value::as_str).unwrap_or("call_0");
                let tool_name = tc
                    .pointer("/function/name")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let parsed_args = parse_openai_tool_arguments(tc.pointer("/function/arguments"));
                let t0 = Instant::now();
                let (result, summary) =
                    Box::pin(execute_readonly_tool(state, core, tool_name, &parsed_args)).await;
                let dur_ms = u64::try_from(t0.elapsed().as_millis()).unwrap_or(0);
                tool_trace.push(json!({
                    "step": step + 1,
                    "tool": tool_name,
                    "arguments": crypto_gen::redact_json_value(&parsed_args),
                    "duration_ms": dur_ms,
                    "summary": summary,
                }));
                messages.push(json!({
                    "role": "tool",
                    "tool_call_id": call_id,
                    "content": format_tool_result_string(&result),
                }));
            }
            continue;
        }

        let content = extract_openai_message_text(&choice_msg);
        if content.trim().is_empty() {
            anyhow::bail!("LLM вернул пустой ответ");
        }
        return Ok((content, "llm_agent"));
    }

    let (status, resp_raw) =
        post_openai_chat_with_temp_fallback(target, &auth_headers, &messages).await?;
    if status >= 400 {
        anyhow::bail!(
            "HTTP {status} на финальном шаге LLM: {}",
            crypto_gen::redact_string(&resp_raw)
        );
    }
    let resp_json: Value = serde_json::from_str(&resp_raw)?;
    let content = resp_json
        .pointer("/choices/0/message")
        .map(extract_openai_message_text)
        .unwrap_or_default();
    anyhow::ensure!(
        !content.trim().is_empty(),
        "LLM вернул пустой ответ на финальном шаге"
    );
    Ok((content, "llm_agent"))
}

async fn run_openai_single_shot(
    target: &ProviderTarget,
    auth_headers: &[(String, String)],
    base_messages: &[Value],
) -> anyhow::Result<(String, &'static str)> {
    let (status, resp_raw) =
        post_openai_chat_with_temp_fallback(target, auth_headers, base_messages).await?;
    if status >= 400 {
        anyhow::bail!(
            "HTTP {status} от LLM: {}",
            crypto_gen::redact_string(&resp_raw)
        );
    }
    let resp_json: Value = serde_json::from_str(&resp_raw)?;
    let content = resp_json
        .pointer("/choices/0/message")
        .map(extract_openai_message_text)
        .unwrap_or_default();
    anyhow::ensure!(!content.trim().is_empty(), "Пустой single-shot ответ LLM");
    Ok((content, "llm_single_shot"))
}

fn extract_anthropic_text(resp_json: &Value) -> String {
    resp_json["content"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

async fn run_anthropic_loop(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    target: &ProviderTarget,
    system_prompt: &str,
    user_messages: &[Value],
    tool_trace: &mut Vec<Value>,
) -> anyhow::Result<(String, &'static str)> {
    let auth_headers = build_auth_headers(target);
    let mut messages = user_messages.to_vec();
    let base_len = messages.len();
    let tools: Vec<Value> = tool_definitions_openai()
        .into_iter()
        .map(|t| {
            json!({
                "name": t["function"]["name"],
                "description": t["function"]["description"],
                "input_schema": t["function"]["parameters"],
            })
        })
        .collect();

    for step in 0..MAX_TOOL_STEPS {
        let req_payload = json!({
            "model": target.model,
            "max_tokens": target.max_tokens,
            "temperature": target.temperature,
            "system": system_prompt,
            "tools": tools,
            "messages": messages,
        });
        let (status, resp_raw) = post_json_via_curl(
            &target.url,
            &auth_headers,
            &req_payload,
            target.timeout_secs,
        )
        .await?;
        if status >= 400 {
            if step == 0 {
                let mut fallback_msgs = messages[..base_len].to_vec();
                let supp = gather_single_shot_supplement(core).await;
                if let Some(last) = fallback_msgs.last_mut()
                    && let Some(content) = last.get("content").and_then(Value::as_str)
                {
                    let enriched = format!("{content}\n\nДополнительный срез телеметрии:\n{supp}");
                    *last = json!({ "role": "user", "content": enriched });
                }
                let ss = json!({
                    "model": target.model,
                    "max_tokens": target.max_tokens,
                    "temperature": target.temperature,
                    "system": system_prompt,
                    "messages": fallback_msgs,
                });
                let (st2, raw2) =
                    post_json_via_curl(&target.url, &auth_headers, &ss, target.timeout_secs)
                        .await?;
                if st2 >= 400 {
                    anyhow::bail!("HTTP {st2} от Anthropic");
                }
                let v2: Value = serde_json::from_str(&raw2)?;
                let txt = extract_anthropic_text(&v2);
                anyhow::ensure!(!txt.trim().is_empty(), "Пустой single-shot ответ Anthropic");
                return Ok((txt, "llm_single_shot"));
            }
            anyhow::bail!("HTTP {status} от Anthropic");
        }

        let v: Value = serde_json::from_str(&resp_raw)?;
        let content_blocks = v["content"].as_array().cloned().unwrap_or_default();
        let tool_uses: Vec<&Value> = content_blocks
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use"))
            .collect();

        if !tool_uses.is_empty() {
            messages.push(json!({ "role": "assistant", "content": content_blocks }));
            let mut results = Vec::new();
            for tu in tool_uses {
                let id = tu.get("id").and_then(Value::as_str).unwrap_or("tu_0");
                let name = tu.get("name").and_then(Value::as_str).unwrap_or("");
                let args = tu.get("input").cloned().unwrap_or_else(|| json!({}));
                let t0 = Instant::now();
                let (res, summary) =
                    Box::pin(execute_readonly_tool(state, core, name, &args)).await;
                let dur_ms = u64::try_from(t0.elapsed().as_millis()).unwrap_or(0);
                tool_trace.push(json!({
                    "step": step + 1,
                    "tool": name,
                    "arguments": crypto_gen::redact_json_value(&args),
                    "duration_ms": dur_ms,
                    "summary": summary,
                }));
                results.push(json!({
                    "type": "tool_result",
                    "tool_use_id": id,
                    "content": format_tool_result_string(&res),
                }));
            }
            messages.push(json!({ "role": "user", "content": results }));
            continue;
        }

        let text = extract_anthropic_text(&v);
        anyhow::ensure!(!text.trim().is_empty(), "Anthropic вернул пустой ответ");
        return Ok((text, "llm_agent"));
    }

    // Final synthesis call with tools kept and tool_choice=none (required by Anthropic when tool_use/tool_result appear in history)
    let synth = json!({
        "model": target.model,
        "max_tokens": target.max_tokens,
        "temperature": target.temperature,
        "system": system_prompt,
        "tools": tools,
        "tool_choice": { "type": "none" },
        "messages": messages,
    });
    let (status, resp_raw) =
        post_json_via_curl(&target.url, &auth_headers, &synth, target.timeout_secs).await?;
    if status >= 400 {
        anyhow::bail!("HTTP {status} на финальном шаге Anthropic");
    }
    let v: Value = serde_json::from_str(&resp_raw)?;
    let text = extract_anthropic_text(&v);
    anyhow::ensure!(
        !text.trim().is_empty(),
        "Anthropic вернул пустой ответ на финальном шаге"
    );
    Ok((text, "llm_agent"))
}

fn to_gemini_contents(messages: &[Value]) -> Vec<Value> {
    messages
        .iter()
        .map(|m| {
            let role = if m.get("role").and_then(Value::as_str) == Some("assistant") {
                "model"
            } else {
                "user"
            };
            let text = m.get("content").and_then(Value::as_str).unwrap_or("");
            json!({
                "role": role,
                "parts": [{ "text": text }]
            })
        })
        .collect()
}

fn normalize_chat_role_alternation(raw: Vec<Value>) -> Vec<Value> {
    let mut normalized: Vec<Value> = Vec::new();
    for msg in raw {
        let role = msg.get("role").and_then(Value::as_str).unwrap_or("");
        let content = msg.get("content").and_then(Value::as_str).unwrap_or("");
        if role != "user" && role != "assistant" {
            continue;
        }
        if normalized.is_empty() && role == "assistant" {
            continue;
        }
        if let Some(last) = normalized.last_mut()
            && last.get("role").and_then(Value::as_str) == Some(role)
        {
            let prev = last.get("content").and_then(Value::as_str).unwrap_or("");
            let merged = if prev.is_empty() {
                content.to_string()
            } else if content.is_empty() {
                prev.to_string()
            } else {
                format!("{prev}\n\n{content}")
            };
            *last = json!({ "role": role, "content": merged });
            continue;
        }
        normalized.push(json!({ "role": role, "content": content }));
    }
    normalized
}

fn extract_gemini_text(resp_json: &Value) -> String {
    resp_json
        .pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

async fn run_gemini_loop(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    target: &ProviderTarget,
    system_prompt: &str,
    user_messages: &[Value],
    tool_trace: &mut Vec<Value>,
) -> anyhow::Result<(String, &'static str)> {
    let auth_headers = build_auth_headers(target);
    let mut contents = to_gemini_contents(user_messages);
    let base_len = contents.len();
    let gen_cfg = json!({
        "temperature": target.temperature,
        "maxOutputTokens": target.max_tokens,
    });
    let decls: Vec<Value> = tool_definitions_openai()
        .into_iter()
        .map(|t| {
            json!({
                "name": t["function"]["name"],
                "description": t["function"]["description"],
                "parameters": t["function"]["parameters"],
            })
        })
        .collect();

    for step in 0..MAX_TOOL_STEPS {
        let payload = json!({
            "systemInstruction": { "parts": [{ "text": system_prompt }] },
            "generationConfig": gen_cfg,
            "tools": [{ "functionDeclarations": decls }],
            "contents": contents,
        });
        let (status, resp_raw) =
            post_json_via_curl(&target.url, &auth_headers, &payload, target.timeout_secs).await?;
        if status >= 400 {
            if step == 0 {
                let mut fallback_contents = contents[..base_len].to_vec();
                let supp = gather_single_shot_supplement(core).await;
                if let Some(last) = fallback_contents.last_mut()
                    && let Some(text) = last.pointer("/parts/0/text").and_then(Value::as_str)
                {
                    let enriched = format!("{text}\n\nДополнительный срез телеметрии:\n{supp}");
                    *last = json!({ "role": "user", "parts": [{ "text": enriched }] });
                }
                let ss = json!({
                    "systemInstruction": { "parts": [{ "text": system_prompt }] },
                    "generationConfig": gen_cfg,
                    "contents": fallback_contents,
                });
                let (st2, raw2) =
                    post_json_via_curl(&target.url, &auth_headers, &ss, target.timeout_secs)
                        .await?;
                if st2 >= 400 {
                    anyhow::bail!("HTTP {st2} от Gemini");
                }
                let v2: Value = serde_json::from_str(&raw2)?;
                let txt = extract_gemini_text(&v2);
                anyhow::ensure!(!txt.trim().is_empty(), "Пустой single-shot ответ Gemini");
                return Ok((txt, "llm_single_shot"));
            }
            anyhow::bail!("HTTP {status} от Gemini");
        }
        let v: Value = serde_json::from_str(&resp_raw)?;
        let parts = v
            .pointer("/candidates/0/content/parts")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let fn_calls: Vec<&Value> = parts
            .iter()
            .filter(|p| p.get("functionCall").is_some())
            .collect();
        if !fn_calls.is_empty() {
            contents.push(json!({ "role": "model", "parts": parts }));
            let mut fn_resps = Vec::new();
            for fc_part in fn_calls {
                let fc = &fc_part["functionCall"];
                let name = fc.get("name").and_then(Value::as_str).unwrap_or("");
                let args = fc.get("args").cloned().unwrap_or_else(|| json!({}));
                let t0 = Instant::now();
                let (res, summary) =
                    Box::pin(execute_readonly_tool(state, core, name, &args)).await;
                let dur_ms = u64::try_from(t0.elapsed().as_millis()).unwrap_or(0);
                tool_trace.push(json!({
                    "step": step + 1,
                    "tool": name,
                    "arguments": crypto_gen::redact_json_value(&args),
                    "duration_ms": dur_ms,
                    "summary": summary,
                }));
                let truncated_res = format_tool_result_string(&res);
                let resp_obj = serde_json::from_str::<Value>(&truncated_res)
                    .unwrap_or_else(|_| json!({ "output": truncated_res }));
                fn_resps.push(json!({
                    "functionResponse": {
                        "name": name,
                        "response": resp_obj,
                    }
                }));
            }
            contents.push(json!({ "role": "user", "parts": fn_resps }));
            continue;
        }
        let text = extract_gemini_text(&v);
        anyhow::ensure!(!text.trim().is_empty(), "Gemini вернул пустой ответ");
        return Ok((text, "llm_agent"));
    }

    // Final synthesis call with tools kept and functionCallingConfig.mode=NONE after MAX_TOOL_STEPS
    let synth = json!({
        "systemInstruction": { "parts": [{ "text": system_prompt }] },
        "generationConfig": gen_cfg,
        "tools": [{ "functionDeclarations": decls }],
        "toolConfig": { "functionCallingConfig": { "mode": "NONE" } },
        "contents": contents,
    });
    let (status, resp_raw) =
        post_json_via_curl(&target.url, &auth_headers, &synth, target.timeout_secs).await?;
    if status >= 400 {
        anyhow::bail!("HTTP {status} на финальном шаге Gemini");
    }
    let v: Value = serde_json::from_str(&resp_raw)?;
    let text = extract_gemini_text(&v);
    anyhow::ensure!(
        !text.trim().is_empty(),
        "Gemini вернул пустой ответ на финальном шаге"
    );
    Ok((text, "llm_agent"))
}

struct AiDoctorTelemetrySnapshot {
    core_running: bool,
    core_pid: Option<u32>,
    core_rss_bytes: u64,
    core_pressure_level: String,
    core_fd_open: u64,
    core_fd_limit: u64,
    wan_healthy: bool,
    wan_probe_ms: u64,
    dns_healthy: bool,
    dns_probe_ms: u64,
    fakeip_v4_used: u64,
    fakeip_v4_cap: u64,
    fakeip_evictions: u64,
    udp_nat_active: u64,
    udp_nat_evictions: u64,
    config_drift: bool,
    outbound_health: Vec<crate::store::OutboundHealthEntry>,
    recent_flight_failures: usize,
    anomalies_count: usize,
}

impl AiDoctorTelemetrySnapshot {
    fn from_live(live: &crate::store::LiveTelemetry) -> Self {
        Self {
            core_running: live.core_running,
            core_pid: live.core_pid,
            core_rss_bytes: live.core_rss_bytes,
            core_pressure_level: live.core_pressure_level.clone(),
            core_fd_open: live.core_fd_open,
            core_fd_limit: live.core_fd_limit,
            wan_healthy: live.wan_healthy,
            wan_probe_ms: live.wan_probe_ms,
            dns_healthy: live.dns_healthy,
            dns_probe_ms: live.dns_probe_ms,
            fakeip_v4_used: live.fakeip_v4_used,
            fakeip_v4_cap: live.fakeip_v4_cap,
            fakeip_evictions: live.fakeip_evictions,
            udp_nat_active: live.udp_nat_active,
            udp_nat_evictions: live.udp_nat_evictions,
            config_drift: live.config_drift,
            outbound_health: live.outbound_health.clone(),
            recent_flight_failures: live.recent_flight_failures,
            anomalies_count: live.anomalies_count,
        }
    }
}

async fn invoke_provider_loop(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    target: &ProviderTarget,
    system_prompt: &str,
    user_messages: &[Value],
    tool_trace: &mut Vec<Value>,
) -> anyhow::Result<(String, &'static str)> {
    match target.kind {
        ProviderKind::OpenAiCompat => {
            Box::pin(run_openai_compat_loop(
                state,
                core,
                target,
                system_prompt,
                user_messages,
                tool_trace,
            ))
            .await
        }
        ProviderKind::Anthropic => {
            Box::pin(run_anthropic_loop(
                state,
                core,
                target,
                system_prompt,
                user_messages,
                tool_trace,
            ))
            .await
        }
        ProviderKind::Gemini => {
            Box::pin(run_gemini_loop(
                state,
                core,
                target,
                system_prompt,
                user_messages,
                tool_trace,
            ))
            .await
        }
    }
}

/// Public AI Doctor v4 entry point used by `/api/diagnostics/ai-doctor` and Telegram bot.
pub async fn run_ai_doctor_v4(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    user_query: Option<&str>,
) -> Value {
    run_ai_doctor_v4_with_report(state, core, user_query, None)
        .await
        .0
}

/// Internal testable AI Doctor v4 entry point allowing custom HTTP endpoint override for mock tests.
#[cfg(test)]
pub async fn run_ai_doctor_v4_with_endpoint(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    user_query: Option<&str>,
    endpoint_override: Option<&str>,
) -> Value {
    run_ai_doctor_v4_with_report(state, core, user_query, endpoint_override)
        .await
        .0
}

/// Run AI Doctor v4 and return both the serialized payload and the precomputed local `DoctorReport`.
pub async fn run_ai_doctor_v4_with_report(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    user_query: Option<&str>,
    endpoint_override: Option<&str>,
) -> (Value, DoctorReport) {
    Box::pin(diagnostics::refresh_live_telemetry(state, core)).await;
    let report = Box::pin(diagnostics::run_local_doctor_with_core(state, core)).await;
    let (store_snap, target) = {
        let d = state.data.read().await;
        let t = resolve_provider_target(&d, endpoint_override);
        (Box::new(d.clone()), t)
    };
    let store_summary = build_store_summary(&store_snap);
    let live = {
        let live = state.live.read().await;
        AiDoctorTelemetrySnapshot::from_live(&live)
    };
    let live_outbound_tags: Vec<String> =
        live.outbound_health.iter().map(|e| e.tag.clone()).collect();
    let sys = sys_info::collect_host_info();
    let query_str = user_query
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Проведи причинную диагностику маршрутизации, DNS и узлов роутера");

    let rag_hits = if target.enable_rag {
        diagnostics::search_knowledge_docs(query_str)
    } else {
        Vec::new()
    };
    let incidents = diagnostics::load_incidents();
    let similar_incidents: Vec<Value> = incidents
        .iter()
        .rev()
        .take(5)
        .filter_map(|i| crate::store::to_json_value_via_compact(i).ok())
        .collect();

    #[cfg(feature = "warp-auto")]
    let warp_auto_status = crate::warp_auto::get_public_status(state, None).await;
    #[cfg(not(feature = "warp-auto"))]
    let warp_auto_status = Value::Null;
    #[cfg(feature = "monitoring-full")]
    let dns_path_val = report
        .dns_path
        .as_ref()
        .and_then(|p| serde_json::to_value(p).ok())
        .unwrap_or(Value::Null);
    #[cfg(not(feature = "monitoring-full"))]
    let dns_path_val = Value::Null;

    let redacted_context = crypto_gen::redact_json_value(&json!({
        "platform_info": {
            "platform": sys.platform,
            "is_entware": crate::platform::is_entware(),
            "is_keenetic": crate::platform::is_keenetic(),
            "firewall_backend": sys.firewall_backend,
            "storage_kind": sys.storage_kind,
            "storage_fs": sys.storage_fs,
            "storage_mount": sys.storage_mount,
            "runtime_tmpfs_ok": sys.runtime_tmpfs_ok,
        },
        "store_summary": store_summary,
        "doctor_summary": report.summary,
        "healthy": report.healthy,
        "root_causes": report.root_causes,
        "pipeline_nodes": report.pipeline_nodes,
        "subsystems": compact_subsystems(&report.subsystems),
        "dns_path": dns_path_val,
        "findings": report.findings,
        "warp_auto": warp_auto_status,
        "telemetry": {
            "core_running": live.core_running,
            "core_rss_bytes": live.core_rss_bytes,
            "core_pressure_level": live.core_pressure_level,
            "core_fd_open": live.core_fd_open,
            "core_fd_limit": live.core_fd_limit,
            "wan_healthy": live.wan_healthy,
            "wan_probe_ms": live.wan_probe_ms,
            "dns_healthy": live.dns_healthy,
            "dns_probe_ms": live.dns_probe_ms,
            "fakeip_v4_used": live.fakeip_v4_used,
            "fakeip_v4_cap": live.fakeip_v4_cap,
            "fakeip_evictions": live.fakeip_evictions,
            "udp_nat_active": live.udp_nat_active,
            "udp_nat_evictions": live.udp_nat_evictions,
            "config_drift": live.config_drift,
            "outbound_health": live.outbound_health,
            "recent_flight_failures": live.recent_flight_failures,
            "anomalies_count": live.anomalies_count,
        },
        "rag_hits": rag_hits,
        "recent_incidents": similar_incidents,
    }));

    let mut tool_trace: Vec<Value> = Vec::new();
    let mut llm_error: Option<String> = None;
    let mut mode = "local_fallback";
    let mut root_cause = String::new();
    let mut confidence = 0.0f64;
    let mut analysis_text = String::new();
    let mut remediation_plan: Vec<Value> = Vec::new();
    let mut parsed_json_ok = false;

    if !target.enable_ai_doctor && endpoint_override.is_none() {
        llm_error = Some(if target.lang_en {
            "AI Doctor is disabled in settings (enable_ai_doctor = false)".to_string()
        } else {
            "ИИ-доктор отключён в настройках (enable_ai_doctor = false)".to_string()
        });
    } else if target.key_required && target.api_key.is_empty() {
        llm_error = Some(format!(
            "API-ключ для провайдера '{}' не задан; использован локальный инженерный анализ",
            target.provider_name
        ));
    } else {
        let sys_prompt = system_prompt_for_lang(target.lang_en, &store_summary, false);
        let user_msg = format!(
            "Запрос: {}\n\nТекущий обезличенный диагностический контекст:\n{}",
            crypto_gen::redact_string(query_str),
            serde_json::to_string_pretty(&redacted_context).unwrap_or_default()
        );
        let user_messages = vec![json!({ "role": "user", "content": user_msg })];

        match invoke_provider_loop(
            state,
            core,
            &target,
            &sys_prompt,
            &user_messages,
            &mut tool_trace,
        )
        .await
        {
            Ok((raw_text, used_mode)) => {
                mode = used_mode;
                if let Some(parsed) = extract_json_object_from_text(&raw_text) {
                    parsed_json_ok = true;
                    root_cause = parsed
                        .get("root_cause")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    confidence = parsed
                        .get("confidence")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.8)
                        .clamp(0.0, 1.0);
                    analysis_text = parsed
                        .get("analysis")
                        .and_then(Value::as_str)
                        .unwrap_or(&raw_text)
                        .to_string();
                    remediation_plan = validate_remediation_steps(
                        parsed.get("remediation_plan").and_then(Value::as_array),
                        &store_snap,
                        &live_outbound_tags,
                    );
                } else {
                    analysis_text = raw_text;
                }
            }
            Err(e) => {
                llm_error = Some(crypto_gen::redact_string(&e.to_string()));
            }
        }
    }

    if mode == "local_fallback" {
        let (rc, steps) = fallback_plan_from_report(&report);
        root_cause = rc;
        confidence = if report.findings.is_empty() {
            0.95
        } else {
            0.85
        };
        remediation_plan = steps;

        let mem_mb = live.core_rss_bytes as f64 / (1024.0 * 1024.0);
        let fw_label =
            if crate::platform::firewall_kind() == crate::platform::FirewallKind::Iptables {
                "iptables"
            } else {
                "nftables"
            };
        let findings_md = if report.findings.is_empty() {
            format!(
                "Критических сбоев не выявлено. Pipeline WAN -> Часы -> Бинарник -> Ядро -> Конфиг -> {fw_label} -> DNS -> Узлы согласован."
            )
        } else {
            report
                .findings
                .iter()
                .map(|f| {
                    let prefix = if let Some(ref sup) = f.suppressed_by {
                        format!("[ПОДАВЛЕНО: {sup}]")
                    } else if f.root_cause {
                        "[ПЕРВОПРИЧИНА]".to_string()
                    } else {
                        format!("[{}]", f.severity.to_uppercase())
                    };
                    format!("- **{prefix}** {}: {}", f.title, f.detail)
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
        analysis_text = format!(
            "### Инженерный отчёт AI Doctor (локальный режим)\n\n\
             - **Ядро `tachyon-core`**: {} (PID: {}, RSS: {:.2} МБ, давление: `{}`)\n\
             - **Канал WAN / DNS**: WAN={} ({} мс) · DNS={} ({} мс, FakeIP {}/{})\n\
             - **Первопричина**: {}\n\
             - **Запрос**: _{}_\n\n\
             #### Результаты анализа подсистем\n\
             {}\n",
            if live.core_running {
                "РАБОТАЕТ"
            } else {
                "ОСТАНОВЛЕНО"
            },
            live.core_pid
                .map(|p| p.to_string())
                .unwrap_or_else(|| "-".to_string()),
            mem_mb,
            if live.core_pressure_level.is_empty() {
                "normal"
            } else {
                &live.core_pressure_level
            },
            if live.wan_healthy { "OK" } else { "ERR" },
            live.wan_probe_ms,
            if live.dns_healthy { "OK" } else { "ERR" },
            live.dns_probe_ms,
            live.fakeip_v4_used,
            live.fakeip_v4_cap,
            root_cause,
            crypto_gen::redact_string(query_str),
            findings_md,
        );
    } else if root_cause.is_empty() || (!parsed_json_ok && !report.findings.is_empty()) {
        let (rc, steps) = fallback_plan_from_report(&report);
        if root_cause.is_empty() {
            root_cause = rc;
        }
        if !parsed_json_ok && remediation_plan.is_empty() && !report.findings.is_empty() {
            remediation_plan = steps;
        }
    }

    let recommendations: Vec<Value> = remediation_plan
        .iter()
        .filter(|s| {
            !s.get("advisory_only")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        })
        .cloned()
        .collect();
    let redacted_analysis = crypto_gen::redact_string(&analysis_text);
    let payload = json!({
        "ok": true,
        "success": true,
        "completed": true,
        "running": false,
        "status": "completed",
        "mode": mode,
        "provider": target.provider_name,
        "model": target.model,
        "model_adjusted": target.model_adjusted,
        "healthy": report.healthy,
        "root_cause": crypto_gen::redact_string(&root_cause),
        "confidence": confidence,
        "analysis": redacted_analysis,
        "report": redacted_analysis,
        "pipeline_nodes": report.pipeline_nodes,
        "tool_trace": tool_trace,
        "remediation_plan": remediation_plan,
        "recommendations": recommendations,
        "similar_incidents": similar_incidents,
        "rag_docs": rag_hits,
        "llm_error": llm_error,
        "system": {
            "hostname": sys.router_model,
            "platform": sys.platform,
            "firewall_backend": sys.firewall_backend,
            "storage_kind": sys.storage_kind,
            "storage_fs": sys.storage_fs,
            "storage_mount": sys.storage_mount,
            "runtime_tmpfs_ok": sys.runtime_tmpfs_ok,
            "mem_available_bytes": sys.mem_total_bytes.saturating_sub(sys.mem_used_bytes),
            "mem_total_bytes": sys.mem_total_bytes
        }
    });
    save_ai_doctor_last_cache(&payload);
    (payload, report)
}

/// Lightweight conversational endpoint (`POST /api/diagnostics/ai-chat`).
/// Uses cached last Doctor report + compact `store_summary` + read-only tools without re-running full Doctor.
pub async fn run_ai_chat(state: &Arc<AppState>, core: &Arc<CoreManager>, val: &Value) -> Value {
    run_ai_chat_with_endpoint(state, core, val, None).await
}

#[cfg_attr(not(test), allow(dead_code))]
pub(crate) async fn run_ai_chat_with_endpoint(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    val: &Value,
    endpoint_override: Option<&str>,
) -> Value {
    let raw_message = val
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if raw_message.is_empty() {
        return json!({
            "ok": false,
            "error": "Пустое сообщение чата",
            "answer": "",
            "remediation_plan": [],
            "tool_trace": [],
        });
    }
    let message = truncate_chars(&crypto_gen::redact_string(raw_message), MAX_CHAT_MSG_CHARS);

    let (store_snap, target) = {
        let d = state.data.read().await;
        let t = resolve_provider_target(&d, endpoint_override);
        (Box::new(d.clone()), t)
    };
    let store_summary = build_store_summary(&store_snap);
    let live = {
        let l = state.live.read().await;
        AiDoctorTelemetrySnapshot::from_live(&l)
    };
    let live_outbound_tags: Vec<String> =
        live.outbound_health.iter().map(|e| e.tag.clone()).collect();
    let cached_report = load_cached_doctor_summary();
    let rag_hits = if target.enable_rag {
        diagnostics::search_knowledge_docs(&message)
    } else {
        Vec::new()
    };

    let chat_context = crypto_gen::redact_json_value(&json!({
        "store_summary": store_summary,
        "cached_doctor_report": cached_report,
        "telemetry": {
            "core_running": live.core_running,
            "core_rss_bytes": live.core_rss_bytes,
            "wan_healthy": live.wan_healthy,
            "dns_healthy": live.dns_healthy,
            "config_drift": live.config_drift,
            "recent_flight_failures": live.recent_flight_failures,
            "anomalies_count": live.anomalies_count,
        },
        "rag_hits": rag_hits,
    }));

    let mut user_messages: Vec<Value> = Vec::new();
    if let Some(history) = val.get("history").and_then(Value::as_array) {
        let start = history.len().saturating_sub(MAX_CHAT_HISTORY_LEN);
        for item in &history[start..] {
            let role = item.get("role").and_then(Value::as_str).unwrap_or("");
            if role != "user" && role != "assistant" {
                continue;
            }
            let content = item
                .get("content")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if content.is_empty() {
                continue;
            }
            user_messages.push(json!({
                "role": role,
                "content": truncate_chars(&crypto_gen::redact_string(content), MAX_CHAT_MSG_CHARS),
            }));
        }
    }
    let current_user_turn = format!(
        "{message}\n\nКонтекст роутера (обезличенный):\n{}",
        serde_json::to_string(&chat_context).unwrap_or_default()
    );
    user_messages.push(json!({ "role": "user", "content": current_user_turn }));
    let user_messages = normalize_chat_role_alternation(user_messages);

    let mut tool_trace: Vec<Value> = Vec::new();
    let mut llm_error: Option<String> = None;
    let mut mode = "local_fallback";
    let mut answer = String::new();
    let mut remediation_plan: Vec<Value> = Vec::new();

    if !target.enable_ai_doctor && endpoint_override.is_none() {
        llm_error = Some(if target.lang_en {
            "AI Doctor is disabled in settings (enable_ai_doctor = false)".to_string()
        } else {
            "ИИ-доктор отключён в настройках (enable_ai_doctor = false)".to_string()
        });
    } else if target.key_required && target.api_key.is_empty() {
        llm_error = Some(format!(
            "API-ключ для провайдера '{}' не задан",
            target.provider_name
        ));
    } else {
        let sys_prompt = system_prompt_for_lang(target.lang_en, &store_summary, true);
        match invoke_provider_loop(
            state,
            core,
            &target,
            &sys_prompt,
            &user_messages,
            &mut tool_trace,
        )
        .await
        {
            Ok((raw_text, used_mode)) => {
                mode = used_mode;
                if let Some(parsed) = extract_json_object_from_text(&raw_text) {
                    answer = parsed
                        .get("analysis")
                        .or_else(|| parsed.get("answer"))
                        .and_then(Value::as_str)
                        .unwrap_or(&raw_text)
                        .to_string();
                    remediation_plan = validate_remediation_steps(
                        parsed.get("remediation_plan").and_then(Value::as_array),
                        &store_snap,
                        &live_outbound_tags,
                    );
                } else {
                    answer = raw_text;
                }
            }
            Err(e) => {
                llm_error = Some(crypto_gen::redact_string(&e.to_string()));
            }
        }
    }

    if mode == "local_fallback" {
        let err_note = llm_error.as_deref().unwrap_or("LLM недоступен");
        answer = format!(
            "Локальный ответ (LLM не ответил: {err_note}): ядро `tachyon-core` {}, WAN={}, DNS={}.",
            if live.core_running {
                "работает"
            } else {
                "остановлено"
            },
            if live.wan_healthy { "OK" } else { "ERR" },
            if live.dns_healthy { "OK" } else { "ERR" },
        );
    }

    json!({
        "ok": true,
        "mode": mode,
        "answer": crypto_gen::redact_string(&answer),
        "remediation_plan": remediation_plan,
        "tool_trace": tool_trace,
        "provider": target.provider_name,
        "model": target.model,
        "model_adjusted": target.model_adjusted,
        "llm_error": llm_error,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn read_http_request_body(stream: &mut tokio::net::TcpStream) -> String {
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let mut content_len = 0usize;
        let mut header_end = None;
        while let Ok(n) = stream.read(&mut tmp).await {
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
            if header_end.is_none()
                && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
            {
                header_end = Some(pos + 4);
                let hdr = String::from_utf8_lossy(&buf[..pos]);
                for line in hdr.lines() {
                    if let Some((k, v)) = line.split_once(':')
                        && k.trim().eq_ignore_ascii_case("content-length")
                    {
                        content_len = v.trim().parse().unwrap_or(0);
                    }
                }
            }
            if let Some(he) = header_end
                && buf.len() >= he + content_len
            {
                break;
            }
        }
        String::from_utf8_lossy(&buf)
            .split_once("\r\n\r\n")
            .map(|(_, b)| b.to_string())
            .unwrap_or_default()
    }

    async fn write_json_response(stream: &mut tokio::net::TcpStream, body: &Value) {
        let body_str = body.to_string();
        let http_resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body_str.len(),
            body_str
        );
        let _ = stream.write_all(http_resp.as_bytes()).await;
    }

    #[test]
    fn ai_doctor_telemetry_snapshot_preserves_report_fields() {
        let mut live = crate::store::LiveTelemetry {
            core_running: true,
            core_pid: Some(4321),
            core_rss_bytes: 12_345,
            core_pressure_level: "elevated".to_string(),
            core_fd_open: 12,
            core_fd_limit: 1024,
            wan_healthy: true,
            wan_probe_ms: 25,
            dns_healthy: false,
            dns_probe_ms: 50,
            fakeip_v4_used: 10,
            fakeip_v4_cap: 100,
            fakeip_evictions: 2,
            udp_nat_active: 4,
            udp_nat_evictions: 1,
            config_drift: true,
            recent_flight_failures: 3,
            anomalies_count: 5,
            ..Default::default()
        };
        live.outbound_health
            .push(crate::store::OutboundHealthEntry {
                tag: "proxy-a".to_string(),
                ..Default::default()
            });
        live.throughput_history.push((1, 2, 3));

        let snapshot = AiDoctorTelemetrySnapshot::from_live(&live);
        assert!(snapshot.core_running);
        assert_eq!(snapshot.core_pid, Some(4321));
        assert_eq!(snapshot.core_rss_bytes, 12_345);
        assert_eq!(snapshot.core_pressure_level, "elevated");
        assert_eq!(snapshot.core_fd_open, 12);
        assert_eq!(snapshot.core_fd_limit, 1024);
        assert!(snapshot.wan_healthy);
        assert_eq!(snapshot.wan_probe_ms, 25);
        assert!(!snapshot.dns_healthy);
        assert_eq!(snapshot.dns_probe_ms, 50);
        assert_eq!(snapshot.fakeip_v4_used, 10);
        assert_eq!(snapshot.fakeip_v4_cap, 100);
        assert_eq!(snapshot.fakeip_evictions, 2);
        assert_eq!(snapshot.udp_nat_active, 4);
        assert_eq!(snapshot.udp_nat_evictions, 1);
        assert!(snapshot.config_drift);
        assert_eq!(snapshot.outbound_health.len(), 1);
        assert_eq!(snapshot.outbound_health[0].tag, "proxy-a");
        assert_eq!(snapshot.recent_flight_failures, 3);
        assert_eq!(snapshot.anomalies_count, 5);
    }

    #[test]
    fn test_backend_enforces_risk_tier_over_llm_claim() {
        let store = RouterStoreData::default();
        let raw_steps = vec![
            json!({
                "fix_id": "switch_to_doh",
                "label": "DoH",
                "reason": "ISP drops UDP 53",
                "risk_tier": "safe"
            }),
            json!({
                "fix_id": "invented_unknown_fix",
                "label": "Mystery",
                "reason": "Guess",
                "risk_tier": "safe"
            }),
        ];
        let validated = validate_remediation_steps(Some(&raw_steps), &store, &[]);
        assert_eq!(validated.len(), 2);
        assert_eq!(validated[0]["risk_tier"], "config_change");
        assert_eq!(validated[0]["advisory_only"], false);
        assert_eq!(validated[1]["risk_tier"], "advisory");
        assert_eq!(validated[1]["advisory_only"], true);
    }

    #[test]
    fn validate_remediation_steps_rejects_non_ai_exposed_and_missing_arg() {
        let mut store = RouterStoreData::default();
        store.sections.push(crate::store::RoutingSection {
            id: "sec_media".to_string(),
            label: "Media".to_string(),
            ..Default::default()
        });
        let raw_steps = vec![
            json!({ "fix_id": "restart_network", "label": "Net restart", "risk_tier": "safe" }),
            json!({ "fix_id": "reset_outbound_pool:missing-node", "label": "Reset missing" }),
            json!({ "fix_id": "reset_outbound_pool:real-node", "label": "Reset real" }),
            json!({ "fix_id": "reset_desync_host:example.com", "label": "Relearn host" }),
            json!({ "fix_id": "reset_desync_host:bad host/path", "label": "Bad host" }),
            json!({
                "patch": {
                    "op": "set_section_fakeip",
                    "section_id": "sec_media",
                    "disable_fakeip": true
                }
            }),
            json!({
                "patch": {
                    "op": "set_section_fakeip",
                    "section_id": "nonexistent",
                    "disable_fakeip": true
                }
            }),
        ];
        let validated =
            validate_remediation_steps(Some(&raw_steps), &store, &["real-node".to_string()]);
        assert_eq!(validated.len(), 7);
        assert_eq!(validated[0]["advisory_only"], true);
        assert_eq!(validated[1]["advisory_only"], true);
        assert_eq!(validated[2]["advisory_only"], false);
        assert_eq!(validated[3]["advisory_only"], false);
        assert_eq!(validated[4]["advisory_only"], true);
        assert_eq!(validated[5]["advisory_only"], false);
        assert_eq!(validated[5]["risk_tier"], "config_change");
        assert_eq!(validated[6]["advisory_only"], true);
    }

    #[test]
    fn resolve_provider_target_normalizes_incompatible_model_and_settings() {
        let mut store = RouterStoreData::default();
        assert_eq!(store.settings.ai_doctor_model, "");
        assert!(store.settings.enable_ai_doctor);

        store.settings.ai_doctor_provider = "openai".to_string();
        store.settings.ai_doctor_model = "deepseek-chat".to_string();
        store.settings.ai_doctor_lang = "en".to_string();
        store.settings.ai_temperature = 2.5;
        store.settings.ai_max_tokens = 16_000;
        store.settings.enable_rag = false;

        let t = resolve_provider_target(&store, None);
        assert_eq!(t.model, "gpt-4o-mini");
        assert!(
            t.model_adjusted
                .as_deref()
                .unwrap_or("")
                .contains("gpt-4o-mini")
        );
        assert!(t.lang_en);
        assert!((t.temperature - 1.0).abs() < f32::EPSILON);
        assert_eq!(t.max_tokens, 8192);
        assert!(!t.enable_rag);

        store.settings.ai_doctor_provider = "anthropic".to_string();
        store.settings.ai_doctor_model = "gpt-4o-mini".to_string();
        assert_eq!(
            resolve_provider_target(&store, None).model,
            "claude-3-5-sonnet-latest"
        );

        store.settings.ai_doctor_provider = "gemini".to_string();
        store.settings.ai_doctor_model = "claude-3-5-sonnet-latest".to_string();
        assert_eq!(
            resolve_provider_target(&store, None).model,
            "gemini-2.0-flash"
        );

        store.settings.ai_doctor_provider = "deepseek".to_string();
        store.settings.ai_doctor_model = "gemini-2.0-flash".to_string();
        assert_eq!(resolve_provider_target(&store, None).model, "deepseek-chat");

        store.settings.ai_doctor_provider = "lmstudio".to_string();
        store.settings.ai_doctor_model.clear();
        assert_eq!(resolve_provider_target(&store, None).model, "local-model");
        store.settings.ai_doctor_model = "deepseek-chat".to_string();
        assert_eq!(resolve_provider_target(&store, None).model, "local-model");

        store.settings.ai_temperature = -1.0;
        store.settings.ai_max_tokens = 10;
        let clamped = resolve_provider_target(&store, None);
        assert!((clamped.temperature - 0.0).abs() < f32::EPSILON);
        assert_eq!(clamped.max_tokens, 256);
    }

    #[test]
    fn fallback_plan_from_report_is_empty_when_healthy() {
        let report = DoctorReport {
            healthy: true,
            summary: "OK".to_string(),
            checks_total: 10,
            checks_passed: 10,
            ..Default::default()
        };
        let (_, steps) = fallback_plan_from_report(&report);
        assert!(steps.is_empty());
    }

    #[test]
    fn truncate_utf8_bytes_keeps_valid_boundary_and_cap() {
        let s = "абвгдежз".repeat(1000);
        let out = truncate_utf8_bytes(s, MAX_TOOL_OUTPUT_BYTES);
        assert!(out.len() <= MAX_TOOL_OUTPUT_BYTES);
        assert!(out.ends_with(TOOL_TRUNCATED_MARKER));
    }

    #[test]
    fn parse_openai_tool_arguments_handles_object_and_string() {
        let obj = json!({ "section": "dns" });
        assert_eq!(parse_openai_tool_arguments(Some(&obj))["section"], "dns");
        let s = json!("{\"section\":\"route\"}");
        assert_eq!(parse_openai_tool_arguments(Some(&s))["section"], "route");
    }

    #[test]
    fn extract_compiled_section_supports_v1_schema_and_redacts_secrets() {
        let v1 = json!({
            "dns": { "servers": ["https://1.1.1.1/dns-query"] },
            "routing": { "rules": [{ "outbound": "u-main" }] },
            "listeners": [{ "id": "tproxy-in", "port": 1602 }],
            "upstreams": [{
                "id": "u-main",
                "type": "wireguard",
                "pre_shared_key": "psk-secret",
                "client_key": "cli-secret",
                "static_key": "stat-secret"
            }]
        });
        assert_eq!(
            extract_compiled_section(&v1, "route")["data"]["rules"][0]["outbound"],
            "u-main"
        );
        assert_eq!(
            extract_compiled_section(&v1, "inbounds")["data"][0]["id"],
            "tproxy-in"
        );
        assert_eq!(
            extract_compiled_section(&v1, "outbounds")["data"][0]["id"],
            "u-main"
        );
        let one = crypto_gen::redact_json_value(&extract_compiled_section(&v1, "outbound:u-main"));
        assert_eq!(one["data"]["id"], "u-main");
        assert_eq!(one["data"]["pre_shared_key"], "[REDACTED]");
        assert_eq!(one["data"]["client_key"], "[REDACTED]");
        assert_eq!(one["data"]["static_key"], "[REDACTED]");
    }

    #[test]
    fn sanitize_probe_host_and_forbidden_ip_block_ssrf_targets() {
        for bad in [
            "localhost",
            "sub.localhost",
            "router.local",
            "nas.lan",
            "svc.internal",
            "gw.home.arpa",
            "127.0.0.1",
            "0.0.0.1",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:192.168.1.1",
            "::ffff:169.254.169.254",
            "198.18.0.10",
        ] {
            assert!(
                sanitize_probe_host(bad).is_err(),
                "expected SSRF target '{bad}' to be rejected"
            );
        }
        assert_eq!(sanitize_probe_host("example.com").unwrap(), "example.com");
        assert_eq!(sanitize_probe_host("1.1.1.1").unwrap(), "1.1.1.1");
        assert!(is_forbidden_probe_ip("::ffff:127.0.0.1".parse().unwrap()));
        assert!(is_forbidden_probe_ip("10.0.0.5".parse().unwrap()));
        assert!(is_forbidden_probe_ip("fc00::1".parse().unwrap()));
        assert!(is_forbidden_probe_ip("fe80::1".parse().unwrap()));
        assert!(!is_forbidden_probe_ip("198.18.0.10".parse().unwrap()));
    }

    #[test]
    fn normalize_chat_role_alternation_drops_leading_assistant_and_merges_runs() {
        let out = normalize_chat_role_alternation(vec![
            json!({ "role": "assistant", "content": "stale greeting" }),
            json!({ "role": "user", "content": "q1" }),
            json!({ "role": "user", "content": "q2" }),
            json!({ "role": "assistant", "content": "a1" }),
            json!({ "role": "assistant", "content": "a2" }),
            json!({ "role": "user", "content": "q3" }),
        ]);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0]["role"], "user");
        assert_eq!(out[0]["content"], "q1\n\nq2");
        assert_eq!(out[1]["role"], "assistant");
        assert_eq!(out[1]["content"], "a1\n\na2");
        assert_eq!(out[2]["role"], "user");
        assert_eq!(out[2]["content"], "q3");
    }

    #[test]
    fn system_prompt_respects_lang_and_includes_catalog_and_patch_schema() {
        let summary = json!({
            "sections": [{ "id": "sec_yt" }],
            "outbound_sources": [{ "id": "src_1" }],
            "balancers": [{ "id": "bal_1" }],
            "warp_auto_ids": [],
        });
        let en = system_prompt_for_lang(true, &summary, false);
        assert!(en.contains("Allowed fixes"));
        assert!(en.contains("sec_yt"));
        assert!(en.contains("set_section_fallback"));
        let ru = system_prompt_for_lang(false, &summary, false);
        assert!(ru.contains("Доступные фиксы"));
        assert!(ru.contains("src_1"));
    }

    #[tokio::test]
    async fn test_ai_doctor_v4_tool_calling_loop_and_redaction_against_mock_server() {
        let dir = std::env::temp_dir().join(format!("tachyon-ai-mock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
        {
            let mut d = state.data.write().await;
            d.settings.ai_doctor_provider = "openai".to_string();
            d.settings.ai_doctor_model = "deepseek-chat".to_string();
            d.settings.ai_doctor_api_key = "sk-test-super-secret-token-123456".to_string();
            d.settings.clash_api_secret = "super_hash_secret_value".to_string();
            d.settings.ai_temperature = 0.7;
            d.settings.ai_max_tokens = 1024;
            d.settings.enable_rag = false;
            d.settings.ai_doctor_lang = "en".to_string();
        }
        let core = CoreManager::new(Arc::clone(&state));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let captured_bodies = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let captured_clone = Arc::clone(&captured_bodies);

        let server_task = tokio::spawn(async move {
            for step in 0..2usize {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let body_only = read_http_request_body(&mut stream).await;
                captured_clone.lock().unwrap().push(body_only);

                let resp_json = if step == 0 {
                    // Return arguments as a JSON object (not a string!) and query a large kb/config section
                    json!({
                        "choices": [{
                            "message": {
                                "role": "assistant",
                                "tool_calls": [{
                                    "id": "call_1",
                                    "type": "function",
                                    "function": {
                                        "name": "get_compiled_core_section",
                                        "arguments": { "section": "dns" }
                                    }
                                }]
                            }
                        }]
                    })
                } else {
                    json!({
                        "choices": [{
                            "message": {
                                "role": "assistant",
                                "content": serde_json::to_string(&json!({
                                    "root_cause": "DNS upstream timeouts detected",
                                    "confidence": 0.91,
                                    "analysis": "Switching DNS to DoH resolves upstream instability.",
                                    "remediation_plan": [{
                                        "fix_id": "switch_to_doh",
                                        "label": "Switch to DoH",
                                        "reason": "Avoid plain UDP 53 drops",
                                        "risk_tier": "safe"
                                    }]
                                })).unwrap()
                            }
                        }]
                    })
                };
                write_json_response(&mut stream, &resp_json).await;
            }
        });

        let endpoint = format!("http://{addr}/v1/chat/completions");
        let res = run_ai_doctor_v4_with_endpoint(
            &state,
            &core,
            Some("Check DNS timeout with key=my_inline_secret_xyz"),
            Some(&endpoint),
        )
        .await;

        assert_eq!(res["mode"], "llm_agent");
        assert_eq!(res["model"], "gpt-4o-mini");
        assert!(res["model_adjusted"].as_str().is_some());
        assert!(res["pipeline_nodes"].is_array());
        assert!(res["rag_docs"].as_array().unwrap().is_empty());
        assert_eq!(res["tool_trace"].as_array().unwrap().len(), 1);
        assert_eq!(res["tool_trace"][0]["tool"], "get_compiled_core_section");
        assert_eq!(res["remediation_plan"][0]["fix_id"], "switch_to_doh");
        assert_eq!(res["remediation_plan"][0]["risk_tier"], "config_change");

        // Cache file updated atomically in tmpfs runtime_state_dir
        let cached = std::fs::read_to_string(ai_doctor_cache_path()).unwrap();
        let cached_val: Value = serde_json::from_str(&cached).unwrap();
        assert_eq!(cached_val["model"], "gpt-4o-mini");
        assert!(cached_val["pipeline_nodes"].is_array());

        let sent = captured_bodies.lock().unwrap().join("\n");
        assert!(!sent.contains("my_inline_secret_xyz"));
        assert!(!sent.contains("sk-test-super-secret-token-123456"));
        assert!(sent.contains("\"max_tokens\":1024"));
        assert!(sent.contains("Allowed fixes"));
        let first_req: Value = serde_json::from_str(&captured_bodies.lock().unwrap()[0]).unwrap();
        assert!((first_req["temperature"].as_f64().unwrap() - 0.7).abs() < 0.01);
        let second_req: Value = serde_json::from_str(&captured_bodies.lock().unwrap()[1]).unwrap();
        let tool_content = second_req["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["role"] == "tool")
            .unwrap()["content"]
            .as_str()
            .unwrap();
        assert!(tool_content.len() <= MAX_TOOL_OUTPUT_BYTES);

        server_task.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn anthropic_and_gemini_synthesize_after_max_tool_steps() {
        let dir = std::env::temp_dir().join(format!("tachyon-ai-synth-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
        let core = CoreManager::new(Arc::clone(&state));

        // Anthropic mock: MAX_TOOL_STEPS tool_use responses, then final text without tools
        let ant_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let ant_addr = ant_listener.local_addr().unwrap();
        let ant_seen = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let ant_seen_c = Arc::clone(&ant_seen);
        let ant_srv = tokio::spawn(async move {
            for step in 0..=MAX_TOOL_STEPS {
                let Ok((mut s, _)) = ant_listener.accept().await else {
                    break;
                };
                let body = read_http_request_body(&mut s).await;
                if let Ok(v) = serde_json::from_str::<Value>(&body) {
                    ant_seen_c.lock().unwrap().push(v);
                }
                let resp = if step < MAX_TOOL_STEPS {
                    json!({
                        "content": [{
                            "type": "tool_use",
                            "id": format!("tu_{step}"),
                            "name": "get_config_diff",
                            "input": {}
                        }]
                    })
                } else {
                    json!({
                        "content": [{
                            "type": "text",
                            "text": "{\"root_cause\":\"Anthropic synth ok\",\"confidence\":0.9,\"analysis\":\"done\",\"remediation_plan\":[]}"
                        }]
                    })
                };
                write_json_response(&mut s, &resp).await;
            }
        });

        let ant_target = ProviderTarget {
            kind: ProviderKind::Anthropic,
            provider_name: "anthropic".to_string(),
            model: "claude-3-5-sonnet-latest".to_string(),
            model_adjusted: None,
            url: format!("http://{ant_addr}/v1/messages"),
            api_key: "sk-ant-test".to_string(),
            key_required: true,
            timeout_secs: 15,
            temperature: 0.25,
            max_tokens: 777,
            lang_en: false,
            enable_rag: true,
            enable_ai_doctor: true,
        };
        let mut trace = Vec::new();
        let (ant_text, ant_mode) = Box::pin(run_anthropic_loop(
            &state,
            &core,
            &ant_target,
            "sys",
            &[json!({ "role": "user", "content": "hi" })],
            &mut trace,
        ))
        .await
        .expect("anthropic synthesis must succeed");
        assert_eq!(ant_mode, "llm_agent");
        assert!(ant_text.contains("Anthropic synth ok"));
        assert_eq!(trace.len(), MAX_TOOL_STEPS);
        {
            let ant_reqs = ant_seen.lock().unwrap();
            assert_eq!(ant_reqs.len(), MAX_TOOL_STEPS + 1);
            assert!(ant_reqs[MAX_TOOL_STEPS].get("tools").is_some());
            assert_eq!(ant_reqs[MAX_TOOL_STEPS]["tool_choice"]["type"], "none");
            assert_eq!(ant_reqs[MAX_TOOL_STEPS]["max_tokens"], 777);
        }
        ant_srv.abort();

        // Gemini mock: MAX_TOOL_STEPS functionCall responses, then final text without tools
        let gem_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let gem_addr = gem_listener.local_addr().unwrap();
        let gem_seen = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
        let gem_seen_c = Arc::clone(&gem_seen);
        let gem_srv = tokio::spawn(async move {
            for step in 0..=MAX_TOOL_STEPS {
                let Ok((mut s, _)) = gem_listener.accept().await else {
                    break;
                };
                let body = read_http_request_body(&mut s).await;
                if let Ok(v) = serde_json::from_str::<Value>(&body) {
                    gem_seen_c.lock().unwrap().push(v);
                }
                let resp = if step < MAX_TOOL_STEPS {
                    json!({
                        "candidates": [{
                            "content": {
                                "parts": [{
                                    "functionCall": {
                                        "name": "get_config_diff",
                                        "args": {}
                                    }
                                }]
                            }
                        }]
                    })
                } else {
                    json!({
                        "candidates": [{
                            "content": {
                                "parts": [{
                                    "text": "{\"root_cause\":\"Gemini synth ok\",\"confidence\":0.88,\"analysis\":\"done\",\"remediation_plan\":[]}"
                                }]
                            }
                        }]
                    })
                };
                write_json_response(&mut s, &resp).await;
            }
        });

        let gem_target = ProviderTarget {
            kind: ProviderKind::Gemini,
            provider_name: "gemini".to_string(),
            model: "gemini-2.0-flash".to_string(),
            model_adjusted: None,
            url: format!("http://{gem_addr}/v1beta/models/gemini-2.0-flash:generateContent"),
            api_key: "gk-test".to_string(),
            key_required: true,
            timeout_secs: 15,
            temperature: 0.4,
            max_tokens: 900,
            lang_en: false,
            enable_rag: true,
            enable_ai_doctor: true,
        };
        let mut gtrace = Vec::new();
        let (gem_text, gem_mode) = Box::pin(run_gemini_loop(
            &state,
            &core,
            &gem_target,
            "sys",
            &[json!({ "role": "user", "content": "hi" })],
            &mut gtrace,
        ))
        .await
        .expect("gemini synthesis must succeed");
        assert_eq!(gem_mode, "llm_agent");
        assert!(gem_text.contains("Gemini synth ok"));
        assert_eq!(gtrace.len(), MAX_TOOL_STEPS);
        let gem_reqs = gem_seen.lock().unwrap();
        assert_eq!(gem_reqs.len(), MAX_TOOL_STEPS + 1);
        assert!(gem_reqs[MAX_TOOL_STEPS].get("tools").is_some());
        assert_eq!(
            gem_reqs[MAX_TOOL_STEPS]["toolConfig"]["functionCallingConfig"]["mode"],
            "NONE"
        );
        assert_eq!(
            gem_reqs[MAX_TOOL_STEPS]["generationConfig"]["maxOutputTokens"],
            900
        );
        gem_srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn ai_chat_forwards_history_and_returns_validated_plan() {
        let dir = std::env::temp_dir().join(format!("tachyon-ai-chat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
        {
            let mut d = state.data.write().await;
            d.settings.ai_doctor_provider = "openai".to_string();
            d.settings.ai_doctor_api_key = "sk-chat-secret".to_string();
        }
        let core = CoreManager::new(Arc::clone(&state));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let captured = Arc::new(std::sync::Mutex::new(String::new()));
        let captured_c = Arc::clone(&captured);
        let srv = tokio::spawn(async move {
            if let Ok((mut s, _)) = listener.accept().await {
                let body = read_http_request_body(&mut s).await;
                *captured_c.lock().unwrap() = body;
                let resp = json!({
                    "choices": [{
                        "message": {
                            "role": "assistant",
                            "content": serde_json::to_string(&json!({
                                "analysis": "Try flushing DNS cache.",
                                "remediation_plan": [{
                                    "fix_id": "flush_core_dns",
                                    "label": "Flush DNS",
                                    "reason": "Clear stale entry",
                                    "risk_tier": "safe"
                                }]
                            })).unwrap()
                        }
                    }]
                });
                write_json_response(&mut s, &resp).await;
            }
        });

        let endpoint = format!("http://{addr}/v1/chat/completions");
        let res = run_ai_chat_with_endpoint(
            &state,
            &core,
            &json!({
                "message": "What should I do now?",
                "history": [
                    { "role": "user", "content": "DNS timed out earlier" },
                    { "role": "assistant", "content": "Please share the domain" }
                ]
            }),
            Some(&endpoint),
        )
        .await;
        assert_eq!(res["ok"], true);
        assert_eq!(res["answer"], "Try flushing DNS cache.");
        assert_eq!(res["remediation_plan"][0]["fix_id"], "flush_core_dns");
        assert_eq!(res["remediation_plan"][0]["advisory_only"], false);
        let sent = captured.lock().unwrap().clone();
        assert!(sent.contains("DNS timed out earlier"));
        assert!(sent.contains("Please share the domain"));
        assert!(sent.contains("What should I do now?"));
        srv.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_ai_doctor_v4_local_fallback_without_key_and_on_http_error() {
        let dir = std::env::temp_dir().join(format!("tachyon-ai-fb-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::load_or_create(dir.join("tachyon.json")).unwrap();
        let core = CoreManager::new(Arc::clone(&state));

        let no_key = run_ai_doctor_v4_with_endpoint(&state, &core, Some("DNS check"), None).await;
        assert_eq!(no_key["mode"], "local_fallback");
        assert!(no_key["llm_error"].as_str().is_some());

        {
            let mut d = state.data.write().await;
            d.settings.enable_ai_doctor = false;
            d.settings.ai_doctor_api_key = "sk-test-disabled-key".to_string();
        }
        let disabled = run_ai_doctor_v4_with_endpoint(&state, &core, Some("DNS check"), None).await;
        assert_eq!(disabled["mode"], "local_fallback");
        assert!(
            disabled["llm_error"]
                .as_str()
                .unwrap_or("")
                .contains("enable_ai_doctor = false")
        );

        {
            let mut d = state.data.write().await;
            d.settings.enable_ai_doctor = true;
            d.settings.ai_doctor_api_key = "sk-test-fallback-key".to_string();
        }
        let err_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let err_addr = err_listener.local_addr().unwrap();
        let err_task = tokio::spawn(async move {
            while let Ok((mut s, _)) = err_listener.accept().await {
                let mut tmp = [0u8; 2048];
                let _ = s.read(&mut tmp).await;
                let _ = s
                    .write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 5\r\nConnection: close\r\n\r\nerror")
                    .await;
            }
        });

        let endpoint = format!("http://{err_addr}/v1/chat/completions");
        let on_err =
            run_ai_doctor_v4_with_endpoint(&state, &core, Some("DNS check"), Some(&endpoint)).await;
        assert_eq!(on_err["mode"], "local_fallback");
        assert!(on_err["llm_error"].as_str().is_some());

        err_task.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validate_ai_endpoint_url_rejects_flags_and_non_http_schemes() {
        assert!(validate_ai_endpoint_url("https://api.openai.com/v1/chat/completions").is_ok());
        assert!(validate_ai_endpoint_url("http://127.0.0.1:8080/v1/messages").is_ok());
        assert!(validate_ai_endpoint_url("").is_err());
        assert!(validate_ai_endpoint_url("--output=/etc/passwd").is_err());
        assert!(validate_ai_endpoint_url("-K /tmp/foo").is_err());
        assert!(validate_ai_endpoint_url("file:///etc/passwd").is_err());
        assert!(validate_ai_endpoint_url("https://api.example.com/\nX-Evil: 1").is_err());
    }

    #[test]
    fn resolve_provider_target_clamps_ai_doctor_timeout() {
        let mut store = RouterStoreData::default();
        assert_eq!(resolve_provider_target(&store, None).timeout_secs, 30);

        store.settings.ai_doctor_timeout = 3;
        assert_eq!(resolve_provider_target(&store, None).timeout_secs, 10);

        store.settings.ai_doctor_timeout = 999;
        assert_eq!(resolve_provider_target(&store, None).timeout_secs, 300);

        store.settings.ai_doctor_timeout = 90;
        assert_eq!(resolve_provider_target(&store, None).timeout_secs, 90);
    }

    #[test]
    fn resolve_provider_target_normalizes_custom_urls_and_lmstudio() {
        let mut store = RouterStoreData::default();
        store.settings.ai_doctor_provider = "custom".to_string();
        store.settings.ai_doctor_custom_url = "https://polza.ai/api/v1".to_string();
        let polza = resolve_provider_target(&store, None);
        assert_eq!(polza.url, "https://polza.ai/api/v1/chat/completions");
        assert!(polza.key_required);

        store.settings.ai_doctor_custom_url = "http://192.168.1.100:1234".to_string();
        let bare = resolve_provider_target(&store, None);
        assert_eq!(bare.url, "http://192.168.1.100:1234/v1/chat/completions");

        store.settings.ai_doctor_custom_url =
            "http://192.168.1.100:11434/v1/chat/completions".to_string();
        let full = resolve_provider_target(&store, None);
        assert_eq!(full.url, "http://192.168.1.100:11434/v1/chat/completions");

        store.settings.ai_doctor_provider = "lmstudio".to_string();
        store.settings.ai_doctor_custom_url.clear();
        let lm = resolve_provider_target(&store, None);
        assert_eq!(lm.url, "http://127.0.0.1:1234/v1/chat/completions");
        assert!(!lm.key_required);

        // Official DeepSeek endpoint normalizes unrelated local model names to deepseek-chat,
        // while a custom endpoint preserves user-selected third-party model names.
        store.settings.ai_doctor_provider = "deepseek".to_string();
        store.settings.ai_doctor_custom_url.clear();
        store.settings.ai_doctor_model = "gemma-4-e4b-it-obliterated".to_string();
        let ds_official = resolve_provider_target(&store, None);
        assert_eq!(ds_official.model, "deepseek-chat");
        assert_eq!(
            ds_official.model_adjusted.as_deref(),
            Some("gemma-4-e4b-it-obliterated -> deepseek-chat")
        );

        store.settings.ai_doctor_custom_url = "http://192.168.1.50:1234/v1".to_string();
        let ds_custom = resolve_provider_target(&store, None);
        assert_eq!(ds_custom.model, "gemma-4-e4b-it-obliterated");
        assert!(ds_custom.model_adjusted.is_none());
    }

    #[test]
    fn extract_openai_message_text_handles_string_parts_and_reasoning() {
        assert_eq!(
            extract_openai_message_text(&json!({ "content": "plain reply" })),
            "plain reply"
        );
        assert_eq!(
            extract_openai_message_text(&json!({
                "content": [
                    { "type": "text", "text": "part one" },
                    { "type": "text", "text": "part two" }
                ]
            })),
            "part one\npart two"
        );
        assert_eq!(
            extract_openai_message_text(&json!({
                "content": "",
                "reasoning_content": "thinking fallback"
            })),
            "thinking fallback"
        );
        assert_eq!(
            extract_openai_message_text(&json!({
                "content": null,
                "reasoning": "alt reasoning"
            })),
            "alt reasoning"
        );
    }

    #[tokio::test]
    async fn openai_single_shot_retries_without_temperature_on_400() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen_temp = Arc::new(std::sync::Mutex::new(Vec::<bool>::new()));
        let seen_clone = Arc::clone(&seen_temp);
        let srv = tokio::spawn(async move {
            for idx in 0..2 {
                let Ok((mut s, _)) = listener.accept().await else {
                    break;
                };
                let body = read_http_request_body(&mut s).await;
                let has_temp = body.contains("\"temperature\"");
                seen_clone.lock().unwrap().push(has_temp);
                if idx == 0 {
                    let msg = br#"{"error":{"message":"temperature unsupported"}}"#;
                    let hdr = format!(
                        "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        msg.len()
                    );
                    let _ = s.write_all(hdr.as_bytes()).await;
                    let _ = s.write_all(msg).await;
                } else {
                    let msg = br#"{"choices":[{"message":{"content":"","reasoning_content":"Diagnostic OK"}}]}"#;
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        msg.len()
                    );
                    let _ = s.write_all(hdr.as_bytes()).await;
                    let _ = s.write_all(msg).await;
                }
            }
        });

        let target = ProviderTarget {
            kind: ProviderKind::OpenAiCompat,
            provider_name: "custom".to_string(),
            model: "deepseek-r1".to_string(),
            model_adjusted: None,
            url: format!("http://{addr}/v1/chat/completions"),
            api_key: "sk-test".to_string(),
            key_required: true,
            timeout_secs: 15,
            temperature: 0.1,
            max_tokens: 1024,
            lang_en: false,
            enable_rag: true,
            enable_ai_doctor: true,
        };
        let headers = build_auth_headers(&target);
        let msgs = vec![json!({ "role": "user", "content": "status?" })];
        let (text, mode) = run_openai_single_shot(&target, &headers, &msgs)
            .await
            .expect("retry without temperature should succeed");
        assert_eq!(mode, "llm_single_shot");
        assert_eq!(text, "Diagnostic OK");
        assert_eq!(*seen_temp.lock().unwrap(), vec![true, false]);
        srv.abort();
    }
}
