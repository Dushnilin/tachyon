//! OpenWrt Full isolated WAN HTTPS publication for `/sub/<token>` server subscriptions.
//!
//! Creates a dedicated `uhttpd.tachyon_sub` HTTPS-only instance serving ONLY a
//! locked-down CGI gatekeeper at `/www-tachyon-sub/cgi-bin/sub` that forwards
//! validated `/sub/<token>[/<client_sub_id>]` requests over loopback to the local
//! Tachyon panel, while returning 403/404 for `/` and all panel/API/ubus paths.

use std::path::Path;
use std::time::Duration;

use serde::Serialize;
use tokio::process::Command;

use crate::store::RouterStoreData;

pub(crate) const SUB_WAN_DOCROOT: &str = "/www-tachyon-sub";
pub(crate) const SUB_WAN_CGI_PATH: &str = "/www-tachyon-sub/cgi-bin/sub";
pub(crate) const SUB_WAN_DEFAULT_PORT: u16 = 8449;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct SubWanPreflightReport {
    pub ready: bool,
    pub enabled: bool,
    pub openwrt_uhttpd_available: bool,
    pub domain: String,
    pub port: u16,
    pub cert_path: String,
    pub key_path: String,
    pub issues: Vec<String>,
    pub wan_url: String,
}

fn is_valid_sub_wan_port(port: u16) -> bool {
    port == 443 || port >= 1024
}

fn host_is_private_or_loopback(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    if h.is_empty() || h == "localhost" || h.ends_with(".local") || h.ends_with(".lan") {
        return true;
    }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
                    || (v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64)
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || ((v6.segments()[0] & 0xfe00) == 0xfc00)
                    || ((v6.segments()[0] & 0xffc0) == 0xfe80)
            }
        };
    }
    false
}

fn check_pem_file_readable(path: &str, label: &str) -> Option<String> {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return Some(format!("Не указан путь к файлу {label}"));
    }
    let p = Path::new(trimmed);
    if !p.is_absolute() {
        return Some(format!("Путь к файлу {label} должен быть абсолютным"));
    }
    if trimmed.contains("..") {
        return Some(format!("Путь к файлу {label} не должен содержать '..'"));
    }
    let Ok(raw) = std::fs::read_to_string(p) else {
        return Some(format!("Файл {label} ({trimmed}) недоступен для чтения"));
    };
    if !raw.contains("-----BEGIN ") {
        return Some(format!(
            "Файл {label} ({trimmed}) не содержит PEM-заголовок"
        ));
    }
    None
}

/// Detect port conflicts against panel, Clash API, internal TProxy/DNS ports, and enabled inbounds.
pub(crate) fn find_sub_wan_port_conflict(store: &RouterStoreData, port: u16) -> Option<String> {
    if port == 0 || !is_valid_sub_wan_port(port) {
        return Some("Порт публикации должен быть 443 или в диапазоне 1024..65535".to_string());
    }
    if port == store.settings.listen_port {
        return Some(format!("Порт {port} уже занят веб-панелью Tachyon"));
    }
    if let Some(clash_port) = store
        .settings
        .clash_api_addr
        .rsplit(':')
        .next()
        .and_then(|s| s.parse::<u16>().ok())
        && clash_port == port
    {
        return Some(format!("Порт {port} уже занят Clash API"));
    }
    if matches!(port, 53 | 80 | 1602 | 1603 | 1604) {
        return Some(format!(
            "Порт {port} зарезервирован системными службами роутера"
        ));
    }
    for srv in store.servers.iter().filter(|s| s.enabled) {
        if srv.listen_port == port {
            return Some(format!(
                "Порт {port} уже занят входящим сервером '{}'",
                if srv.label.trim().is_empty() {
                    &srv.id
                } else {
                    &srv.label
                }
            ));
        }
    }
    None
}

pub(crate) fn effective_sub_wan_port(store: &RouterStoreData) -> u16 {
    if store.settings.server_sub_wan_port > 0 {
        store.settings.server_sub_wan_port
    } else {
        SUB_WAN_DEFAULT_PORT
    }
}

