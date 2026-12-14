//! Pure-Rust Tokio HTTP/1.1 client and JSON parsers for Keenetic NDMS RCI (`127.0.0.1:79`).

#![allow(dead_code)]

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const RCI_DEFAULT_PORT: u16 = 79;
// Keep credentials outside Tachyon's exported configuration directory.
const RCI_TOKEN_FILE: &str = "etc/tachyon-rci.token";
const RCI_MAX_TOKEN_BYTES: usize = 1024;
const RCI_TIMEOUT: Duration = Duration::from_millis(1500);
const RCI_AUTH_BACKOFF: Duration = Duration::from_secs(30);
const RCI_MAX_HEADER_BYTES: usize = 16 * 1024;
const RCI_MAX_BODY_BYTES: usize = 512 * 1024;
const RCI_MAX_HOTSPOT_ENTRIES: usize = 4096;
const RCI_MAX_INTERFACES: usize = 512;

/// Firmware and hardware metadata returned by Keenetic `/rci/show/version`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct KeeneticVersionInfo {
    pub model: String,
    pub release: String,
    pub ndms: String,
    pub hw_id: String,
}

/// LAN device entry returned by Keenetic `/rci/show/ip/hotspot`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct KeeneticHostEntry {
    pub ip: String,
    pub mac: String,
    pub name: String,
    pub interface: String,
    pub active: bool,
    pub policy: String,
    pub denied: bool,
}

fn non_empty_str<'a>(val: &'a Value, key: &str) -> Option<&'a str> {
    val.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Parse `/rci/show/version` JSON payload into `KeeneticVersionInfo`.
pub fn parse_rci_version_json(raw: &str) -> Option<KeeneticVersionInfo> {
    let parsed: Value = serde_json::from_str(raw).ok()?;
    let obj = parsed.as_object()?;

    let model = non_empty_str(&parsed, "model")
        .or_else(|| non_empty_str(&parsed, "device"))
        .or_else(|| non_empty_str(&parsed, "description"))
        .unwrap_or_default()
        .to_string();

    let release = non_empty_str(&parsed, "release")
        .or_else(|| non_empty_str(&parsed, "title"))
        .unwrap_or_default()
        .to_string();

    let ndms = parsed
        .pointer("/ndm/exact")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| non_empty_str(&parsed, "ndms"))
        .or_else(|| non_empty_str(&parsed, "release"))
        .unwrap_or_default()
        .to_string();

    let hw_id = non_empty_str(&parsed, "hw_id")
        .or_else(|| non_empty_str(&parsed, "hw_version"))
        .or_else(|| {
            obj.get("hw_id")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_default()
        .to_string();

    if model.is_empty() && release.is_empty() && ndms.is_empty() && hw_id.is_empty() {
        return None;
    }

    Some(KeeneticVersionInfo {
        model,
        release,
        ndms,
        hw_id,
    })
}

fn parse_single_host_entry(item: &Value) -> Option<KeeneticHostEntry> {
    let ip = non_empty_str(item, "ip").unwrap_or_default().to_string();
    let mac = non_empty_str(item, "mac")
        .unwrap_or_default()
        .to_ascii_lowercase();
    if ip.is_empty() && mac.is_empty() {
        return None;
    }

    let name = non_empty_str(item, "name")
        .or_else(|| non_empty_str(item, "hostname"))
        .unwrap_or_default()
        .to_string();

    let interface = match item.get("interface") {
        Some(Value::String(s)) => s.trim().to_string(),
        Some(Value::Object(_)) => non_empty_str(item.get("interface")?, "name")
            .or_else(|| non_empty_str(item.get("interface")?, "id"))
            .unwrap_or_default()
            .to_string(),
        _ => String::new(),
    };

    let active = item
        .get("active")
        .and_then(Value::as_bool)
        .unwrap_or_else(|| {
            item.get("link")
                .and_then(Value::as_str)
                .map(|s| s.eq_ignore_ascii_case("up"))
                .unwrap_or(false)
        });

    Some(KeeneticHostEntry {
        ip,
        mac,
        name,
        interface,
        active,
        policy: non_empty_str(item, "policy").unwrap_or_default().into(),
        denied: non_empty_str(item, "access") == Some("deny"),
    })
}

/// Parse `/rci/show/ip/hotspot` JSON payload into LAN host entries.
/// Supports both `{"host": [...]}` objects and top-level arrays `[...]`.
pub fn parse_rci_hotspot_json(raw: &str) -> Vec<KeeneticHostEntry> {
    let Ok(parsed) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let slice = if let Some(arr) = parsed.as_array() {
        arr.as_slice()
    } else if let Some(arr) = parsed.get("host").and_then(Value::as_array) {
        arr.as_slice()
    } else if let Some(arr) = parsed
        .pointer("/show/ip/hotspot/host")
        .and_then(Value::as_array)
    {
        arr.as_slice()
    } else {
        return Vec::new();
    };

    let mut out = Vec::with_capacity(slice.len().min(RCI_MAX_HOTSPOT_ENTRIES));
    for item in slice.iter().take(RCI_MAX_HOTSPOT_ENTRIES) {
        if let Some(entry) = parse_single_host_entry(item) {
            out.push(entry);
        }
    }
    out
}

/// Parse `/rci/show/interface` JSON payload into sorted, deduplicated interface identifiers.
pub fn parse_rci_interfaces_json(raw: &str) -> Vec<String> {
    let Ok(parsed) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };

    let mut out = Vec::new();
    match &parsed {
        Value::Object(map) => {
            for (key, val) in map.iter().take(RCI_MAX_INTERFACES) {
                let candidate = non_empty_str(val, "id").unwrap_or_else(|| key.trim());
                if !candidate.is_empty() && !out.iter().any(|existing| existing == candidate) {
                    out.push(candidate.to_string());
                }
            }
        }
        Value::Array(arr) => {
            for item in arr.iter().take(RCI_MAX_INTERFACES) {
                let candidate = match item {
                    Value::String(s) => s.trim(),
                    Value::Object(_) => non_empty_str(item, "id")
                        .or_else(|| non_empty_str(item, "interface-name"))
                        .or_else(|| non_empty_str(item, "name"))
                        .unwrap_or(""),
                    _ => "",
                };
                if !candidate.is_empty() && !out.iter().any(|existing| existing == candidate) {
                    out.push(candidate.to_string());
                }
            }
        }
        _ => {}
    }
    out
}