pub(crate) fn effective_sub_wan_domain(store: &RouterStoreData) -> String {
    let explicit = store.settings.server_sub_wan_domain.trim();
    if !explicit.is_empty() {
        explicit.to_string()
    } else {
        store.settings.server_subscription_host.trim().to_string()
    }
}

/// Run strict preflight validation before enabling or syncing WAN HTTPS subscription publication.
pub(crate) fn check_sub_wan_preflight(
    store: &RouterStoreData,
    require_files_on_disk: bool,
) -> SubWanPreflightReport {
    let port = effective_sub_wan_port(store);
    let domain = effective_sub_wan_domain(store);
    let cert_path = store.settings.server_sub_wan_cert.trim().to_string();
    let key_path = store.settings.server_sub_wan_key.trim().to_string();
    let uhttpd_present = cfg!(target_os = "linux")
        && Path::new("/etc/config/uhttpd").is_file()
        && Path::new("/etc/init.d/uhttpd").is_file();

    let mut issues = Vec::new();
    if !store.settings.server_subscription_enabled {
        issues.push("Сначала включите публикацию подписок серверов".to_string());
    }
    if store.settings.server_subscription_token.trim().len() < 32 {
        issues.push("Токен подписки слишком короткий (требуется минимум 32 символа)".to_string());
    }
    if host_is_private_or_loopback(&domain) {
        issues.push(
            "Укажите внешний домен или публичный IP для WAN-публикации (не localhost и не LAN IP)"
                .to_string(),
        );
    }
    if let Some(conflict) = find_sub_wan_port_conflict(store, port) {
        issues.push(conflict);
    }
    if require_files_on_disk {
        if let Some(err) = check_pem_file_readable(&cert_path, "TLS-сертификата") {
            issues.push(err);
        }
        if let Some(err) = check_pem_file_readable(&key_path, "приватного TLS-ключа")
        {
            issues.push(err);
        }
    } else {
        if cert_path.is_empty() || !cert_path.starts_with('/') {
            issues.push("Укажите абсолютный путь к TLS-сертификату".to_string());
        }
        if key_path.is_empty() || !key_path.starts_with('/') {
            issues.push("Укажите абсолютный путь к приватному TLS-ключу".to_string());
        }
    }

    let tok = store.settings.server_subscription_token.trim();
    let wan_url = if !domain.is_empty() && !tok.is_empty() {
        if port == 443 {
            format!("https://{domain}/sub/{tok}")
        } else {
            format!("https://{domain}:{port}/sub/{tok}")
        }
    } else {
        String::new()
    };

    SubWanPreflightReport {
        ready: issues.is_empty(),
        enabled: store.settings.server_sub_wan_enabled,
        openwrt_uhttpd_available: uhttpd_present,
        domain,
        port,
        cert_path,
        key_path,
        issues,
        wan_url,
    }
}

/// Validate a request URI for the isolated WAN subscription CGI wrapper.
/// Strictly permits only `/sub/<token>` or `/sub/<token>/<client_sub_id>` with optional query.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn classify_sub_wan_request_uri(method: &str, request_uri: &str) -> Result<String, u16> {
    if !matches!(method, "GET" | "HEAD") {
        return Err(405);
    }
    let (path, query) = request_uri
        .split_once('?')
        .map_or((request_uri, ""), |(p, q)| (p, q));
    if path.is_empty() || path == "/" {
        return Err(403);
    }
    if path.contains("..") || path.contains('\\') || path.contains('\0') {
        return Err(404);
    }
    let Some(rest) = path.strip_prefix("/sub/") else {
        return Err(404);
    };
    let mut segs = rest.split('/');
    let Some(tok) = segs.next() else {
        return Err(404);
    };
    let client_opt = segs.next();
    if segs.next().is_some() {
        return Err(404);
    }
    let valid_tok = (32..=128).contains(&tok.len())
        && tok
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
    if !valid_tok {
        return Err(404);
    }
    if let Some(cli) = client_opt {
        let valid_cli = (1..=64).contains(&cli.len())
            && cli
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'));
        if !valid_cli {
            return Err(404);
        }
    }
    if query
        .bytes()
        .any(|b| b.is_ascii_control() || b == b' ' || b == b'\r' || b == b'\n')
    {
        return Err(400);
    }
    Ok(if query.is_empty() {
        path.to_string()
    } else {
        format!("{path}?{query}")
    })
}

/// Render the isolated POSIX shell CGI gatekeeper script for `/www-tachyon-sub/cgi-bin/sub`.
/// Never logs tokens or URIs, rejects `/` with 403 and any non-`/sub/<token>` path with 404,
/// and proxies only validated subscription paths over loopback to the local panel.
pub(crate) fn render_sub_wan_cgi_script(panel_port: u16, public_domain: &str) -> String {
    let safe_domain: String = public_domain
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
        .collect();
    format!(
        r#"#!/bin/sh
# Isolated HTTPS subscription gateway managed by Tachyon.
# Strictly exposes only /sub/<token>[/<client_id>] without panel, API, or ubus access.
METHOD="${{REQUEST_METHOD:-GET}}"
URI="${{REQUEST_URI:-/}}"
if [ "$METHOD" != "GET" ] && [ "$METHOD" != "HEAD" ]; then
  printf 'Status: 405 Method Not Allowed\r\nCache-Control: no-store\r\nContent-Type: text/plain\r\n\r\nMethod Not Allowed\n'
  exit 0
fi
PATH_ONLY="${{URI%%\?*}}"
if [ "$PATH_ONLY" = "/" ] || [ -z "$PATH_ONLY" ]; then
  printf 'Status: 403 Forbidden\r\nCache-Control: no-store\r\nContent-Type: text/plain\r\n\r\nForbidden\n'
  exit 0
fi
case "$PATH_ONLY" in
  *..*|*\\*)
    printf 'Status: 404 Not Found\r\nCache-Control: no-store\r\nContent-Type: text/plain\r\n\r\nNot Found\n'
    exit 0
    ;;
esac
if ! printf '%s' "$PATH_ONLY" | grep -Eq '^/sub/[A-Za-z0-9_-]{{32,128}}(/[A-Za-z0-9_.-]{{1,64}})?$'; then
  printf 'Status: 404 Not Found\r\nCache-Control: no-store\r\nContent-Type: text/plain\r\n\r\nNot Found\n'
  exit 0
fi
URL="http://127.0.0.1:{panel_port}${{URI}}"
if command -v curl >/dev/null 2>&1; then
  BODY_FILE="/tmp/.tachyon-sub-$$.body"
  trap 'rm -f "$BODY_FILE"' EXIT
  CODE="$(curl -sS --max-time 8 -H 'X-Tachyon-Sub-Wan: 1' -H 'Host: {safe_domain}' -o "$BODY_FILE" -w '%{{http_code}}' "$URL" 2>/dev/null || printf '502')"
  case "$CODE" in
    200)
      printf 'Status: 200 OK\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n'
      cat "$BODY_FILE"
      ;;
    401|403|404|429)
      printf 'Status: %s\r\nCache-Control: no-store\r\nContent-Type: text/plain\r\n\r\nDenied\n' "$CODE"
      ;;
    *)
      printf 'Status: 502 Bad Gateway\r\nCache-Control: no-store\r\nContent-Type: text/plain\r\n\r\nUpstream unavailable\n'
      ;;
  esac
  exit 0
fi
if command -v uclient-fetch >/dev/null 2>&1; then
  printf 'Status: 200 OK\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n'
  uclient-fetch -q -T 8 -O - "$URL" 2>/dev/null || true
  exit 0
fi
printf 'Status: 503 Service Unavailable\r\nCache-Control: no-store\r\nContent-Type: text/plain\r\n\r\nMissing loopback HTTP client\n'
"#
    )
}