fn decode_chunked_body(raw: &[u8], max_bytes: usize) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut pos = 0usize;

    loop {
        let rest = raw.get(pos..)?;
        let line_end = rest.windows(2).position(|w| w == b"\r\n")?;
        let size_line = std::str::from_utf8(&rest[..line_end]).ok()?;
        let size_hex = size_line.split(';').next()?.trim();
        let chunk_len = usize::from_str_radix(size_hex, 16).ok()?;
        pos = pos.checked_add(line_end)?.checked_add(2)?;

        if chunk_len == 0 {
            return Some(out);
        }
        let next_total = out.len().checked_add(chunk_len)?;
        if next_total > max_bytes {
            return None;
        }
        let data_end = pos.checked_add(chunk_len)?;
        let chunk_slice = raw.get(pos..data_end)?;
        out.extend_from_slice(chunk_slice);
        pos = data_end;

        if raw.get(pos..pos.checked_add(2)?) != Some(b"\r\n") {
            return None;
        }
        pos = pos.checked_add(2)?;
    }
}

fn parse_http_response(raw: &[u8], max_body_bytes: usize) -> Option<String> {
    let header_end = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    if header_end > RCI_MAX_HEADER_BYTES {
        return None;
    }
    let header_text = std::str::from_utf8(&raw[..header_end]).ok()?;
    let mut lines = header_text.split("\r\n");
    let status_line = lines.next()?;
    let mut status_parts = status_line.split_whitespace();
    let http_ver = status_parts.next()?;
    let status_code = status_parts.next()?;
    if !http_ver.starts_with("HTTP/1.") || status_code != "200" {
        return None;
    }

    let mut is_chunked = false;
    let mut content_length: Option<usize> = None;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.eq_ignore_ascii_case("transfer-encoding")
            && value.to_ascii_lowercase().contains("chunked")
        {
            is_chunked = true;
        } else if name.eq_ignore_ascii_case("content-length")
            && let Ok(len) = value.trim().parse::<usize>()
        {
            content_length = Some(len);
        }
    }

    let body_raw = raw.get(header_end + 4..)?;
    let body_bytes: Vec<u8> = if is_chunked {
        decode_chunked_body(body_raw, max_body_bytes)?
    } else {
        if let Some(expected_len) = content_length
            && (expected_len > max_body_bytes || expected_len > body_raw.len())
        {
            return None;
        }
        if body_raw.len() > max_body_bytes {
            return None;
        }
        let slice = match content_length {
            Some(expected_len) if expected_len <= body_raw.len() => &body_raw[..expected_len],
            _ => body_raw,
        };
        slice.to_vec()
    };

    String::from_utf8(body_bytes).ok()
}

fn inspect_expected_total_len(buf: &[u8]) -> Option<Result<Option<usize>, ()>> {
    let header_end = buf.windows(4).position(|w| w == b"\r\n\r\n")?;
    if header_end > RCI_MAX_HEADER_BYTES {
        return Some(Err(()));
    }
    let header_text = std::str::from_utf8(&buf[..header_end]).ok()?;
    let mut is_chunked = false;
    let mut content_length: Option<usize> = None;
    for line in header_text.split("\r\n").skip(1) {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.eq_ignore_ascii_case("transfer-encoding")
            && value.to_ascii_lowercase().contains("chunked")
        {
            is_chunked = true;
        } else if name.eq_ignore_ascii_case("content-length")
            && let Ok(len) = value.trim().parse::<usize>()
        {
            content_length = Some(len);
        }
    }
    if !is_chunked && let Some(cl) = content_length {
        if cl > RCI_MAX_BODY_BYTES {
            return Some(Err(()));
        }
        let total = header_end.checked_add(4)?.checked_add(cl)?;
        return Some(Ok(Some(total)));
    }
    Some(Ok(None))
}

async fn read_rci_token(path: &Path) -> Result<Option<String>, ()> {
    match tokio::fs::symlink_metadata(path).await {
        Ok(meta) if meta.is_file() => (),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        _ => return Err(()),
    }
    let mut opts = tokio::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(target_os = "linux")]
    opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let file = opts.open(path).await.map_err(|_| ())?;
    if !file.metadata().await.map_err(|_| ())?.is_file() {
        return Err(());
    }
    let mut bytes = Vec::new();
    file.take((RCI_MAX_TOKEN_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| ())?;
    if bytes.len() > RCI_MAX_TOKEN_BYTES {
        return Err(());
    }
    let token = std::str::from_utf8(&bytes).map_err(|_| ())?.trim();
    if token.is_empty() || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(());
    }
    Ok(Some(token.to_owned()))
}

const PRIVATE_DIR: &str = "etc/tachyon-rci";
const POLICY_PATH: &str = "/rci/show/ip/policy";
const HOTSPOT_PATH: &str = "/rci/show/ip/hotspot";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RciError {
    TokenRequired,
    AccessDenied,
    InvalidTokenFile,
    Unavailable,
    InvalidResponse,
}

impl std::fmt::Display for RciError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message(false))
    }
}
impl std::error::Error for RciError {}