/// Build UCI commands for the dedicated `uhttpd.tachyon_sub` isolated HTTPS listener.
pub(crate) fn build_uhttpd_sub_wan_commands(store: &RouterStoreData) -> Vec<Vec<String>> {
    if !store.settings.server_sub_wan_enabled || !store.settings.server_subscription_enabled {
        return vec![vec!["delete".into(), "uhttpd.tachyon_sub".into()]];
    }
    let port = effective_sub_wan_port(store);
    let cert = store.settings.server_sub_wan_cert.trim();
    let key = store.settings.server_sub_wan_key.trim();
    vec![
        vec!["delete".into(), "uhttpd.tachyon_sub".into()],
        vec!["set".into(), "uhttpd.tachyon_sub=uhttpd".into()],
        vec![
            "add_list".into(),
            format!("uhttpd.tachyon_sub.listen_https=0.0.0.0:{port}"),
        ],
        vec![
            "add_list".into(),
            format!("uhttpd.tachyon_sub.listen_https=[::]:{port}"),
        ],
        vec![
            "set".into(),
            format!("uhttpd.tachyon_sub.home={SUB_WAN_DOCROOT}"),
        ],
        vec![
            "set".into(),
            "uhttpd.tachyon_sub.cgi_prefix=/cgi-bin".into(),
        ],
        vec![
            "set".into(),
            "uhttpd.tachyon_sub.error_page=/cgi-bin/sub".into(),
        ],
        vec!["set".into(), "uhttpd.tachyon_sub.rfc1918_filter=0".into()],
        vec!["set".into(), "uhttpd.tachyon_sub.no_dirlists=1".into()],
        vec!["set".into(), "uhttpd.tachyon_sub.no_symlinks=1".into()],
        vec!["set".into(), "uhttpd.tachyon_sub.max_requests=3".into()],
        vec!["set".into(), "uhttpd.tachyon_sub.max_connections=32".into()],
        vec!["set".into(), "uhttpd.tachyon_sub.script_timeout=15".into()],
        vec!["set".into(), "uhttpd.tachyon_sub.network_timeout=15".into()],
        vec!["set".into(), format!("uhttpd.tachyon_sub.cert={cert}")],
        vec!["set".into(), format!("uhttpd.tachyon_sub.key={key}")],
    ]
}