impl RciError {
    pub fn message(self, ru: bool) -> &'static str {
        match (self, ru) {
            (Self::TokenRequired, true) => {
                "Keenetic требует токен RCI. Выполните tachyon keenetic-token на роутере."
            }
            (Self::AccessDenied, true) => "Keenetic отклонил запрос RCI. Проверьте права токена.",
            (Self::InvalidTokenFile, true) => {
                "Не удалось прочитать токен RCI. Проверьте файл и его права."
            }
            (Self::Unavailable, true) => "Служба RCI Keenetic недоступна. Повторите попытку позже.",
            (Self::InvalidResponse, true) => "Keenetic вернул некорректный ответ RCI.",
            (Self::TokenRequired, false) => {
                "Keenetic RCI requires a token. Run tachyon keenetic-token on the router."
            }
            (Self::AccessDenied, false) => {
                "Keenetic RCI rejected the request. Check token permissions."
            }
            (Self::InvalidTokenFile, false) => {
                "Cannot read the Keenetic RCI token. Check its file and permissions."
            }
            (Self::Unavailable, false) => "Keenetic RCI is unavailable. Try again later.",
            (Self::InvalidResponse, false) => "Invalid response from Keenetic RCI.",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Policy {
    pub id: String,
    pub description: String,
    pub mark: u32,
}

pub fn valid_policy_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id != "status"
        && id
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

pub fn parse_policies(raw: &str) -> Result<Vec<Policy>, RciError> {
    use RciError::InvalidResponse;
    // Do not collapse duplicate keys into the last occurrence.
    struct Catalog;
    impl<'de> serde::de::Visitor<'de> for Catalog {
        type Value = Vec<Policy>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("RCI policy map")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> Result<Self::Value, A::Error> {
            use serde::de::Error;
            #[derive(Deserialize)]
            #[serde(untagged)]
            enum Mark {
                Hex(String),
                Number(u32),
            }
            #[derive(Deserialize)]
            struct Entry {
                #[serde(default)]
                description: Option<String>,
                mark: Option<Mark>,
            }
            let mut list: Vec<Policy> = Vec::new();
            while let Some((id, entry)) = map.next_entry::<String, Entry>()? {
                // Retain inactive IDs so they cannot be mistaken for deletions.
                // Zero is never eligible for a binding or an iptables rule.
                let mark = match entry.mark {
                    None => 0,
                    Some(Mark::Number(n)) => n,
                    Some(Mark::Hex(raw)) if raw.trim().is_empty() => 0,
                    Some(Mark::Hex(raw)) => {
                        let hex = raw
                            .strip_prefix("0x")
                            .or_else(|| raw.strip_prefix("0X"))
                            .unwrap_or(&raw);
                        if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
                            return Err(Error::custom("invalid NDM mark"));
                        }
                        u32::from_str_radix(hex, 16).map_err(Error::custom)?
                    }
                };
                let description = entry.description.unwrap_or_default();
                if !valid_policy_id(&id)
                    || list.len() >= 256
                    || description.len() > 512
                    || mark & 0xf0000000 != 0
                    || list
                        .iter()
                        .any(|p| p.id == id || (mark != 0 && p.mark == mark))
                {
                    return Err(Error::custom("invalid or ambiguous NDM policy"));
                }
                list.push(Policy {
                    id,
                    description,
                    mark,
                });
            }
            list.sort_by(|a, b| {
                let number = |id: &str| {
                    id.strip_prefix("Policy")
                        .and_then(|v| v.parse::<u32>().ok())
                };
                number(&a.id)
                    .cmp(&number(&b.id))
                    .then_with(|| a.id.cmp(&b.id))
            });
            Ok(list)
        }
    }
    let mut de = serde_json::Deserializer::from_str(raw);
    let list =
        serde::Deserializer::deserialize_map(&mut de, Catalog).map_err(|_| InvalidResponse)?;
    de.end().map_err(|_| InvalidResponse)?;
    Ok(list)
}

fn token_path(root: &Path) -> std::path::PathBuf {
    let path = root.join(PRIVATE_DIR).join("token");
    if matches!(std::fs::symlink_metadata(&path), Err(e) if e.kind()==std::io::ErrorKind::NotFound)
    {
        root.join(RCI_TOKEN_FILE)
    } else {
        path
    }
}

// Pause background callers briefly after 401/403. Authentication can start
// later than the loopback HTTP service during boot. Never serialize requests.
#[derive(Default)]
struct AuthState {
    key: Option<[u8; 32]>,
    last_decision: Option<Instant>,
    denied: Option<(Instant, RciError)>,
}

#[derive(Default)]
struct Access {
    auth: tokio::sync::Mutex<AuthState>,
}
static ACCESS: std::sync::LazyLock<Access> = std::sync::LazyLock::new(Access::default);

impl Access {
    async fn get(
        &self,
        addr: SocketAddr,
        path: &str,
        file: &Path,
        manual: bool,
    ) -> Result<String, RciError> {
        use sha2::{Digest, Sha256};
        let token = read_rci_token(file)
            .await
            .map_err(|_| RciError::InvalidTokenFile)?;
        let key: [u8; 32] = Sha256::digest(token.as_deref().unwrap_or_default()).into();
        let started = Instant::now();
        {
            let mut auth = self.auth.lock().await;
            if auth.key != Some(key) {
                *auth = AuthState {
                    key: Some(key),
                    ..Default::default()
                };
            } else if !manual
                && let Some((until, err)) = auth.denied
                && started < until
            {
                return Err(err);
            }
        }
        let result = fetch_rci_get_from(addr, path, token.as_deref()).await;
        let mut auth = self.auth.lock().await;
        // A late response cannot undo a credential change or a newer check.
        if auth.key == Some(key) && auth.last_decision.is_none_or(|last| started >= last) {
            auth.denied = match &result {
                Err(e @ (RciError::AccessDenied | RciError::TokenRequired)) => {
                    Some((Instant::now() + RCI_AUTH_BACKOFF, *e))
                }
                Ok(_) => None,
                Err(_) => return result,
            };
            auth.last_decision = Some(started);
        }
        result
    }
}

async fn get(path: &str, manual: bool) -> Result<String, RciError> {
    ACCESS
        .get(
            rci_default_addr(),
            path,
            &token_path(&crate::platform::paths().root),
            manual,
        )
        .await
}

pub async fn policies(manual: bool) -> Result<Vec<Policy>, RciError> {
    parse_policies(&get(POLICY_PATH, manual).await?)
}

// Unlike UI device discovery, policy enforcement must not interpret a failed
// or truncated read as an empty list of clients denied by the firmware.
pub async fn policy_hosts() -> Result<Vec<KeeneticHostEntry>, RciError> {
    let raw = get(HOTSPOT_PATH, false).await?;
    parse_policy_hosts(&raw)
}

fn parse_policy_hosts(raw: &str) -> Result<Vec<KeeneticHostEntry>, RciError> {
    use RciError::InvalidResponse;
    let v: Value = serde_json::from_str(raw).map_err(|_| InvalidResponse)?;
    if v.as_object().is_some_and(|obj| obj.is_empty()) {
        return Ok(Vec::new());
    }
    let hosts = v
        .as_array()
        .or_else(|| v.get("host")?.as_array())
        .or_else(|| v.pointer("/show/ip/hotspot/host")?.as_array())
        .ok_or(InvalidResponse)?;
    if v.get("status").is_some() || hosts.len() > RCI_MAX_HOTSPOT_ENTRIES {
        return Err(InvalidResponse);
    }
    let mut entries = Vec::new();
    for host in hosts {
        let Some(mut entry) = parse_single_host_entry(host) else {
            if non_empty_str(host, "access") == Some("deny") {
                return Err(InvalidResponse);
            }
            continue;
        };
        if entry.denied {
            entry.mac = crate::store::normalize_lladdr(&entry.mac).ok_or(InvalidResponse)?;
        }
        entries.push(entry);
    }
    Ok(entries)
}

async fn fetch_rci_get_from(
    addr: SocketAddr,
    path: &str,
    token: Option<&str>,
) -> Result<String, RciError> {
    use RciError::{InvalidResponse, Unavailable};
    if !addr.ip().is_loopback()
        || !matches!(
            path,
            "/rci/show/version" | "/rci/show/interface" | POLICY_PATH | HOTSPOT_PATH
        )
    {
        return Err(InvalidResponse);
    }
    let max_wire_bytes = RCI_MAX_HEADER_BYTES + RCI_MAX_BODY_BYTES + 4;
    let fut = async move {
        let mut stream = TcpStream::connect(addr).await.map_err(|_| Unavailable)?;
        let auth = token
            .map(|token| format!("X-NDMA-TKN: {token}\r\n"))
            .unwrap_or_default();
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {}\r\nAccept: application/json\r\n{auth}Connection: close\r\n\r\n",
            addr
        );
        stream
            .write_all(req.as_bytes())
            .await
            .map_err(|_| Unavailable)?;
        stream.flush().await.map_err(|_| Unavailable)?;

        let mut buf = Vec::with_capacity(4096);
        let mut chunk = [0u8; 4096];
        let mut headers_parsed = false;
        let mut expected_total: Option<usize> = None;
        loop {
            let n = stream.read(&mut chunk).await.map_err(|_| Unavailable)?;
            if n == 0 {
                break;
            }
            if buf.len().checked_add(n).ok_or(InvalidResponse)? > max_wire_bytes {
                return Err(InvalidResponse);
            }
            buf.extend_from_slice(&chunk[..n]);
            if !headers_parsed {
                if let Some(end) = buf.windows(2).position(|w| w == b"\r\n")
                    && let Ok(line) = std::str::from_utf8(&buf[..end])
                    && line.starts_with("HTTP/1.")
                    && let Some(code) = line.split_ascii_whitespace().nth(1)
                {
                    if code.starts_with('5') {
                        return Err(Unavailable);
                    }
                    if matches!(code, "401" | "403") {
                        return Err(if token.is_some() {
                            RciError::AccessDenied
                        } else {
                            RciError::TokenRequired
                        });
                    }
                }
                match inspect_expected_total_len(&buf) {
                    Some(Ok(total)) => {
                        headers_parsed = true;
                        expected_total = total;
                    }
                    Some(Err(())) => return Err(InvalidResponse),
                    None if buf.len() > RCI_MAX_HEADER_BYTES + 4 => return Err(InvalidResponse),
                    None => {}
                }
            }
            if let Some(total) = expected_total
                && buf.len() >= total
            {
                break;
            }
        }
        parse_http_response(&buf, RCI_MAX_BODY_BYTES).ok_or(InvalidResponse)
    };

    tokio::time::timeout(RCI_TIMEOUT, fut)
        .await
        .map_err(|_| Unavailable)?
}

fn rci_default_addr() -> SocketAddr {
    SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), RCI_DEFAULT_PORT)
}

/// Query Keenetic local RCI `/rci/show/version`.
pub async fn fetch_rci_version() -> Option<KeeneticVersionInfo> {
    let raw = get("/rci/show/version", false).await.ok()?;
    parse_rci_version_json(&raw)
}

pub async fn fetch_rci_hotspot_devices() -> Vec<KeeneticHostEntry> {
    get(HOTSPOT_PATH, false)
        .await
        .map(|s| parse_rci_hotspot_json(&s))
        .unwrap_or_default()
}

pub async fn fetch_rci_interfaces() -> Vec<String> {
    get("/rci/show/interface", false)
        .await
        .map(|s| parse_rci_interfaces_json(&s))
        .unwrap_or_default()
}

impl RciError {
    /// Stable machine-readable code for API responses (`/api/keenetic/*`).
    pub fn as_code(self) -> &'static str {
        match self {
            Self::TokenRequired => "rci_token_missing",
            Self::InvalidTokenFile => "rci_token_unreadable",
            Self::AccessDenied => "unauthorized",
            Self::Unavailable => "network",
            Self::InvalidResponse => "malformed",
        }
    }
}

/// Status of the RCI token file, surfaced by `GET /api/keenetic/rci-token`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RciTokenStatus {
    pub present: bool,
    pub valid: Option<bool>,
}

fn validate_token_value(s: &str) -> Result<String, RciError> {
    let token = s.trim();
    if token.is_empty()
        || token.len() > RCI_MAX_TOKEN_BYTES
        || !token.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err(RciError::InvalidTokenFile);
    }
    Ok(token.to_owned())
}