/// Synchronize isolated `uhttpd.tachyon_sub` instance and CGI gatekeeper on OpenWrt Full.
pub(crate) async fn sync_openwrt_sub_wan_uhttpd(store: &RouterStoreData) -> Result<(), String> {
    if cfg!(not(target_os = "linux")) || !Path::new("/etc/config/uhttpd").is_file() {
        return Ok(());
    }
    if store.settings.server_sub_wan_enabled && store.settings.server_subscription_enabled {
        let report = check_sub_wan_preflight(store, true);
        if !report.ready {
            return Err(report.issues.join("; "));
        }
        let cgi_dir = Path::new(SUB_WAN_DOCROOT).join("cgi-bin");
        std::fs::create_dir_all(&cgi_dir)
            .map_err(|e| format!("Не удалось создать каталог {SUB_WAN_DOCROOT}: {e}"))?;
        let script = render_sub_wan_cgi_script(store.settings.listen_port, &report.domain);
        std::fs::write(SUB_WAN_CGI_PATH, script)
            .map_err(|e| format!("Не удалось записать CGI-шлюз подписок: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ =
                std::fs::set_permissions(SUB_WAN_DOCROOT, std::fs::Permissions::from_mode(0o755));
            let _ = std::fs::set_permissions(&cgi_dir, std::fs::Permissions::from_mode(0o755));
            let _ =
                std::fs::set_permissions(SUB_WAN_CGI_PATH, std::fs::Permissions::from_mode(0o755));
        }
    } else {
        let _ = std::fs::remove_dir_all(SUB_WAN_DOCROOT);
    }

    let cmds = build_uhttpd_sub_wan_commands(store);
    for args in &cmds {
        let _ = tokio::time::timeout(
            Duration::from_secs(3),
            Command::new("uci")
                .arg("-q")
                .args(args)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status(),
        )
        .await;
    }
    let _ = tokio::time::timeout(
        Duration::from_secs(3),
        Command::new("uci")
            .args(["-q", "commit", "uhttpd"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status(),
    )
    .await;
    if Path::new("/etc/init.d/uhttpd").is_file() {
        let _ = tokio::time::timeout(
            Duration::from_secs(6),
            Command::new("/etc/init.d/uhttpd").arg("reload").status(),
        )
        .await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sub_wan_request_uri_filter_blocks_panel_api_ubus_and_root() {
        let valid_tok = "a".repeat(48);
        assert_eq!(
            classify_sub_wan_request_uri("GET", &format!("/sub/{valid_tok}")),
            Ok(format!("/sub/{valid_tok}"))
        );
        assert_eq!(
            classify_sub_wan_request_uri(
                "GET",
                &format!("/sub/{valid_tok}/client_01?format=plain")
            ),
            Ok(format!("/sub/{valid_tok}/client_01?format=plain"))
        );
        assert_eq!(classify_sub_wan_request_uri("GET", "/"), Err(403));
        assert_eq!(
            classify_sub_wan_request_uri("POST", &format!("/sub/{valid_tok}")),
            Err(405)
        );
        assert_eq!(classify_sub_wan_request_uri("GET", "/api/status"), Err(404));
        assert_eq!(classify_sub_wan_request_uri("GET", "/ubus"), Err(404));
        assert_eq!(
            classify_sub_wan_request_uri("GET", "/cgi-bin/sub"),
            Err(404)
        );
        assert_eq!(classify_sub_wan_request_uri("GET", "/sub/short"), Err(404));
        assert_eq!(
            classify_sub_wan_request_uri("GET", &format!("/sub/{valid_tok}/../api/status")),
            Err(404)
        );
    }

    #[test]
    fn sub_wan_uhttpd_commands_isolate_https_listener_and_cleanup_when_off() {
        let mut store = RouterStoreData::default();
        store.settings.server_sub_wan_enabled = false;
        let off_cmds = build_uhttpd_sub_wan_commands(&store);
        assert_eq!(off_cmds, vec![vec!["delete", "uhttpd.tachyon_sub"]]);

        store.settings.server_subscription_enabled = true;
        store.settings.server_sub_wan_enabled = true;
        store.settings.server_sub_wan_port = 8449;
        store.settings.server_sub_wan_cert = "/etc/acme/example.com/fullchain.cer".into();
        store.settings.server_sub_wan_key = "/etc/acme/example.com/example.com.key".into();
        let on_cmds = build_uhttpd_sub_wan_commands(&store);
        let joined: Vec<String> = on_cmds.iter().map(|c| c.join(" ")).collect();
        assert!(
            joined
                .iter()
                .any(|l| l == "add_list uhttpd.tachyon_sub.listen_https=0.0.0.0:8449")
        );
        assert!(
            joined
                .iter()
                .any(|l| l == "set uhttpd.tachyon_sub.home=/www-tachyon-sub")
        );
        assert!(
            joined
                .iter()
                .any(|l| l == "set uhttpd.tachyon_sub.error_page=/cgi-bin/sub")
        );
        assert!(joined.iter().all(|l| !l.contains("listen_http=")));
        assert!(joined.iter().all(|l| !l.contains("ubus")));
    }

    #[test]
    fn sub_wan_preflight_catches_port_collision_and_private_host() {
        let mut store = RouterStoreData::default();
        store.settings.server_subscription_enabled = true;
        store.settings.server_subscription_token = "a".repeat(48);
        store.settings.server_sub_wan_enabled = true;
        store.settings.server_sub_wan_port = store.settings.listen_port;
        store.settings.server_sub_wan_domain = "192.168.1.1".into();
        let rep = check_sub_wan_preflight(&store, false);
        assert!(!rep.ready);
        assert!(rep.issues.iter().any(|i| i.contains("веб-панелью")));
        assert!(rep.issues.iter().any(|i| i.contains("внешний домен")));
    }
}