/// Persist (or remove, when empty) the RCI token used by the panel.
/// The panel never returns the plaintext token to the caller.
pub async fn write_rci_token(token: &str) -> Result<(), RciError> {
    let root = &crate::platform::paths().root;
    let private = root.join(PRIVATE_DIR).join("token");
    let legacy = root.join(RCI_TOKEN_FILE);

    if token.trim().is_empty() {
        let _ = tokio::fs::remove_file(&private).await;
        let _ = tokio::fs::remove_file(&legacy).await;
        return Ok(());
    }

    let value = validate_token_value(token)?;
    let dir = private.parent().ok_or(RciError::InvalidTokenFile)?;
    tokio::fs::create_dir_all(dir)
        .await
        .map_err(|_| RciError::InvalidTokenFile)?;

    let tmp = private.with_extension(format!("tmp.{}", std::process::id()));
    if tokio::fs::write(&tmp, format!("{value}\n"))
        .await
        .is_err()
    {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(RciError::InvalidTokenFile);
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = tokio::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)).await;
    }
    if tokio::fs::rename(&tmp, &private).await.is_err() {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(RciError::InvalidTokenFile);
    }
    // Drop the legacy path so the private directory wins on the next read.
    let _ = tokio::fs::remove_file(&legacy).await;
    Ok(())
}

/// Whether the RCI token file exists and whether it currently authenticates.
pub async fn rci_token_status() -> RciTokenStatus {
    let path = token_path(&crate::platform::paths().root);
    let present = read_rci_token(&path).await.ok().flatten().is_some();
    let valid = match get("/rci/show/version", true).await {
        Ok(_) => Some(true),
        Err(RciError::AccessDenied | RciError::TokenRequired) => Some(false),
        Err(_) => None,
    };
    RciTokenStatus { present, valid }
}

fn generated_token(stdout: &str) -> Option<&str> {
    let mut lines = stdout.lines().map(str::trim).filter(|l| !l.is_empty());
    let value = lines.find_map(|l| l.strip_prefix("value:"))?.trim();
    let token = if value.is_empty() {
        lines.next()?
    } else {
        value
    };
    (!token.contains(':')).then_some(token)
}

#[cfg(target_os = "linux")]
fn save_token(dir: &Path, token: &str) -> anyhow::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    if let Err(e) = std::fs::DirBuilder::new().mode(0o700).create(dir)
        && e.kind() != std::io::ErrorKind::AlreadyExists
    {
        return Err(e.into());
    }
    let meta = std::fs::symlink_metadata(dir)?;
    anyhow::ensure!(
        meta.is_dir()
            && meta.uid() == std::fs::metadata("/proc/self")?.uid()
            && meta.permissions().mode() & 0o7777 == 0o700,
        "RCI private directory must be owned by this user with mode 0700"
    );
    let path = dir.join("token");
    if let Ok(existing) = std::fs::symlink_metadata(&path) {
        anyhow::ensure!(
            existing.is_file() && existing.uid() == meta.uid() && existing.nlink() == 1,
            "Unsafe RCI token file"
        );
    }
    crate::crypto_gen::write_bytes_with_mode_if_changed(&path, token.as_bytes(), 0o600)?;
    let saved = std::fs::symlink_metadata(path)?;
    anyhow::ensure!(
        saved.is_file()
            && saved.uid() == meta.uid()
            && saved.permissions().mode() & 0o7777 == 0o600,
        "Invalid RCI token permissions"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
fn hidden_token() -> anyhow::Result<String> {
    use std::io::Read;
    struct Restore(libc::termios);
    impl Drop for Restore {
        fn drop(&mut self) {
            // SAFETY: self.0 is the saved terminal state for this fd.
            unsafe {
                libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, &self.0);
            }
        }
    }
    let mut state = std::mem::MaybeUninit::uninit();
    // SAFETY: tcgetattr initializes the entire termios on success.
    let mut attrs = unsafe {
        anyhow::ensure!(
            libc::tcgetattr(libc::STDIN_FILENO, state.as_mut_ptr()) == 0,
            "Cannot read terminal attributes"
        );
        state.assume_init()
    };
    let restore = Restore(attrs);
    // Canonical input ends on newline or Ctrl-C. The latter is rejected as
    // input instead of interrupting the process before the echo is restored.
    attrs.c_lflag |= libc::ICANON;
    attrs.c_lflag &= !(libc::ECHO | libc::ECHONL | libc::ISIG | libc::IEXTEN);
    attrs.c_cc[libc::VEOL] = 3;
    // SAFETY: attrs is initialized and valid throughout tcsetattr.
    anyhow::ensure!(
        unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, &attrs) } == 0,
        "Cannot disable terminal echo"
    );
    eprintln!("Enter the Keenetic access token (input hidden):");
    let mut buf = [0; RCI_MAX_TOKEN_BYTES + 2];
    let len = std::io::stdin().lock().read(&mut buf)?;
    drop(restore);
    eprintln!();
    let line = buf[..len]
        .strip_suffix(b"\n")
        .ok_or_else(|| anyhow::anyhow!("Input interrupted or too long"))?;
    Ok(std::str::from_utf8(line)?.to_owned())
}

// Local entry point only, before CLI forwarding and RPC dispatch.
#[cfg(target_os = "linux")]
pub fn setup_token(generate: bool) -> anyhow::Result<()> {
    use std::io::IsTerminal;
    use std::process::Command;
    anyhow::ensure!(crate::platform::is_keenetic(), "Keenetic only");
    let input = std::io::stdin();
    anyhow::ensure!(input.is_terminal(), "Use the router's interactive terminal");
    let token = if generate {
        eprintln!("Issue a new access token named Tachyon in Keenetic? Type YES to confirm.");
        let mut answer = String::new();
        input.read_line(&mut answer)?;
        anyhow::ensure!(answer.trim() == "YES", "Cancelled");
        use std::os::unix::fs::MetadataExt;
        let path = std::env::var_os("PATH").unwrap_or_default();
        let ndmc = std::env::split_paths(&path)
            .chain(["/bin", "/sbin", "/usr/bin", "/usr/sbin"].map(std::path::PathBuf::from))
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join("ndmc"))
            .find(|bin| {
                bin.metadata()
                    .is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0)
            })
            .ok_or_else(|| anyhow::anyhow!("Cannot find ndmc in PATH"))?;
        let output = Command::new(ndmc)
            .args(["-c", "authentication token generate Tachyon"])
            .output()?;
        anyhow::ensure!(output.status.success(), "NDMC token generation failed");
        eprintln!(
            "A Tachyon token may have been issued. If setup fails, review and revoke it in Keenetic."
        );
        generated_token(std::str::from_utf8(&output.stdout).unwrap_or_default())
            .ok_or_else(|| {
                anyhow::anyhow!("No token returned by NDMC. Check Keenetic access tokens.")
            })?
            .to_owned()
    } else {
        hidden_token()?
    };
    anyhow::ensure!(
        !token.is_empty()
            && token.len() <= RCI_MAX_TOKEN_BYTES
            && token.bytes().all(|c| c.is_ascii_graphic()),
        "Invalid token format"
    );
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let raw = rt.block_on(fetch_rci_get_from(
        rci_default_addr(),
        POLICY_PATH,
        Some(&token),
    ))?;
    parse_policies(&raw)?;
    let root = &crate::platform::paths().root;
    save_token(&root.join(PRIVATE_DIR), &token)?;
    if root.join(RCI_TOKEN_FILE).exists() {
        eprintln!("The private token takes precedence over the legacy token file.");
    }
    println!("Keenetic RCI access verified. Token saved locally.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    fn token_test_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("tachyon-rci-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn test_rci_token_file_validation_fails_closed() {
        let access = Access::default();
        let dir = token_test_dir("validation");
        let path = dir.join("token");
        assert_eq!(read_rci_token(&path).await, Ok(None));
        #[cfg(unix)]
        {
            let link = dir.join("dangling");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            assert!(read_rci_token(&link).await.is_err());
            let sock = dir.join("not-regular");
            let _guard = std::os::unix::net::UnixListener::bind(&sock).unwrap();
            assert!(read_rci_token(&sock).await.is_err());
        }
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        for value in [
            Vec::new(),
            b" \r\n".to_vec(),
            b"fake\r\nInjected: header".to_vec(),
            b"two words".to_vec(),
            vec![0xff],
            vec![b'a'; RCI_MAX_TOKEN_BYTES + 1],
        ] {
            tokio::fs::write(&path, value).await.unwrap();
            assert!(read_rci_token(&path).await.is_err());
            assert!(
                access
                    .get(addr, "/rci/show/version", &path, false)
                    .await
                    .is_err()
            );
        }
        // A directory cannot be read as a token, even when tests run as root.
        assert!(
            access
                .get(addr, "/rci/show/version", &dir, false)
                .await
                .is_err()
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(50), listener.accept())
                .await
                .is_err()
        );
        tokio::fs::remove_dir_all(dir).await.unwrap();
    }

    #[tokio::test]
    async fn test_rci_token_file_on_wire_rotation_legacy_and_denial() {
        let access = Access::default();
        let dir = token_test_dir("wire");
        let path = dir.join("token");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for (endpoint, expected_token, status) in [
                ("/rci/show/version", None, "200 OK"),
                ("/rci/show/version", Some("fake-token-one"), "200 OK"),
                ("/rci/show/ip/hotspot", Some("fake-token-two"), "200 OK"),
                (
                    "/rci/show/interface",
                    Some("fake-token-two"),
                    "403 Forbidden",
                ),
            ] {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).await.unwrap();
                    request.push(byte[0]);
                    assert!(request.len() < 4096);
                }
                let request = String::from_utf8(request).unwrap();
                assert!(request.starts_with(&format!("GET {endpoint} HTTP/1.1\r\n")));
                let headers: Vec<_> = request
                    .lines()
                    .filter(|line| line.starts_with("X-NDMA-TKN:"))
                    .collect();
                let expected = expected_token.map(|token| format!("X-NDMA-TKN: {token}"));
                assert_eq!(
                    headers,
                    expected.iter().map(String::as_str).collect::<Vec<_>>()
                );
                stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}").as_bytes()).await.unwrap();
            }
            // A rejected credential must not trigger an anonymous retry.
            assert!(
                tokio::time::timeout(Duration::from_millis(50), listener.accept())
                    .await
                    .is_err()
            );
        });
        assert_eq!(
            access
                .get(addr, "/rci/show/version", &path, false)
                .await
                .ok()
                .as_deref(),
            Some("{}")
        );
        tokio::fs::write(&path, "fake-token-one\r\n").await.unwrap();
        assert_eq!(
            access
                .get(addr, "/rci/show/version", &path, false)
                .await
                .ok()
                .as_deref(),
            Some("{}")
        );
        tokio::fs::write(&path, "fake-token-two\n").await.unwrap();
        assert_eq!(
            access
                .get(addr, "/rci/show/ip/hotspot", &path, false)
                .await
                .ok()
                .as_deref(),
            Some("{}")
        );
        assert!(
            access.get(addr, "/rci/show/interface", &path, false).await
                == Err(RciError::AccessDenied)
        );
        server.await.unwrap();
        tokio::fs::remove_dir_all(dir).await.unwrap();
    }

    #[test]
    fn test_parse_rci_version_json_real_payload() {
        let raw = r#"{
            "release": "4.2.3",
            "sandbox": "stable",
            "title": "4.2.3",
            "ndm": {
                "exact": "0-4.2.3",
                "cdate": "01 Jan 2025"
            },
            "model": "Ultra (KN-1811)",
            "hw_version": "18110000",
            "hw_id": "KN-1811",
            "device": "Keenetic Ultra"
        }"#;
        let info = parse_rci_version_json(raw).expect("version parsed");
        assert_eq!(info.model, "Ultra (KN-1811)");
        assert_eq!(info.release, "4.2.3");
        assert_eq!(info.ndms, "0-4.2.3");
        assert_eq!(info.hw_id, "KN-1811");

        assert!(parse_rci_version_json("{}").is_none());
        assert!(parse_rci_version_json("not-json").is_none());
    }

    #[test]
    fn test_parse_rci_hotspot_json_object_and_array() {
        let raw_obj = r#"{
            "host": [
                {
                    "mac": "AA:BB:CC:DD:EE:01",
                    "ip": "192.168.1.42",
                    "hostname": "workstation",
                    "name": "Office PC",
                    "interface": {
                        "id": "Bridge0",
                        "name": "Home"
                    },
                    "active": true
                },
                {
                    "mac": "AA:BB:CC:DD:EE:02",
                    "ip": "192.168.1.55",
                    "hostname": "printer",
                    "interface": "br0",
                    "active": false
                }
            ]
        }"#;
        let hosts = parse_rci_hotspot_json(raw_obj);
        assert_eq!(hosts.len(), 2);
        assert_eq!(hosts[0].ip, "192.168.1.42");
        assert_eq!(hosts[0].mac, "aa:bb:cc:dd:ee:01");
        assert_eq!(hosts[0].name, "Office PC");
        assert_eq!(hosts[0].interface, "Home");
        assert!(hosts[0].active);
        assert_eq!(hosts[1].name, "printer");
        assert_eq!(hosts[1].interface, "br0");
        assert!(!hosts[1].active);

        let raw_arr = r#"[
            {"mac": "11:22:33:44:55:66", "ip": "192.168.1.99", "name": "Phone", "active": true}
        ]"#;
        let hosts_arr = parse_rci_hotspot_json(raw_arr);
        assert_eq!(hosts_arr.len(), 1);
        assert_eq!(hosts_arr[0].ip, "192.168.1.99");
        assert_eq!(hosts_arr[0].name, "Phone");
    }

    #[test]
    fn test_parse_rci_interfaces_json_map_and_array() {
        let raw_map = r#"{
            "Bridge0": {
                "id": "Bridge0",
                "interface-name": "Home",
                "type": "Bridge",
                "state": "up"
            },
            "ISP": {
                "id": "ISP",
                "type": "Ethernet",
                "state": "up"
            },
            "Wireguard0": {
                "type": "Wireguard",
                "state": "up"
            }
        }"#;
        let ifaces = parse_rci_interfaces_json(raw_map);
        assert_eq!(ifaces, vec!["Bridge0", "ISP", "Wireguard0"]);

        let raw_arr = r#"[{"id":"Bridge0"},{"interface-name":"Guest"},"ISP"]"#;
        let ifaces_arr = parse_rci_interfaces_json(raw_arr);
        assert_eq!(ifaces_arr, vec!["Bridge0", "Guest", "ISP"]);
    }

    #[tokio::test]
    async fn test_fetch_rci_http_client_content_length_chunked_and_limit() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();

        let server = tokio::spawn(async move {
            // 1. Standard 200 OK with Content-Length
            {
                let (mut s1, _) = listener.accept().await.unwrap();
                let mut req_buf = [0u8; 512];
                let _ = s1.read(&mut req_buf).await;
                let body = r#"{"model":"Peak (KN-2710)","release":"4.2.1","hw_id":"KN-2710"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = s1.write_all(resp.as_bytes()).await;
                let _ = s1.shutdown().await;
            }

            // 2. Chunked 200 OK
            {
                let (mut s2, _) = listener.accept().await.unwrap();
                let mut req_buf = [0u8; 512];
                let _ = s2.read(&mut req_buf).await;
                let chunk_part = r#"{"Bridge0":{"id":"Bridge0"}}"#;
                let resp2 = format!(
                    "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
                    chunk_part.len(),
                    chunk_part
                );
                let _ = s2.write_all(resp2.as_bytes()).await;
                let _ = s2.shutdown().await;
            }

            // 3. Oversized body (> 512 KiB) must be rejected
            {
                let (mut s3, _) = listener.accept().await.unwrap();
                let mut req_buf = [0u8; 512];
                let _ = s3.read(&mut req_buf).await;
                let huge = "a".repeat(RCI_MAX_BODY_BYTES + 1024);
                let resp3 = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    huge.len(),
                    huge
                );
                let _ = s3.write_all(resp3.as_bytes()).await;
                let _ = s3.shutdown().await;
            }
        });

        let raw1 = fetch_rci_get_from(addr, "/rci/show/version", None)
            .await
            .expect("first response");
        let ver = parse_rci_version_json(&raw1).expect("parsed version");
        assert_eq!(ver.model, "Peak (KN-2710)");

        let raw2 = fetch_rci_get_from(addr, "/rci/show/interface", None)
            .await
            .expect("chunked response");
        assert_eq!(parse_rci_interfaces_json(&raw2), vec!["Bridge0"]);

        let raw3 = fetch_rci_get_from(addr, POLICY_PATH, None).await;
        assert!(raw3.is_err());

        server.await.unwrap();
    }
    #[test]
    fn catalog_is_strict_and_does_not_confuse_empty_with_unavailable() {
        let p=parse_policies(r#"{"Policy2":{"mark":"ffffaaa","description":"Office"},"Policy0":{"mark":"0xffffaab","description":"Office"}}"#).unwrap();
        assert_eq!((p[0].id.as_str(), p[1].mark), ("Policy0", 0x0ffffaaa));
        assert!(parse_policies("{}").unwrap().is_empty());
        for raw in [
            r#"{"Policy1":{"mark":"20000000"}}"#,
            r#"{"bad name":{"mark":"1"}}"#,
            r#"{"status":{"message":"error"}}"#,
            r#"{"VPN":{},"VPN":{}}"#,
            r#"{"Policy1":{"mark":"1"},"Policy1":{"mark":"2"}}"#,
            r#"{"Policy1":{"mark":"1"},"Policy2":{"mark":"00001"}}"#,
            r#"{"Policy1":{"mark":"zz"}}"#,
            "[]",
            "null",
            "{",
            r#"{"status":"error"}"#,
        ] {
            assert_eq!(parse_policies(raw), Err(RciError::InvalidResponse));
        }
        let h = parse_policy_hosts(
            r#"{"host":[{"access":"deny","policy":"Policy2","mac":"AA:BB:CC:DD:EE:FF"}]}"#,
        )
        .unwrap();
        assert!(h[0].denied);
        assert_eq!(h[0].policy, "Policy2");
        assert!(parse_policy_hosts(r#"{"host":[{"access":"deny","mac":"invalid"}]}"#).is_err());
        assert!(parse_policy_hosts(r#"{"host":[{"access":"deny","mac":null}]}"#).is_err());
        assert!(parse_policy_hosts("{}").unwrap().is_empty());
        assert!(parse_policy_hosts(r#"{"status":"error","host":[]}"#).is_err());
        assert!(parse_policy_hosts(r#"{"host":{}}"#).is_err());
        let rows = parse_policy_hosts(r#"{"host":[{},{"name":"old"},{"ip":"192.0.2.1"},{"access":"deny","mac":"AA-BB-CC-DD-EE-FF"}]}"#).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].mac, "aa:bb:cc:dd:ee:ff");
        assert!(rows[1].denied);
        assert!(
            parse_http_response(b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\n{}", 1024).is_none()
        );
    }

    #[tokio::test]
    async fn concurrent_rci_calls_do_not_hold_the_auth_lock_or_replay_late_denials() {
        let access = Access::default();
        let file = token_test_dir("parallel").join("token");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let first = access.get(addr, POLICY_PATH, &file, false);
        let second = async {
            let (mut slow, _) = listener.accept().await.unwrap();
            let mut buf = [0; 512];
            assert!(slow.read(&mut buf).await.unwrap() > 0);
            let serve = async {
                let (mut fast, _) = listener.accept().await.unwrap();
                assert!(fast.read(&mut buf).await.unwrap() > 0);
                fast.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}")
                    .await
                    .unwrap();
            };
            let (reply, ()) = tokio::join!(access.get(addr, HOTSPOT_PATH, &file, false), serve);
            assert_eq!(reply.unwrap(), "{}");
            slow.write_all(b"HTTP/1.1 401 Test\r\nContent-Length: 0\r\n\r\n")
                .await
                .unwrap();
        };
        let (reply, ()) = tokio::time::timeout(RCI_TIMEOUT, async { tokio::join!(first, second) })
            .await
            .unwrap();
        assert_eq!(reply, Err(RciError::TokenRequired));
        assert!(access.auth.lock().await.denied.is_none());
        std::fs::remove_dir(file.parent().unwrap()).unwrap();
    }

    #[tokio::test]
    async fn policy_auth_backoff_expires_or_can_be_bypassed_by_manual_check_or_rotation() {
        let access = Access::default();
        let dir = token_test_dir("pause");
        let file = dir.join("token");
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            for code in [401, 503, 403, 200, 403, 200, 302] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0; 512];
                let n = socket.read(&mut buf).await.unwrap();
                assert!(buf[..n].starts_with(b"GET /rci/show/ip/policy "));
                socket
                    .write_all(
                        format!("HTTP/1.1 {code} Test\r\nContent-Length: 2\r\n\r\n{{}}").as_bytes(),
                    )
                    .await
                    .unwrap();
            }
            let _silent = listener.accept().await.unwrap();
            tokio::time::sleep(RCI_TIMEOUT + Duration::from_millis(100)).await;
        });
        assert_eq!(
            access.get(addr, POLICY_PATH, &file, false).await,
            Err(RciError::TokenRequired)
        );
        assert_eq!(
            access.get(addr, HOTSPOT_PATH, &file, false).await,
            Err(RciError::TokenRequired)
        );
        assert_eq!(
            access.get(addr, POLICY_PATH, &file, true).await,
            Err(RciError::Unavailable)
        );
        assert_eq!(
            access.get(addr, HOTSPOT_PATH, &file, false).await,
            Err(RciError::TokenRequired)
        );
        std::fs::write(&file, "fixture").unwrap();
        assert_eq!(
            access.get(addr, POLICY_PATH, &file, false).await,
            Err(RciError::AccessDenied)
        );
        assert_eq!(
            access.get(addr, HOTSPOT_PATH, &file, false).await,
            Err(RciError::AccessDenied)
        );
        assert_eq!(
            access.get(addr, POLICY_PATH, &file, true).await.unwrap(),
            "{}"
        );
        assert_eq!(
            access.get(addr, POLICY_PATH, &file, false).await,
            Err(RciError::AccessDenied)
        );
        {
            let mut auth = access.auth.lock().await;
            let expiry = &mut auth.denied.as_mut().unwrap().0;
            assert!(*expiry > Instant::now());
            *expiry -= RCI_AUTH_BACKOFF;
        }
        assert_eq!(
            access.get(addr, POLICY_PATH, &file, false).await.unwrap(),
            "{}"
        );
        assert_eq!(
            access
                .get(addr, "/rci/show/version\r\n", &file, false)
                .await,
            Err(RciError::InvalidResponse)
        );
        assert_eq!(
            access.get(addr, POLICY_PATH, &file, false).await,
            Err(RciError::InvalidResponse)
        );
        assert_eq!(
            access.get(addr, POLICY_PATH, &file, false).await,
            Err(RciError::Unavailable)
        );
        server.await.unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn token_setup_uses_private_atomic_files() {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(generated_token(" value: \n sample\n"), Some("sample"));
        assert_eq!(generated_token("value: sample\n"), Some("sample"));
        assert!(generated_token("error").is_none());
        assert!(generated_token("value:\n key:").is_none());
        let root = token_test_dir("save");
        let dir = root.join(PRIVATE_DIR);
        std::fs::create_dir(root.join("etc")).unwrap();
        assert_eq!(token_path(&root), root.join(RCI_TOKEN_FILE));
        save_token(&dir, "first").unwrap();
        save_token(&dir, "second").unwrap();
        let file = dir.join("token");
        assert_eq!(token_path(&root), file);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "second");
        for (path, mode) in [(&dir, 0o700), (&file, 0o600)] {
            assert_eq!(
                std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
                mode
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }
}
