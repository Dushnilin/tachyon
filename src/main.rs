//! `tachyon` — Pure-Rust OpenWrt Routing Orchestrator, Control Plane & Embedded Web Panel.
//!
//! Single static binary, zero C/C++ dependencies, zero UCI/LuCI/ucode dependencies,
//! managing `tachyon-core` with native packet desynchronization and multi-protocol routing.

#![recursion_limit = "256"]

mod adaptive_checkpoints;
#[cfg(feature = "monitoring-full")]
mod adaptive_probes;
#[cfg(feature = "adguard-hosts")]
mod adguard_hosts;
#[cfg(feature = "ai-doctor")]
mod ai_doctor;
mod amnezia_premium;
mod api;
mod config_gen;
#[cfg(feature = "config-history")]
mod config_history;
mod core_mgr;
mod crypto_gen;
mod device_enroll;
mod diagnostics;
#[cfg(feature = "monitoring-full")]
mod dns_doctor;
#[cfg(feature = "fuzzer")]
mod fuzzer;
mod geo;
mod keenetic_policy;
#[cfg(feature = "mcp")]
mod mcp;
mod net_stack;
mod net_stack_iptables;
mod platform;
mod platform_keenetic;
mod remediation;
mod remediation_patch;
#[cfg(feature = "monitoring-full")]
mod route_guard;
mod routing_profiles;
mod self_heal;
#[cfg(feature = "monitoring-full")]
mod service_health;
mod simple_regex;
#[cfg(feature = "smart-detect")]
mod smart_detect;
mod snapshots;
mod store;
#[cfg(feature = "stream")]
mod stream_mgr;
#[cfg(feature = "server-inbounds")]
mod sub_wan;
#[cfg(feature = "switch-history")]
mod switch_history;
mod sys_info;
mod tdlt;
#[cfg(feature = "monitoring-full")]
mod temp_overrides;
#[cfg(feature = "tg-bot")]
mod tg_bot;
mod transaction;
#[cfg(feature = "tv-skip")]
mod tv_skip;
mod ubus_bridge;
mod ui_static;
mod updater;
mod uplink_route_cache;
#[cfg(feature = "warp-auto")]
mod warp_auto;
mod watchdog;
mod yaml_codec;

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use crate::core_mgr::CoreManager;
use crate::store::AppState;

fn resolve_effective_data_dir() -> std::path::PathBuf {
    if let Ok(explicit) = std::env::var("TACHYON_DATA_DIR") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return std::path::PathBuf::from(trimmed);
        }
    }
    let paths = platform::paths();
    #[cfg(target_os = "linux")]
    {
        if paths.data_dir.exists() || platform::is_entware() {
            return paths.data_dir.clone();
        }
        std::path::PathBuf::from("data")
    }
    #[cfg(not(target_os = "linux"))]
    {
        paths.data_dir.clone()
    }
}

/// Just enough of `tachyon.json` to read `settings.listen_port`. Every
/// single-shot CLI call reads this file, so unknown fields are skipped by
/// serde instead of being materialized into a `serde_json::Value` DOM.
#[derive(serde::Deserialize)]
struct ListenPortProbe {
    settings: Option<ListenPortSettingsProbe>,
}

#[derive(serde::Deserialize)]
struct ListenPortSettingsProbe {
    listen_port: Option<u64>,
}

enum YamlListenPortScan {
    Found(u16),
    Invalid,
    NotFound,
    NeedFallback,
}

fn strip_yaml_inline_comment(s: &str) -> &str {
    let bytes = s.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    for (i, &b) in bytes.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_double && b == b'\\' {
            escaped = true;
            continue;
        }
        if !in_double && b == b'\'' {
            in_single = !in_single;
            continue;
        }
        if !in_single && b == b'"' {
            in_double = !in_double;
            continue;
        }
        if !in_single && !in_double && b == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            return &s[..i];
        }
    }
    s
}

fn split_yaml_mapping_line(rest: &str) -> Option<(&str, &str)> {
    let bytes = rest.as_bytes();
    let mut in_single = false;
    let mut in_double = false;
    for (i, &b) in bytes.iter().enumerate() {
        if !in_double && b == b'\'' {
            in_single = !in_single;
            continue;
        }
        if !in_single && b == b'"' {
            in_double = !in_double;
            continue;
        }
        if !in_single
            && !in_double
            && b == b':'
            && (i + 1 == bytes.len() || bytes[i + 1].is_ascii_whitespace())
        {
            return Some((&rest[..i], &rest[i + 1..]));
        }
    }
    None
}

fn scan_yaml_listen_port(raw: &str) -> YamlListenPortScan {
    let mut stack: Vec<(usize, &str)> = Vec::new();
    let mut block_scalar_indent: Option<usize> = None;
    let mut fallback_port: Option<YamlListenPortScan> = None;

    for raw_line in raw.lines() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim_start_matches(' ');
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - trimmed.len();
        if trimmed.starts_with('\t') {
            return YamlListenPortScan::NeedFallback;
        }
        if let Some(bs_indent) = block_scalar_indent {
            if indent > bs_indent {
                continue;
            }
            block_scalar_indent = None;
        }
        if indent == 0 && (trimmed == "---" || trimmed == "...") {
            stack.clear();
            continue;
        }

        while stack.last().is_some_and(|&(i, _)| i >= indent) {
            stack.pop();
        }

        if trimmed.starts_with('-')
            && (trimmed.len() == 1 || trimmed.as_bytes()[1].is_ascii_whitespace())
        {
            stack.push((indent, "-"));
            continue;
        }

        let Some((key_raw, after_colon)) = split_yaml_mapping_line(trimmed) else {
            continue;
        };
        let key = key_raw.trim().trim_matches(|c| c == '"' || c == '\'');
        let val_part = strip_yaml_inline_comment(after_colon).trim();

        let in_router_settings =
            stack.len() == 2 && stack[0].1 == "router" && stack[1].1 == "settings";
        let in_top_settings = stack.len() == 1 && stack[0].1 == "settings";

        if val_part.starts_with('|') || val_part.starts_with('>') {
            block_scalar_indent = Some(indent);
            stack.push((indent, key));
            continue;
        }

        if val_part.is_empty() {
            stack.push((indent, key));
            continue;
        }

        if (key == "router" && stack.is_empty()
            || key == "settings"
                && (stack.is_empty() || (stack.len() == 1 && stack[0].1 == "router")))
            && (val_part.starts_with('{') || val_part.starts_with('&') || val_part.starts_with('*'))
        {
            return YamlListenPortScan::NeedFallback;
        }

        if (in_router_settings || in_top_settings) && (key == "<<" || val_part.starts_with('*')) {
            return YamlListenPortScan::NeedFallback;
        }

        if key == "listen_port" && (in_router_settings || in_top_settings) {
            let parsed = if !val_part.is_empty() && val_part.bytes().all(|b| b.is_ascii_digit()) {
                match val_part.parse::<u64>() {
                    Ok(port) if (1..=65535).contains(&port) => {
                        YamlListenPortScan::Found(port as u16)
                    }
                    _ => YamlListenPortScan::Invalid,
                }
            } else {
                YamlListenPortScan::Invalid
            };
            if in_router_settings {
                return parsed;
            }
            if fallback_port.is_none() {
                fallback_port = Some(parsed);
            }
        }
    }

    fallback_port.unwrap_or(YamlListenPortScan::NotFound)
}

fn listen_port_from_store(raw: &str) -> Option<u16> {
    let trimmed = raw.trim_start_matches('\u{FEFF}').trim_start();
    if trimmed.starts_with('{') {
        let probe: ListenPortProbe = serde_json::from_str(trimmed).ok()?;
        let port = probe.settings?.listen_port?;
        return (1..=65535).contains(&port).then_some(port as u16);
    }
    match scan_yaml_listen_port(trimmed) {
        YamlListenPortScan::Found(port) => return Some(port),
        YamlListenPortScan::Invalid => return None,
        YamlListenPortScan::NotFound if trimmed.len() > 64 * 1024 => return None,
        YamlListenPortScan::NotFound | YamlListenPortScan::NeedFallback => {}
    }
    let val = yaml_codec::parse_yaml(raw).ok()?;
    let port = val
        .pointer("/router/settings/listen_port")
        .or_else(|| val.pointer("/settings/listen_port"))
        .and_then(|v| v.as_u64())?;
    (1..=65535).contains(&port).then_some(port as u16)
}

fn resolve_cli_forward_port() -> u16 {
    let data_dir = resolve_effective_data_dir();
    let yaml_path = data_dir.join("tachyon.yaml");
    if let Ok(raw) = std::fs::read_to_string(&yaml_path)
        && let Some(port) = listen_port_from_store(&raw)
    {
        return port;
    }
    let json_path = data_dir.join("tachyon.json");
    std::fs::read_to_string(&json_path)
        .ok()
        .and_then(|raw| listen_port_from_store(&raw))
        .unwrap_or(1680)
}

fn runtime_ipc_token_path() -> std::path::PathBuf {
    crate::store::runtime_state_dir().join("ipc.token")
}

fn runtime_daemon_pid_path() -> std::path::PathBuf {
    crate::store::runtime_state_dir().join("daemon.pid")
}

fn write_daemon_runtime_markers_in_dir(dir: &std::path::Path, local_ipc_token: &str) {
    let _ = std::fs::create_dir_all(dir);
    let pid_path = dir.join("daemon.pid");
    let _ = std::fs::write(&pid_path, format!("{}\n", std::process::id()));
    let tok_path = dir.join("ipc.token");
    if std::fs::write(&tok_path, local_ipc_token).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tok_path, std::fs::Permissions::from_mode(0o600));
        }
    }
}

fn write_daemon_runtime_markers(local_ipc_token: &str) {
    write_daemon_runtime_markers_in_dir(&crate::store::runtime_state_dir(), local_ipc_token);
}

fn cleanup_daemon_runtime_markers_in_dir(dir: &std::path::Path, expected_pid: u32) {
    let pid_path = dir.join("daemon.pid");
    if let Ok(raw) = std::fs::read_to_string(&pid_path)
        && let Ok(owner_pid) = raw.trim().parse::<u32>()
        && owner_pid != 0
        && owner_pid != expected_pid
    {
        return;
    }
    let _ = std::fs::remove_file(dir.join("ipc.token"));
    let _ = std::fs::remove_file(pid_path);
}

fn cleanup_daemon_runtime_markers() {
    cleanup_daemon_runtime_markers_in_dir(&crate::store::runtime_state_dir(), std::process::id());
}

fn should_print_help_for_args(args: &[String]) -> bool {
    matches!(
        args.first().map(String::as_str),
        None | Some("-h" | "--help" | "help")
    )
}

pub(crate) fn daemon_pid_looks_alive() -> bool {
    let Ok(raw) = std::fs::read_to_string(runtime_daemon_pid_path()) else {
        return false;
    };
    let Ok(pid) = raw.trim().parse::<u32>() else {
        return false;
    };
    #[cfg(target_os = "linux")]
    {
        pid != 0
            && std::path::Path::new(&format!("/proc/{pid}")).exists()
            && !proc_stat_is_zombie_for_pid(pid)
    }
    #[cfg(not(target_os = "linux"))]
    {
        pid != 0
    }
}

#[cfg(any(target_os = "linux", test))]
fn cmdline_bytes_is_tachyon_daemon(cmdline: &[u8]) -> bool {
    let mut args = cmdline.split(|b| *b == 0).filter(|part| !part.is_empty());
    let Some(arg0) = args.next() else {
        return false;
    };
    let arg0_str = String::from_utf8_lossy(arg0);
    let exe_name = arg0_str
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(arg0_str.as_ref());
    if exe_name != "tachyon" {
        return false;
    }
    args.any(|arg| matches!(arg, b"daemon" | b"serve" | b"--daemon"))
}

#[cfg(any(target_os = "linux", test))]
fn proc_stat_str_is_zombie(stat: &str) -> bool {
    let Some(close_paren) = stat.rfind(')') else {
        return false;
    };
    stat[close_paren + 1..]
        .split_whitespace()
        .next()
        .is_some_and(|state| state == "Z")
}

#[cfg(target_os = "linux")]
fn proc_stat_is_zombie_for_pid(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .is_some_and(|s| proc_stat_str_is_zombie(&s))
}

#[cfg(not(target_os = "linux"))]
#[allow(dead_code)]
fn proc_stat_is_zombie_for_pid(_pid: u32) -> bool {
    false
}

#[cfg_attr(not(target_os = "linux"), allow(clippy::needless_bool))]
fn daemon_process_looks_alive() -> bool {
    if daemon_pid_looks_alive() {
        #[cfg(target_os = "linux")]
        {
            if let Ok(raw) = std::fs::read_to_string(runtime_daemon_pid_path())
                && let Ok(pid) = raw.trim().parse::<u32>()
                && let Ok(cmdline) = std::fs::read(format!("/proc/{pid}/cmdline"))
                && cmdline_bytes_is_tachyon_daemon(&cmdline)
            {
                return true;
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            return true;
        }
    }
    #[cfg(target_os = "linux")]
    {
        let self_pid = std::process::id();
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return false;
        };
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            let Ok(pid) = name.parse::<u32>() else {
                continue;
            };
            if pid == 0 || pid == self_pid || proc_stat_is_zombie_for_pid(pid) {
                continue;
            };
            let Ok(comm) = std::fs::read_to_string(format!("/proc/{pid}/comm")) else {
                continue;
            };
            if comm.trim() != "tachyon" {
                continue;
            }
            if let Ok(cmdline) = std::fs::read(format!("/proc/{pid}/cmdline"))
                && cmdline_bytes_is_tachyon_daemon(&cmdline)
            {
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

fn has_daemon_init_script() -> bool {
    platform::paths().init_script.exists()
        || std::path::Path::new("/etc/init.d/tachyon").exists()
        || std::path::Path::new("/opt/etc/init.d/S99tachyon").exists()
}

fn should_skip_standalone_reload(subcommand: &str, has_init_script: bool) -> bool {
    subcommand == "reload" && has_init_script
}

#[derive(serde::Deserialize)]
struct IpcExecRpcPayload {
    #[serde(default)]
    code: i32,
    #[serde(default)]
    stdout: String,
    #[serde(default)]
    stderr: String,
}

static IS_DAEMON_PROCESS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static DAEMON_SHUTTING_DOWN: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

#[cfg_attr(not(feature = "warp-auto"), allow(dead_code))]
pub(crate) fn is_daemon_process() -> bool {
    IS_DAEMON_PROCESS.load(std::sync::atomic::Ordering::Relaxed)
}

pub(crate) fn cli_forward_read_timeout_secs(subcommand: Option<&str>) -> u64 {
    match subcommand {
        Some("generate_warp") => 45,
        Some("doctor") | Some("apply_quick_fix") | Some("quick_fix") => 90,
        Some("remediation_execute") => 120,
        Some("warp_auto_scan") => 130,
        Some("ai_doctor") => 180,
        _ => 25,
    }
}

fn try_forward_cli_to_addr(
    args: &[String],
    addr: SocketAddr,
    tok_path: &std::path::Path,
) -> Option<(i32, String, String)> {
    let is_reload = matches!(args.first().map(String::as_str), Some("reload"));
    let max_attempts: u8 = if is_reload { 20 } else { 4 };
    let mut stream = None;
    for attempt in 0..max_attempts {
        match TcpStream::connect_timeout(&addr, Duration::from_millis(250)) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(e)
                if attempt + 1 < max_attempts
                    && e.kind() == std::io::ErrorKind::ConnectionRefused
                    && (daemon_pid_looks_alive()
                        || (is_reload && daemon_process_looks_alive())) =>
            {
                std::thread::sleep(Duration::from_millis(250));
            }
            Err(_) => return None,
        }
    }
    let mut stream = stream?;
    if !tok_path.exists() {
        for _ in 0..5u8 {
            std::thread::sleep(Duration::from_millis(10));
            if tok_path.exists() {
                break;
            }
        }
    }
    let read_timeout_secs = cli_forward_read_timeout_secs(args.first().map(String::as_str));
    let _ = stream.set_read_timeout(Some(Duration::from_secs(read_timeout_secs)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let body_bytes = serde_json::to_vec(&serde_json::json!({ "args": args })).ok()?;
    let ipc_hdr = std::fs::read_to_string(tok_path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(|tok| format!("X-Tachyon-Local-Token: {tok}\r\n"))
        .unwrap_or_default();
    let req = format!(
        "POST /api/internal/cli-exec HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\n{ipc_hdr}Connection: close\r\nContent-Length: {}\r\n\r\n",
        addr.port(),
        body_bytes.len()
    );
    stream.write_all(req.as_bytes()).ok()?;
    stream.write_all(&body_bytes).ok()?;
    stream.flush().ok()?;

    const MAX_IPC_RESP_BYTES: u64 = 4 * 1024 * 1024;
    let mut raw = Vec::new();
    stream.take(MAX_IPC_RESP_BYTES).read_to_end(&mut raw).ok()?;
    let sep = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..sep]).ok()?;
    let status_line = head.lines().next()?;
    if !status_line.starts_with("HTTP/1.1 200") && !status_line.starts_with("HTTP/1.0 200") {
        return None;
    }
    let resp_body = &raw[sep + 4..];
    let payload: IpcExecRpcPayload = serde_json::from_slice(resp_body).ok()?;
    Some((payload.code, payload.stdout, payload.stderr))
}

fn try_forward_cli_to_daemon(args: &[String]) -> Option<(i32, String, String)> {
    let port = resolve_cli_forward_port();
    let addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
    let tok_path = runtime_ipc_token_path();
    try_forward_cli_to_addr(args, addr, &tok_path)
}

const DAEMON_SHUTDOWN_BUDGET: Duration = Duration::from_millis(2200);

fn is_local_cli_subcommand(subcommand: &str) -> bool {
    matches!(
        subcommand,
        "daemon"
            | "serve"
            | "--daemon"
            | "edition"
            | "mcp"
            | "status"
            | "quick_fix"
            | "rollback"
            | "update-lists"
            | "update_lists"
            | "lists"
            | "trs"
            | "import-legacy"
            | "import_legacy"
            | "explain"
            | "route_explain"
            | "config_plan"
            | "compile_config"
            | "compile_yaml"
            | "config"
            | "compile_nft"
            | "compile_iptables"
            | "reconcile-net"
            | "reconcile_net"
            | "support_bundle"
            | "bug_report"
            | "bugreport"
            | "dns-selftest"
            | "dns_selftest"
            | "dns"
            | "diag"
            | "nodes-status"
            | "nodes_status"
            | "outbound-status"
            | "probe-tls"
            | "probe_tls"
            | "profile"
            | "subscription"
            | "stop-shutdown"
            | "stop-and-restore-native"
            | "stop_and_restore_native"
    )
}

fn split_cli_overlay_arg(raw_args: Vec<String>) -> (Option<String>, Vec<String>) {
    let mut overlay = None;
    let mut cleaned = Vec::with_capacity(raw_args.len());
    let mut i = 0usize;
    while i < raw_args.len() {
        let arg = &raw_args[i];
        if arg == "--overlay" {
            if let Some(val) = raw_args.get(i + 1) {
                overlay = Some(val.clone());
                i += 2;
                continue;
            }
        } else if let Some(val) = arg.strip_prefix("--overlay=") {
            overlay = Some(val.to_string());
            i += 1;
            continue;
        }
        cleaned.push(arg.clone());
        i += 1;
    }
    (overlay, cleaned)
}

async fn run_graceful_shutdown_with_budget(
    state_sig: &AppState,
    core_sig: &CoreManager,
    budget: Duration,
) {
    cleanup_daemon_runtime_markers();
    let cleanup = async {
        if state_sig.is_disk_modified_externally() {
            eprintln!("[tachyon] preserving externally modified store on shutdown");
        } else if state_sig.is_dirty() {
            let _ = state_sig.save().await;
        }
        if core_sig.has_spawned_child().await {
            let _ = core_sig.stop_for_shutdown().await;
        }
    };
    if tokio::time::timeout(budget, cleanup).await.is_err() {
        eprintln!(
            "[tachyon] shutdown exceeded {}ms budget; forcing core stop",
            budget.as_millis()
        );
        core_sig.force_kill_spawned_child_fast().await;
    }
}

async fn await_panel_server_or_graceful_shutdown(
    server_handle: tokio::task::JoinHandle<anyhow::Result<()>>,
    shutting_down: &std::sync::atomic::AtomicBool,
    shutdown_done_rx: tokio::sync::oneshot::Receiver<()>,
    wait_budget: Duration,
) -> anyhow::Result<()> {
    match server_handle.await {
        Ok(inner) => inner,
        Err(e) if e.is_cancelled() && shutting_down.load(std::sync::atomic::Ordering::SeqCst) => {
            let _ = tokio::time::timeout(wait_budget, shutdown_done_rx).await;
            Ok(())
        }
        Err(e) => Err(anyhow::anyhow!("panel server task failed: {e}")),
    }
}

#[cfg(unix)]
fn detach_daemon_session() {
    unsafe extern "C" {
        fn setsid() -> i32;
    }
    // Detach from any controlling TTY when not already a process-group leader;
    // EPERM is expected and harmless when already detached by setsid/start-stop-daemon.
    let _ = unsafe { setsid() };
}

#[cfg(feature = "warp-auto")]
#[derive(Debug, Clone)]
enum WarpScanCliAction {
    Help,
    Version {
        as_json: bool,
    },
    Scan {
        opts: Box<warp_auto::NativeScanOptions>,
        as_json: bool,
        account_path: Option<std::path::PathBuf>,
    },
}

#[cfg(feature = "warp-auto")]
fn warp_scan_cli_help_text() -> &'static str {
    concat!(
        "usage: tachyon warp-scan [version|scan|help] [options]\n\n",
        "Commands:\n",
        "  scan             Run native WARP endpoint scan (default)\n",
        "  version          Print tachyon warp-scan version\n",
        "  help, -h, --help Show this help message\n\n",
        "Options:\n",
        "  --protocol, -p <PROTO>   auto | awg20 | awg31 | wg | masque | masque-h2 (auto probes awg31 + masque + masque-h2)\n",
        "  --account, -a <FILE>     Path to WARP account JSON (WarpAuto state, WarpAccountBundle, or Cloudflare JSON)\n",
        "  --limit, --count, -n N   Max working endpoints to return (1..64)\n",
        "  --candidates N           Max candidate endpoints to probe (1..512)\n",
        "  --timeout-ms MS          Per-probe timeout in milliseconds (100..10000)\n",
        "  --rounds N               Refinement rounds on top hits (1..5)\n",
        "  --sni HOST               SNI override for MASQUE probes\n",
        "  --i1 SPEC                CPS I1 hex/packet spec for AWG 3.1 probes\n",
        "  --target, -t IP:PORT     Add custom endpoint target (repeatable)\n",
        "  --json                   Output structured JSON report\n",
        "  -h, --help               Show this help message\n",
    )
}

#[cfg(feature = "warp-auto")]
fn parse_warp_scan_cli_args(args: &[String]) -> anyhow::Result<WarpScanCliAction> {
    let mut sub = "scan";
    let mut idx = 0usize;
    if let Some(first) = args.first()
        && !first.starts_with('-')
    {
        sub = first.as_str();
        idx = 1;
    } else if matches!(args.first().map(String::as_str), Some("-h" | "--help")) {
        return Ok(WarpScanCliAction::Help);
    }
    if matches!(sub, "help" | "-h" | "--help") {
        return Ok(WarpScanCliAction::Help);
    }
    if matches!(sub, "version" | "-v" | "--version") {
        let as_json = args.iter().any(|a| a == "--json" || a == "-json");
        return Ok(WarpScanCliAction::Version { as_json });
    }
    if sub != "scan" {
        anyhow::bail!("{}", warp_scan_cli_help_text().trim_end());
    }

    let mut opts = warp_auto::NativeScanOptions::default();
    let mut as_json = false;
    let mut account_path: Option<std::path::PathBuf> = None;
    while idx < args.len() {
        match args[idx].as_str() {
            "-h" | "--help" | "help" => {
                return Ok(WarpScanCliAction::Help);
            }
            "--json" | "-json" => {
                as_json = true;
                idx += 1;
            }
            "-no-report" => {
                idx += 1;
            }
            "--protocol" | "-p" => {
                let v = args
                    .get(idx + 1)
                    .ok_or_else(|| anyhow::anyhow!("missing value for --protocol"))?;
                opts.protocol = v.clone();
                idx += 2;
            }
            "--limit" | "--count" | "-n" => {
                let v = args
                    .get(idx + 1)
                    .ok_or_else(|| anyhow::anyhow!("missing value for --limit"))?;
                opts.max_results = v.parse::<usize>()?.clamp(1, 64);
                idx += 2;
            }
            "--candidates" => {
                let v = args
                    .get(idx + 1)
                    .ok_or_else(|| anyhow::anyhow!("missing value for --candidates"))?;
                opts.max_candidates = v.parse::<usize>()?.clamp(1, 512);
                idx += 2;
            }
            "--timeout-ms" => {
                let v = args
                    .get(idx + 1)
                    .ok_or_else(|| anyhow::anyhow!("missing value for --timeout-ms"))?;
                let ms = v.parse::<u64>()?.clamp(100, 10_000);
                opts.per_probe_timeout = Duration::from_millis(ms);
                idx += 2;
            }
            "--rounds" => {
                let v = args
                    .get(idx + 1)
                    .ok_or_else(|| anyhow::anyhow!("missing value for --rounds"))?;
                opts.rounds = v.parse::<usize>()?.clamp(1, 5);
                idx += 2;
            }
            "--sni" | "-masque-sni" => {
                let v = args
                    .get(idx + 1)
                    .ok_or_else(|| anyhow::anyhow!("missing value for --sni"))?;
                opts.sni = v.clone();
                idx += 2;
            }
            "--i1" | "-i1" => {
                let v = args
                    .get(idx + 1)
                    .ok_or_else(|| anyhow::anyhow!("missing value for --i1"))?;
                opts.i1 = v.clone();
                idx += 2;
            }
            "--target" | "-t" => {
                let v = args
                    .get(idx + 1)
                    .ok_or_else(|| anyhow::anyhow!("missing value for --target"))?;
                opts.custom_targets.push(v.clone());
                idx += 2;
            }
            "--account" | "-a" => {
                let v = args
                    .get(idx + 1)
                    .ok_or_else(|| anyhow::anyhow!("missing value for --account"))?;
                account_path = Some(std::path::PathBuf::from(v));
                idx += 2;
            }
            "-jt" => {
                // Optional legacy flag compatibility
                idx += if idx + 1 < args.len() { 2 } else { 1 };
            }
            other => {
                anyhow::bail!("unknown warp-scan option: {other}");
            }
        }
    }
    Ok(WarpScanCliAction::Scan {
        opts: Box::new(opts),
        as_json,
        account_path,
    })
}

#[cfg(feature = "warp-auto")]
fn parse_warp_reserved_json_value(val: &serde_json::Value) -> Option<Vec<u8>> {
    if let Some(s) = val.as_str() {
        if let Some(bytes) = config_gen::parse_wg_reserved(s) {
            return Some(bytes.to_vec());
        }
        use base64::Engine as _;
        if let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(s.trim())
            && raw.len() >= 3
        {
            return Some(raw[..3].to_vec());
        }
    } else if let Some(arr) = val.as_array()
        && arr.len() >= 3
    {
        let mut out = Vec::with_capacity(3);
        for item in arr.iter().take(3) {
            let byte = item.as_u64().and_then(|n| u8::try_from(n).ok())?;
            out.push(byte);
        }
        return Some(out);
    }
    None
}

#[cfg(feature = "warp-auto")]
fn extract_bundle_from_value(val: &serde_json::Value) -> Option<core_mgr::WarpAccountBundle> {
    let wg_priv = val
        .get("wg_private_key")
        .or_else(|| val.get("private_key"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let wg_peer = val
        .get("wg_peer_public_key")
        .or_else(|| val.get("peer_public_key"))
        .or_else(|| val.pointer("/config/peers/0/public_key"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let wg_reserved = val
        .get("wg_reserved")
        .or_else(|| val.get("reserved"))
        .or_else(|| val.get("client_id"))
        .or_else(|| val.pointer("/config/client_id"))
        .and_then(parse_warp_reserved_json_value)
        .unwrap_or_default();
    let mq_priv = val
        .get("masque_private_key")
        .or_else(|| val.pointer("/masque/private_key"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();
    let mq_peer = val
        .get("masque_peer_public_key")
        .or_else(|| val.pointer("/masque/peer_public_key"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .trim()
        .to_string();

    if wg_priv.is_empty() && mq_priv.is_empty() {
        return None;
    }

    Some(core_mgr::WarpAccountBundle {
        wg_private_key: wg_priv,
        wg_peer_public_key: wg_peer,
        wg_reserved,
        masque_private_key: mq_priv,
        masque_peer_public_key: mq_peer,
        ..Default::default()
    })
}

#[cfg(feature = "warp-auto")]
fn merge_warp_bundle_fields(
    dst: &mut core_mgr::WarpAccountBundle,
    src: &core_mgr::WarpAccountBundle,
) {
    if dst.wg_private_key.is_empty() && !src.wg_private_key.is_empty() {
        dst.wg_device_id = src.wg_device_id.clone();
        dst.wg_access_token = src.wg_access_token.clone();
        dst.wg_private_key = src.wg_private_key.clone();
        dst.wg_peer_public_key = src.wg_peer_public_key.clone();
        dst.wg_ipv4 = src.wg_ipv4.clone();
        dst.wg_ipv6 = src.wg_ipv6.clone();
        dst.wg_reserved = src.wg_reserved.clone();
    }
    if dst.masque_private_key.is_empty() && !src.masque_private_key.is_empty() {
        dst.masque_device_id = src.masque_device_id.clone();
        dst.masque_access_token = src.masque_access_token.clone();
        dst.masque_private_key = src.masque_private_key.clone();
        dst.masque_peer_public_key = src.masque_peer_public_key.clone();
        dst.masque_ipv4 = src.masque_ipv4.clone();
        dst.masque_ipv6 = src.masque_ipv6.clone();
    }
}

#[cfg(feature = "warp-auto")]
fn parse_warp_account_bundle_json(raw: &str) -> anyhow::Result<core_mgr::WarpAccountBundle> {
    let val: serde_json::Value = serde_json::from_str(raw)?;
    let mut merged = core_mgr::WarpAccountBundle::default();
    if let Some(pw) = val.get("probe_wg_account")
        && let Some(b) = extract_bundle_from_value(pw)
    {
        merge_warp_bundle_fields(&mut merged, &b);
    }
    if let Some(mq) = val.get("masque_shared")
        && let Some(b) = extract_bundle_from_value(mq)
    {
        merge_warp_bundle_fields(&mut merged, &b);
    }
    if let Some(slots) = val.get("slots").and_then(serde_json::Value::as_array) {
        for slot in slots {
            if let Some(acct) = slot.get("account")
                && let Some(b) = extract_bundle_from_value(acct)
            {
                merge_warp_bundle_fields(&mut merged, &b);
            }
        }
    }
    if !merged.wg_private_key.is_empty() || !merged.masque_private_key.is_empty() {
        return Ok(merged);
    }
    extract_bundle_from_value(&val)
        .ok_or_else(|| anyhow::anyhow!("account JSON does not contain WG or MASQUE credentials"))
}

#[cfg(feature = "warp-auto")]
fn read_bounded_non_symlink_json_file(
    path: &std::path::Path,
    max_bytes: usize,
) -> anyhow::Result<String> {
    use std::io::Read as _;
    let meta = std::fs::symlink_metadata(path)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        anyhow::bail!(
            "refusing non-regular or symlink account file: {}",
            path.display()
        );
    }
    let limit = u64::try_from(max_bytes).unwrap_or(u64::MAX);
    if meta.len() > limit {
        anyhow::bail!("account file exceeds {max_bytes} bytes: {}", path.display());
    }
    let file = std::fs::File::open(path)?;
    let mut raw = String::new();
    file.take(limit.saturating_add(1))
        .read_to_string(&mut raw)?;
    if raw.len() > max_bytes {
        anyhow::bail!("account file exceeds {max_bytes} bytes: {}", path.display());
    }
    Ok(raw)
}

#[cfg(feature = "warp-auto")]
fn load_warp_account_bundle_from_file(
    path: &std::path::Path,
) -> anyhow::Result<core_mgr::WarpAccountBundle> {
    const MAX_ACCOUNT_FILE_BYTES: usize = 4 * 1024 * 1024;
    let raw = read_bounded_non_symlink_json_file(path, MAX_ACCOUNT_FILE_BYTES)?;
    parse_warp_account_bundle_json(&raw)
}

#[cfg(feature = "warp-auto")]
fn find_cached_warp_account_in_data_dir(
    data_dir: &std::path::Path,
) -> Option<core_mgr::WarpAccountBundle> {
    let wa_dir = data_dir.join("warp-auto");
    if let Ok(rd) = std::fs::read_dir(&wa_dir) {
        let mut paths: Vec<std::path::PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.extension().and_then(|e| e.to_str()) == Some("json")
                    && !p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.ends_with(".pending"))
            })
            .collect();
        paths.sort();
        for p in paths {
            if let Ok(bundle) = load_warp_account_bundle_from_file(&p)
                && !bundle.wg_private_key.trim().is_empty()
            {
                return Some(bundle);
            }
        }
    }

    for store_file in ["tachyon.yaml", "tachyon.json"] {
        let path = data_dir.join(store_file);
        if let Ok(raw) = read_bounded_non_symlink_json_file(&path, 8 * 1024 * 1024)
            && let Ok((parsed, _)) = store::parse_store_from_str_tolerant(&raw)
        {
            for src in parsed.outbound_sources.iter().filter(|s| s.enabled) {
                let priv_key = if !src.warp_private_key.trim().is_empty() {
                    src.warp_private_key.trim()
                } else {
                    src.wg_private_key.trim()
                };
                if priv_key.is_empty() {
                    continue;
                }
                if !matches!(src.source_type.as_str(), "warp" | "awg" | "wg") {
                    continue;
                }
                let peer_pub = if !src.warp_peer_public_key.trim().is_empty() {
                    src.warp_peer_public_key.trim().to_string()
                } else {
                    src.wg_peer_public_key.trim().to_string()
                };
                let res_raw = if !src.warp_reserved.trim().is_empty() {
                    src.warp_reserved.trim()
                } else {
                    src.wg_reserved.trim()
                };
                let wg_reserved = config_gen::parse_wg_reserved(res_raw)
                    .map(|b| b.to_vec())
                    .unwrap_or_default();
                return Some(core_mgr::WarpAccountBundle {
                    wg_private_key: priv_key.to_string(),
                    wg_peer_public_key: peer_pub,
                    wg_reserved,
                    ..Default::default()
                });
            }
        }
    }
    None
}

#[cfg(feature = "warp-auto")]
fn run_warp_scan_cli(args: &[String]) -> anyhow::Result<()> {
    let (mut opts, as_json, account_path) = match parse_warp_scan_cli_args(args)? {
        WarpScanCliAction::Help => {
            print!("{}", warp_scan_cli_help_text());
            return Ok(());
        }
        WarpScanCliAction::Version { as_json } => {
            if as_json {
                println!(
                    "{}",
                    serde_json::json!({
                        "scanner": "native",
                        "version": crate::store::TACHYON_VERSION,
                    })
                );
            } else {
                println!("{}", crate::store::TACHYON_VERSION);
            }
            return Ok(());
        }
        WarpScanCliAction::Scan {
            opts,
            as_json,
            account_path,
        } => (*opts, as_json, account_path),
    };

    let bundle = match account_path {
        Some(path) => Some(load_warp_account_bundle_from_file(&path)?),
        None => find_cached_warp_account_in_data_dir(&resolve_effective_data_dir()),
    };

    opts.deadline = std::time::Instant::now() + Duration::from_secs(30);
    let has_custom = !opts.custom_targets.is_empty();
    let rt = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(2)
        .thread_stack_size(512 * 1024)
        .enable_all()
        .build()?;
    let report = rt.block_on(warp_auto::run_native_warp_scan_report_with_bundle(
        opts.clone(),
        bundle.as_ref(),
        !has_custom,
    ))?;

    if report.used_ephemeral_wg_key {
        eprintln!(
            "[warn] No registered WARP WG account provided (--account) or cached in data dir; probing WG/AWG31 with an unregistered ephemeral key (Cloudflare WARP endpoints may ignore handshakes)."
        );
    }

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&warp_auto::format_native_scan_report_json(&report))?
        );
    } else if report.results.is_empty() {
        println!(
            "No reachable WARP endpoints found (scanned {}/{} candidates, {} failed).",
            report.scanned, report.total_candidates, report.failed
        );
    } else {
        for r in &report.results {
            println!(
                "{} proto={} rtt={}ms jitter={}ms loss={:.0}%",
                r.endpoint, r.protocol, r.rtt_ms, r.jitter_ms, r.loss_pct
            );
        }
        println!(
            "Scanned {}/{} candidates ({} working, {} failed).",
            report.scanned,
            report.total_candidates,
            report.results.len(),
            report.failed
        );
    }
    Ok(())
}

fn main() -> anyhow::Result<()> {
    sys_info::init_daemon_start_time();
    let (cli_overlay, args) = split_cli_overlay_arg(std::env::args().skip(1).collect());
    if should_print_help_for_args(&args) {
        print!("{}", ubus_bridge::cli_help_text());
        return Ok(());
    }
    let subcommand_early = args.first().map(String::as_str).unwrap_or("");
    #[cfg(target_os = "linux")]
    if subcommand_early == "keenetic-token" {
        anyhow::ensure!(
            args.len() == 1 || (args.len() == 2 && args[1] == "--generate"),
            "Usage: tachyon keenetic-token [--generate]"
        );
        return platform_keenetic::setup_token(args.len() == 2);
    }
    if matches!(subcommand_early, "version" | "-v" | "--version") {
        if args.iter().any(|a| a == "--json") {
            println!(
                "{}",
                serde_json::json!({
                    "version": crate::store::TACHYON_VERSION,
                    "edition": crate::store::TACHYON_EDITION,
                    "commit": crate::store::TACHYON_COMMIT_SHA,
                    "capabilities": crate::store::edition_capabilities_json(),
                })
            );
        } else {
            println!("tachyon {}", crate::store::TACHYON_VERSION);
        }
        return Ok(());
    }
    if matches!(subcommand_early, "warp-scan" | "warp_scan") {
        #[cfg(feature = "warp-auto")]
        {
            return run_warp_scan_cli(&args[1..]);
        }
        #[cfg(not(feature = "warp-auto"))]
        {
            anyhow::bail!("warp-scan requires tachyon full edition");
        }
    }
    if !is_local_cli_subcommand(subcommand_early) {
        let mut forward_args = args.clone();
        if subcommand_early == "reload"
            && forward_args.len() == 1
            && let Ok(reason) = std::env::var("TACHYON_RELOAD_REASON")
        {
            let trimmed = reason.trim();
            if !trimmed.is_empty() {
                forward_args.push(trimmed.to_string());
            }
        }
        if let Some((code, stdout, stderr)) = try_forward_cli_to_daemon(&forward_args) {
            if !stdout.is_empty() {
                print!("{stdout}");
            }
            if !stderr.is_empty() {
                eprint!("{stderr}");
            }
            if code != 0 {
                std::process::exit(code);
            }
            return Ok(());
        }
        if should_skip_standalone_reload(subcommand_early, has_daemon_init_script()) {
            eprintln!("[tachyon] reload skipped: daemon is not running");
            return Ok(());
        }
    }

    let data_dir = resolve_effective_data_dir();
    let store_path = data_dir.join("tachyon.yaml");

    let state = AppState::load_or_create(&store_path)?;
    if let Some(ref ov) = cli_overlay
        && matches!(
            subcommand_early,
            "daemon" | "serve" | "--daemon" | "start" | "reload" | "restart"
        )
    {
        let mut d = state.data.blocking_write();
        if d.settings.core_overlay_path != *ov {
            d.settings.core_overlay_path = ov.clone();
            state
                .dirty
                .store(true, std::sync::atomic::Ordering::Release);
        }
    }
    let core = CoreManager::new(Arc::clone(&state));

    let rt = tokio::runtime::Builder::new_current_thread()
        .max_blocking_threads(4)
        .thread_stack_size(512 * 1024)
        .enable_all()
        .build()?;

    rt.block_on(async move {
        let subcommand = args.first().map(String::as_str).unwrap_or("daemon");
        match subcommand {
            "version" | "-v" | "--version" => {
                if args.iter().any(|a| a == "--json") {
                    println!(
                        "{}",
                        serde_json::json!({
                            "version": crate::store::TACHYON_VERSION,
                            "edition": crate::store::TACHYON_EDITION,
                            "commit": crate::store::TACHYON_COMMIT_SHA,
                            "capabilities": crate::store::edition_capabilities_json(),
                        })
                    );
                } else {
                    println!("tachyon {}", crate::store::TACHYON_VERSION);
                }
                Ok(())
            }
            "edition" => {
                let sub = args.get(1).map(String::as_str).unwrap_or("status");
                match sub {
                    "status" => {
                        let core_edition = core.detect_core_edition().await;
                        let d = state.data.read().await;
                        println!(
                            "{}",
                            serde_json::to_string_pretty(&serde_json::json!({
                                "tachyon_edition": crate::store::TACHYON_EDITION,
                                "core_edition": core_edition,
                                "preferred_edition": d.settings.preferred_edition,
                                "preferred_core_edition": d.settings.preferred_core_edition,
                                "capabilities": crate::store::edition_capabilities_json(),
                            }))?
                        );
                        Ok(())
                    }
                    "switch" => {
                        let target = args
                            .get(2)
                            .map(String::as_str)
                            .ok_or_else(|| anyhow::anyhow!("usage: tachyon edition switch <full|light> [--with-core]"))?;
                        let with_core = args.iter().any(|a| a == "--with-core");
                        let res = updater::switch_edition_cli(&state, &core, target, with_core)
                            .await
                            .map_err(|e| anyhow::anyhow!("{e}"))?;
                        println!("{}", crate::store::to_json_string_pretty_via_compact(&res)?);
                        Ok(())
                    }
                    other => Err(anyhow::anyhow!(
                        "unknown edition subcommand '{other}' (expected status or switch)"
                    )),
                }
            }
            "profile" => {
                let sub = args.get(1).map(String::as_str).unwrap_or("list");
                let port = state.data.read().await.settings.listen_port.max(1);
                let send_daemon_profile_http =
                    |method: &str, path: &str, json_body: Option<String>| -> Option<String> {
                        let addr: SocketAddr =
                            SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
                        let mut stream =
                            TcpStream::connect_timeout(&addr, Duration::from_millis(600)).ok()?;
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                        let ipc_hdr = std::fs::read_to_string(runtime_ipc_token_path())
                            .ok()
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .map(|tok| format!("X-Tachyon-Local-Token: {tok}\r\n"))
                            .unwrap_or_default();
                        let body_str = json_body.unwrap_or_default();
                        let req = if body_str.is_empty() {
                            format!(
                                "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{ipc_hdr}Connection: close\r\n\r\n"
                            )
                        } else {
                            format!(
                                "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n{ipc_hdr}Connection: close\r\nContent-Length: {}\r\n\r\n{body_str}",
                                body_str.len()
                            )
                        };
                        stream.write_all(req.as_bytes()).ok()?;
                        stream.flush().ok()?;
                        let mut raw = Vec::new();
                        stream.take(512 * 1024).read_to_end(&mut raw).ok()?;
                        let sep = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
                        Some(String::from_utf8_lossy(&raw[sep + 4..]).to_string())
                    };
                match sub {
                    "list" | "status" => {
                        if let Some(resp) =
                            send_daemon_profile_http("GET", "/api/routing-profiles", None)
                        {
                            println!("{resp}");
                        } else {
                            let overview =
                                routing_profiles::build_routing_profiles_overview(&core).await;
                            println!("{}", crate::store::to_json_string_pretty_via_compact(&overview)?);
                        }
                        Ok(())
                    }
                    "set" => {
                        let target = args
                            .get(2)
                            .map(String::as_str)
                            .ok_or_else(|| anyhow::anyhow!("usage: tachyon profile set <slug|auto>"))?;
                        let payload = serde_json::json!({ "profile": target }).to_string();
                        if let Some(resp) = send_daemon_profile_http(
                            "POST",
                            "/api/routing-profiles/activate",
                            Some(payload),
                        ) {
                            println!("{resp}");
                        } else if target.eq_ignore_ascii_case("auto") {
                            {
                                let mut d = state.data.write().await;
                                d.settings.routing_profile_mode = "auto".to_string();
                            }
                            state.save().await?;
                            let res = routing_profiles::evaluate_and_apply_auto_profile(
                                &core,
                                "cli_auto",
                                None,
                                None,
                            )
                            .await;
                            println!("{}", crate::store::to_json_string_pretty_via_compact(&res)?);
                        } else {
                            let res = routing_profiles::apply_routing_profile(
                                &core,
                                target,
                                Some("manual"),
                                "cli",
                                true,
                            )
                            .await?;
                            println!("{}", crate::store::to_json_string_pretty_via_compact(&res)?);
                        }
                        Ok(())
                    }
                    "mwan3-event" => {
                        let action = args.get(2).map(String::as_str).unwrap_or("");
                        let iface = args.get(3).map(String::as_str).unwrap_or("");
                        let payload = serde_json::json!({
                            "action": action,
                            "interface": iface,
                        })
                        .to_string();
                        if let Some(resp) = send_daemon_profile_http(
                            "POST",
                            "/api/routing-profiles/mwan3-event",
                            Some(payload),
                        ) {
                            println!("{resp}");
                        }
                        Ok(())
                    }
                    other => Err(anyhow::anyhow!(
                        "unknown profile subcommand '{other}' (expected list|set|mwan3-event)"
                    )),
                }
            }
            "status" => {
                core.poll_telemetry_and_reconcile(0).await;
                let doc = diagnostics::run_local_doctor_with_core(&state, &core).await;
                println!("{}", crate::store::to_json_string_pretty_via_compact(&doc)?);
                Ok(())
            }
            "quick_fix" => {
                let fix_id = args.get(1).map(String::as_str).unwrap_or("restart_core");
                let res = diagnostics::apply_quick_fix_verified_with_trigger(
                    &state, &core, fix_id, false, false, "cli",
                )
                .await?;
                println!("{}", res.message);
                anyhow::ensure!(res.ok, "{}", res.message);
                Ok(())
            }
            "rollback" => {
                let res = diagnostics::apply_quick_fix_verified_with_trigger(
                    &state,
                    &core,
                    "rollback_known_good",
                    false,
                    true,
                    "cli",
                )
                .await?;
                println!("{}", res.message);
                anyhow::ensure!(res.ok, "{}", res.message);
                Ok(())
            }
            "update-lists" | "update_lists" => {
                let res = updater::run_list_update_now(&core).await;
                let ok = res
                    .get("ok")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                println!("{}", crate::store::to_json_string_pretty_via_compact(&res)?);
                if ok {
                    Ok(())
                } else {
                    let msg = res
                        .pointer("/result/message")
                        .or_else(|| res.get("error"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("List update failed");
                    Err(anyhow::anyhow!("{msg}"))
                }
            }
            "lists" => {
                if args.get(1).map(String::as_str) != Some("update") {
                    return Err(anyhow::anyhow!("usage: tachyon lists update [--json]"));
                }
                let res = updater::run_list_update_now(&core).await;
                let ok = res
                    .get("ok")
                    .and_then(serde_json::Value::as_bool)
                    .unwrap_or(false);
                if args.iter().any(|a| a == "--json") {
                    println!("{}", crate::store::to_json_string_pretty_via_compact(&res)?);
                } else {
                    print!("{}", yaml_codec::to_yaml_string(&res));
                }
                if ok {
                    Ok(())
                } else {
                    let msg = res
                        .pointer("/result/message")
                        .or_else(|| res.get("error"))
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("List update failed");
                    Err(anyhow::anyhow!("{msg}"))
                }
            }
            "trs" => {
                if args.get(1).map(String::as_str) != Some("inspect") {
                    return Err(anyhow::anyhow!(
                        "usage: tachyon trs inspect <path> [--limit N] [--json]"
                    ));
                }
                let mut target_path: Option<String> = None;
                let mut limit: usize = 20;
                let mut as_json = false;
                let mut i = 2usize;
                while i < args.len() {
                    match args[i].as_str() {
                        "--json" => {
                            as_json = true;
                            i += 1;
                        }
                        "--limit" if i + 1 < args.len() => {
                            limit = args[i + 1].parse::<usize>().unwrap_or(20).min(500);
                            i += 2;
                        }
                        a if !a.starts_with('-') && target_path.is_none() => {
                            target_path = Some(a.to_string());
                            i += 1;
                        }
                        _ => i += 1,
                    }
                }
                let Some(path) = target_path else {
                    return Err(anyhow::anyhow!(
                        "usage: tachyon trs inspect <path> [--limit N] [--json]"
                    ));
                };
                let bytes = std::fs::read(&path)?;
                let rep =
                    tdlt::inspect_trs_bytes(&bytes, limit).map_err(|e| anyhow::anyhow!("{e}"))?;
                if as_json {
                    println!("{}", crate::store::to_json_string_pretty_via_compact(&rep)?);
                } else {
                    print!("{}", yaml_codec::to_yaml_string(&rep));
                }
                Ok(())
            }
            "import-legacy" | "import_legacy" => {
                let mut candidate = state.data.read().await.clone();
                let count = match (args.get(1), args.get(2)) {
                    (Some(uci), Some(cache)) => candidate.import_legacy_router_files_with_cache(
                        &[std::path::Path::new(uci)],
                        std::path::Path::new(cache),
                    ),
                    (Some(uci), None) => candidate.import_legacy_router_files_with_cache(
                        &[std::path::Path::new(uci)],
                        std::path::Path::new("/etc/tachyon/subscription-cache"),
                    ),
                    _ => candidate.import_legacy_router_files(),
                };
                transaction::commit_transaction(&state, candidate).await?;
                println!("Imported {count} legacy router configuration objects.");
                Ok(())
            }
            "explain" => {
                let target = args.get(1).map(String::as_str).unwrap_or("www.youtube.com");
                let client_ip = args.get(2).map(String::as_str).unwrap_or("192.168.1.100");
                let d = state.data.read().await.clone();
                let res = diagnostics::explain_route_with_engine(
                    &core, &d, client_ip, target, 443, "tcp",
                )
                .await;
                println!("{}", crate::store::to_json_string_pretty_via_compact(&res)?);
                Ok(())
            }
            "route_explain" => {
                let client_ip = args.get(1).map(String::as_str).unwrap_or("192.168.1.100");
                let target = args.get(2).map(String::as_str).unwrap_or("www.youtube.com");
                let port = args
                    .get(3)
                    .and_then(|p| p.parse::<u16>().ok())
                    .unwrap_or(443);
                let proto = args.get(4).map(String::as_str).unwrap_or("tcp");
                let d = state.data.read().await.clone();
                let res = diagnostics::explain_route_with_engine(
                    &core, &d, client_ip, target, port, proto,
                )
                .await;
                println!("{}", crate::store::to_json_string_pretty_via_compact(&res)?);
                Ok(())
            }
            "config_plan" => {
                let d = Box::new(state.data.read().await.clone());
                let mut plan = transaction::analyze_config_plan(&d);
                keenetic_policy::plan(&d, &mut plan).await;
                println!("{}", crate::store::to_json_string_pretty_via_compact(&plan)?);
                Ok(())
            }
            "compile_config" => {
                let ov_path = {
                    let d = state.data.read().await;
                    cli_overlay
                        .clone()
                        .unwrap_or_else(|| d.settings.core_overlay_path.clone())
                };
                let d = state.data.read().await;
                let mut cfg = config_gen::compile_core_config(&d)?;
                yaml_codec::apply_overlay_file_to_value(&mut cfg, &ov_path)?;
                println!("{}", crate::store::to_json_string_pretty_via_compact(&cfg)?);
                Ok(())
            }
            "compile_yaml" => {
                let ov_path = {
                    let d = state.data.read().await;
                    cli_overlay
                        .clone()
                        .unwrap_or_else(|| d.settings.core_overlay_path.clone())
                };
                let d = state.data.read().await;
                let cfg = config_gen::compile_core_config(&d)?;
                let v1 = yaml_codec::compile_legacy_ir_to_tachyon_v1_with_overlay(&cfg, &ov_path)?;
                print!("{}", yaml_codec::to_yaml_string(&v1));
                Ok(())
            }
            "config" => {
                let sub = args.get(1).map(String::as_str).unwrap_or("yaml");
                match sub {
                    "yaml" | "effective" => {
                        let d = state.data.read().await;
                        let map = store::build_unified_tachyon_yaml_map(&d);
                        print!("{}", yaml_codec::to_yaml_string(&serde_json::Value::Object(map)));
                        Ok(())
                    }
                    "check" => {
                        let raw = std::fs::read_to_string(&state.path)?;
                        let (parsed, _) = store::parse_store_from_str_tolerant(&raw)?;
                        let ov_path = cli_overlay
                            .clone()
                            .unwrap_or_else(|| parsed.settings.core_overlay_path.clone());
                        let bin = core.resolve_bin_path().await;
                        if std::path::Path::new(&bin).exists() {
                            let ir = config_gen::compile_core_config(&parsed)?;
                            let v1 =
                                yaml_codec::compile_legacy_ir_to_tachyon_v1_with_overlay(&ir, &ov_path)?;
                            core_mgr::CoreManager::run_core_check_on_yaml_value(&bin, &v1)
                                .await
                                .map_err(|e| anyhow::anyhow!("tachyon-core check failed: {e}"))?;
                        } else {
                            let ir = config_gen::compile_core_config(&parsed)?;
                            let v1 =
                                yaml_codec::compile_legacy_ir_to_tachyon_v1_with_overlay(&ir, &ov_path)?;
                            let _ = yaml_codec::to_yaml_string(&v1);
                        }
                        println!("OK: {} valid", state.path.display());
                        Ok(())
                    }
                    "fmt" => {
                        let raw = std::fs::read_to_string(&state.path)?;
                        let map = {
                            let d = state.data.read().await;
                            store::build_unified_tachyon_yaml_map(&d)
                        };
                        let formatted = yaml_codec::patch_yaml_document(&raw, &map, true)
                            .map_err(|e| anyhow::anyhow!("{e}"))?;
                        if args.iter().any(|a| a == "-w" || a == "--write") {
                            crypto_gen::write_bytes_with_mode_if_changed(
                                &state.path,
                                formatted.as_bytes(),
                                0o600,
                            )?;
                        } else {
                            print!("{formatted}");
                        }
                        Ok(())
                    }
                    "migrate" => {
                        let in_path = args
                            .get(2)
                            .map(std::path::PathBuf::from)
                            .unwrap_or_else(|| data_dir.join("tachyon.json"));
                        let raw = std::fs::read_to_string(&in_path)?;
                        let (parsed, _) = store::parse_store_from_str_tolerant(&raw)?;
                        let map = store::build_unified_tachyon_yaml_map(&parsed);
                        let yaml = yaml_codec::to_yaml_string(&serde_json::Value::Object(map));
                        if let Some(pos) = args.iter().position(|a| a == "-o" || a == "--output")
                            && let Some(out_p) = args.get(pos + 1)
                        {
                            crypto_gen::write_bytes_with_mode_if_changed(
                                std::path::Path::new(out_p),
                                yaml.as_bytes(),
                                0o600,
                            )?;
                        } else {
                            print!("{yaml}");
                        }
                        Ok(())
                    }
                    other => Err(anyhow::anyhow!(
                        "unknown config subcommand '{other}' (expected yaml|effective|check|fmt|migrate)"
                    )),
                }
            }
            "compile_nft" => {
                let d = state.data.read().await;
                print!("{}", net_stack::compile_nftables_ruleset(&d));
                Ok(())
            }
            "compile_iptables" => {
                let mut d = Box::new(state.data.read().await.clone());
                if d.settings.selected_policies() {
                    d.settings.keenetic_scope = Some(keenetic_policy::preflight(&d).await?);
                }
                print!("{}", net_stack_iptables::compile_iptables_preview(&d));
                Ok(())
            }
            "reconcile-net" | "reconcile_net" => {
                let d = state.data.read().await.clone();
                // NDM can call the hook before the daemon has created its
                // selected-mode marker. Its own RCI server must stay free.
                if d.settings.selected_policies()
                    && platform::is_keenetic()
                    && std::env::var("TACHYON_NDM_HOOK").as_deref() == Ok("1")
                {
                    return net_stack_iptables::queue_policy_refresh();
                }
                if d.settings.proxy_mode == "ebpf"
                    && d.settings.ebpf_auto_fallback_tproxy
                    && let Ok(status) = core
                        .clash_request("GET", "/tachyon/ebpf/status", None)
                        .await
                {
                    let active = status
                        .get("active")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false);
                    let fallback_active = status
                        .get("fallback_active")
                        .and_then(serde_json::Value::as_bool)
                        .unwrap_or(false);
                    net_stack::set_ebpf_runtime_fallback_active(fallback_active || !active);
                } else {
                    net_stack::set_ebpf_runtime_fallback_active(false);
                }
                net_stack::reconcile_network_stack(&d).await?;
                Ok(())
            }
            "support_bundle" => {
                diagnostics::refresh_live_telemetry(&state, &core).await;
                let bundle = diagnostics::build_support_bundle_with_core(&state, &core).await;
                println!("{}", crate::store::to_json_string_pretty_via_compact(&bundle)?);
                Ok(())
            }
            "bug_report" | "bugreport" => {
                diagnostics::refresh_live_telemetry(&state, &core).await;
                let yaml = diagnostics::build_bugreport_yaml(&state, &core).await;
                print!("{yaml}");
                Ok(())
            }
            "dns-selftest" | "dns_selftest" => {
                let mut seconds = 10u64;
                let mut domain = "example.com".to_string();
                let mut i = 2usize;
                while i < args.len() {
                    if args[i] == "--seconds" && let Some(v) = args.get(i + 1) {
                        seconds = v.parse::<u64>().unwrap_or(10);
                        i += 2;
                        continue;
                    }
                    if args[i] == "--domain" && let Some(v) = args.get(i + 1) {
                        domain = v.clone();
                        i += 2;
                        continue;
                    }
                    i += 1;
                }
                let res = diagnostics::run_dns_selftest(&state, seconds, &domain).await;
                println!("{}", crate::store::to_json_string_pretty_via_compact(&res)?);
                Ok(())
            }
            "dns" if args.get(2).map(String::as_str) == Some("selftest") => {
                let mut seconds = 10u64;
                let mut domain = "example.com".to_string();
                let mut i = 3usize;
                while i < args.len() {
                    if args[i] == "--seconds" && let Some(v) = args.get(i + 1) {
                        seconds = v.parse::<u64>().unwrap_or(10);
                        i += 2;
                        continue;
                    }
                    if args[i] == "--domain" && let Some(v) = args.get(i + 1) {
                        domain = v.clone();
                        i += 2;
                        continue;
                    }
                    i += 1;
                }
                let res = diagnostics::run_dns_selftest(&state, seconds, &domain).await;
                println!("{}", crate::store::to_json_string_pretty_via_compact(&res)?);
                Ok(())
            }
            "diag" => {
                let redacted = !args.iter().any(|a| a == "--raw");
                let rep = diagnostics::build_diag_report(&state, &core, redacted).await;
                println!("{}", crate::store::to_json_string_pretty_via_compact(&rep)?);
                Ok(())
            }
            "nodes-status" | "nodes_status" | "outbound-status" => {
                let rep = diagnostics::build_nodes_status_report(&state, &core).await;
                println!("{}", crate::store::to_json_string_pretty_via_compact(&rep)?);
                Ok(())
            }
            "probe-tls" | "probe_tls" => {
                let mut target = String::new();
                let mut ip = None;
                let mut sni = None;
                let mut port = None;
                let mut fingerprint = Some("chrome".to_string());
                let mut http_get = None;
                let mut routing_mark = None;
                let mut timeout_ms = Some(5000u64);
                let mut i = 1usize;
                while i < args.len() {
                    match args[i].as_str() {
                        "--ip" if i + 1 < args.len() => {
                            ip = Some(args[i + 1].clone());
                            i += 2;
                        }
                        "--sni" if i + 1 < args.len() => {
                            sni = Some(args[i + 1].clone());
                            i += 2;
                        }
                        "--port" if i + 1 < args.len() => {
                            port = args[i + 1].parse::<u16>().ok();
                            i += 2;
                        }
                        "--fingerprint" if i + 1 < args.len() => {
                            fingerprint = Some(args[i + 1].clone());
                            i += 2;
                        }
                        "--http-get" if i + 1 < args.len() => {
                            http_get = Some(args[i + 1].clone());
                            i += 2;
                        }
                        "--routing-mark" if i + 1 < args.len() => {
                            routing_mark = Some(args[i + 1].clone());
                            i += 2;
                        }
                        "--timeout-ms" if i + 1 < args.len() => {
                            timeout_ms = args[i + 1].parse::<u64>().ok();
                            i += 2;
                        }
                        "--format" if i + 1 < args.len() => {
                            i += 2;
                        }
                        arg if !arg.starts_with('-') && target.is_empty() => {
                            target = arg.to_string();
                            i += 1;
                        }
                        _ => i += 1,
                    }
                }
                let rep = diagnostics::run_probe_tls_with_core(
                    &core,
                    &target,
                    ip.as_deref(),
                    sni.as_deref(),
                    port,
                    fingerprint.as_deref(),
                    http_get.as_deref(),
                    routing_mark.as_deref(),
                    timeout_ms,
                )
                .await;
                println!("{}", crate::store::to_json_string_pretty_via_compact(&rep)?);
                if rep.get("ok").and_then(serde_json::Value::as_bool).unwrap_or(false) {
                    Ok(())
                } else {
                    Err(anyhow::anyhow!(
                        "{}",
                        rep.get("error")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("probe-tls failed")
                    ))
                }
            }
            "subscription" if args.get(1).map(String::as_str) == Some("benchmark") => {
                let mut src_target = String::new();
                let mut probe_url = None;
                let mut rounds = None;
                let mut timeout_ms = None;
                let mut concurrency = None;
                let mut download_url = None;
                let mut download_bytes = None;
                let mut top = None;
                let mut i = 2usize;
                while i < args.len() {
                    match args[i].as_str() {
                        "--url" if i + 1 < args.len() => {
                            probe_url = Some(args[i + 1].clone());
                            i += 2;
                        }
                        "--rounds" if i + 1 < args.len() => {
                            rounds = args[i + 1].parse::<u32>().ok();
                            i += 2;
                        }
                        "--timeout" if i + 1 < args.len() => {
                            timeout_ms = args[i + 1].parse::<u64>().ok();
                            i += 2;
                        }
                        "--concurrency" if i + 1 < args.len() => {
                            concurrency = args[i + 1].parse::<u32>().ok();
                            i += 2;
                        }
                        "--download-url" if i + 1 < args.len() => {
                            download_url = Some(args[i + 1].clone());
                            i += 2;
                        }
                        "--download-bytes" if i + 1 < args.len() => {
                            download_bytes = args[i + 1].parse::<u64>().ok();
                            i += 2;
                        }
                        "--top" if i + 1 < args.len() => {
                            top = args[i + 1].parse::<u32>().ok();
                            i += 2;
                        }
                        "--format" if i + 1 < args.len() => {
                            i += 2;
                        }
                        arg if !arg.starts_with('-') && src_target.is_empty() => {
                            src_target = arg.to_string();
                            i += 1;
                        }
                        _ => i += 1,
                    }
                }
                let rep = core
                    .benchmark_subscription_cli_json(
                        &src_target,
                        probe_url.as_deref(),
                        rounds,
                        timeout_ms,
                        concurrency,
                        download_url.as_deref(),
                        download_bytes,
                        top,
                    )
                    .await?;
                println!("{}", crate::store::to_json_string_pretty_via_compact(&rep)?);
                Ok(())
            }
            #[cfg(feature = "mcp")]
            "mcp" => mcp::run_stdio_mcp(state, core).await,
            #[cfg(not(feature = "mcp"))]
            "mcp" => Err(anyhow::anyhow!("mcp requires tachyon full edition")),
            "start" => core.start().await,
            "stop" => core.stop().await,
            "stop-shutdown" => core.stop_for_shutdown().await,
            "stop-and-restore-native" | "stop_and_restore_native" => {
                run_stop_and_restore_native_with(
                    || core.stop(),
                    net_stack::restore_native_network_stack,
                )
                .await
            }
            "doctor" => {
                let do_fix = args.iter().any(|a| a == "--fix");
                let allow_config = args.iter().any(|a| a == "--allow-config");
                diagnostics::refresh_live_telemetry(&state, &core).await;
                if do_fix {
                    let mode = if allow_config {
                        remediation::DoctorPlanMode::AllApproved
                    } else {
                        remediation::DoctorPlanMode::SafeOnly
                    };
                    let _ = Box::pin(remediation::apply_doctor_plan(
                        &state, &core, mode, "cli",
                    ))
                    .await;
                }
                let final_rep = diagnostics::run_local_doctor_with_core(&state, &core).await;
                println!("{}", crate::store::to_json_string_pretty_via_compact(&final_rep)?);
                Ok(())
            }
            "reload" | "restart" => {
                if should_skip_standalone_reload(subcommand, has_daemon_init_script()) {
                    eprintln!("[tachyon] reload skipped: daemon is not running");
                    return Ok(());
                }
                {
                    let d_snap = state.data.read().await;
                    ubus_bridge::sync_from_store_to_json_and_cache(&d_snap);
                }
                core.apply_or_reload().await?;
                if subcommand == "reload" {
                    let reason = args
                        .get(1)
                        .cloned()
                        .or_else(|| std::env::var("TACHYON_RELOAD_REASON").ok())
                        .unwrap_or_default();
                    let reason_lc = reason.trim().to_ascii_lowercase();
                    if reason_lc.contains("wan")
                        || reason_lc.contains("ifup")
                        || reason_lc.contains("uplink")
                    {
                        let _ = Box::pin(core.reconcile_uplink_routes(reason.trim())).await;
                    }
                }
                Ok(())
            }
            "daemon" | "serve" | "--daemon" => {
                #[cfg(unix)]
                detach_daemon_session();
                ubus_bridge::mark_daemon_mode();
                #[cfg(feature = "warp-auto")]
                crate::warp_auto::reconcile_pending_state_files(&state).await;
                #[cfg(feature = "switch-history")]
                core.enable_switch_history();
                {
                    let d_snap = state.data.read().await;
                    ubus_bridge::sync_from_store_to_json_and_cache(&d_snap);
                }
                eprintln!("[tachyon] store path: {}", store_path.display());

                let (listen_addr, port, base_path) = {
                    let d = state.data.read().await;
                    (
                        d.settings.listen_addr.clone(),
                        d.settings.listen_port,
                        d.settings.web_base_path.clone(),
                    )
                };
                let (listener, bound_addr) =
                    api::bind_panel_listener_with_retry(&listen_addr, port).await?;
                write_daemon_runtime_markers(&state.local_ipc_token);
                IS_DAEMON_PROCESS.store(true, std::sync::atomic::Ordering::Relaxed);
                let server_handle = tokio::spawn(api::run_server_on_listener(
                    listener,
                    bound_addr,
                    base_path,
                    Arc::clone(&state),
                    Arc::clone(&core),
                ));
                let server_abort = server_handle.abort_handle();
                let shutting_down = Arc::new(std::sync::atomic::AtomicBool::new(false));
                DAEMON_SHUTTING_DOWN.store(false, std::sync::atomic::Ordering::SeqCst);
                let (shutdown_done_tx, shutdown_done_rx) = tokio::sync::oneshot::channel::<()>();

                let state_sig = Arc::clone(&state);
                let core_sig = Arc::clone(&core);
                let shutting_down_sig = Arc::clone(&shutting_down);
                tokio::spawn(async move {
                    #[cfg(unix)]
                    {
                        let mut sighup = tokio::signal::unix::signal(
                            tokio::signal::unix::SignalKind::hangup(),
                        )
                        .ok();
                        let mut sigterm = tokio::signal::unix::signal(
                            tokio::signal::unix::SignalKind::terminate(),
                        )
                        .expect("failed to install SIGTERM handler");
                        loop {
                            tokio::select! {
                                _ = tokio::signal::ctrl_c() => break,
                                _ = sigterm.recv() => break,
                                res = async {
                                    match sighup.as_mut() {
                                        Some(s) => s.recv().await,
                                        None => std::future::pending::<Option<()>>().await,
                                    }
                                } => {
                                    if res.is_none() {
                                        sighup = None;
                                    }
                                    eprintln!("[tachyon] ignoring SIGHUP in daemon mode");
                                }
                            }
                        }
                    }
                    #[cfg(not(unix))]
                    {
                        let _ = tokio::signal::ctrl_c().await;
                    }
                    eprintln!("\n[tachyon] shutting down...");
                    DAEMON_SHUTTING_DOWN.store(true, std::sync::atomic::Ordering::SeqCst);
                    shutting_down_sig.store(true, std::sync::atomic::Ordering::SeqCst);
                    core_sig.mark_shutting_down();
                    server_abort.abort();
                    run_graceful_shutdown_with_budget(
                        &state_sig,
                        &core_sig,
                        DAEMON_SHUTDOWN_BUDGET,
                    )
                    .await;
                    let _ = shutdown_done_tx.send(());
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    std::process::exit(0);
                });

                let derp_state = Arc::clone(&state);
                let derp_core = Arc::clone(&core);
                let derp_shutting_down = Arc::clone(&shutting_down);
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    loop {
                        if derp_shutting_down.load(std::sync::atomic::Ordering::SeqCst) {
                            break;
                        }
                        let needs_derp = {
                            let d = derp_state.data.read().await;
                            d.settings.webrtc_stun_exceptions.iter().any(|e| {
                                e.enabled && e.target_mode.eq_ignore_ascii_case("tailscale_derp")
                            })
                        };
                        if needs_derp {
                            let cache_path = std::path::Path::new(
                                net_stack::TAILSCALE_DERP_CACHE_PATH,
                            );
                            let now_unix = store::unix_now_secs().max(0) as u64;
                            let stale = net_stack::load_tailscale_derp_cache(cache_path)
                                .is_none_or(|c| now_unix.saturating_sub(c.updated_at) >= 12 * 3600);
                            if stale
                                && let Ok(bytes) = derp_core
                                    .curl_fetch_with_doh_fallback(
                                        net_stack::TAILSCALE_DERP_MAP_URL,
                                        false,
                                        15,
                                        None,
                                    )
                                    .await
                                && let Ok(raw) = std::str::from_utf8(&bytes)
                                && let Ok(parsed) =
                                    net_stack::parse_tailscale_derpmap_json(raw, now_unix)
                                && net_stack::save_tailscale_derp_cache(cache_path, &parsed).is_ok()
                            {
                                let _ = derp_core.apply_or_reload().await;
                            }
                        }
                        tokio::time::sleep(Duration::from_secs(12 * 3600)).await;
                    }
                });

                let boot_state = Arc::clone(&state);
                let boot_core = Arc::clone(&core);
                let boot_shutting_down = Arc::clone(&shutting_down);
                tokio::spawn(async move {
                    let mut attached = false;
                    if let Some((ext_pid, _)) =
                        sys_info::find_running_process_by_name("tachyon-core")
                    {
                        let expected_bin = boot_core.resolve_bin_path().await;
                        let running_exe = std::fs::read_link(format!("/proc/{ext_pid}/exe"))
                            .map(|p| p.to_string_lossy().to_string())
                            .unwrap_or_default();
                        let stale_exe = running_exe.ends_with(" (deleted)")
                            || (!running_exe.is_empty()
                                && !expected_bin.is_empty()
                                && running_exe != expected_bin);
                        if stale_exe {
                            eprintln!(
                                "[tachyon] restarting stale tachyon-core (PID {ext_pid}, exe={running_exe}, expected={expected_bin})"
                            );
                            match boot_core.start().await {
                                Ok(()) => attached = true,
                                Err(e) => eprintln!("[tachyon] core restart failed: {e:#}"),
                            }
                        } else {
                            eprintln!("[tachyon] attached to running tachyon-core (PID {ext_pid})");
                            let identity = sys_info::capture_process_identity(ext_pid);
                            let store_snapshot = { boot_state.data.read().await.clone() };
                            if let Err(e) = net_stack::apply_network_stack(&store_snapshot).await {
                                eprintln!("[tachyon] net_stack apply on attach failed: {e:#}");
                            }
                            let nft_ok = net_stack::check_nft_table_active().await;
                            let mut live = boot_state.live.write().await;
                            live.core_running = true;
                            live.core_pid = Some(ext_pid);
                            live.core_identity = identity;
                            live.nft_table_active = nft_ok;
                            attached = true;
                        }
                    }
                    if !attached
                        && !boot_core.is_shutting_down()
                        && !boot_core.is_manually_stopped()
                    {
                        for attempt in 0..3u8 {
                            if boot_core.is_shutting_down()
                                || boot_core.is_manually_stopped()
                                || boot_shutting_down.load(std::sync::atomic::Ordering::SeqCst)
                            {
                                break;
                            }
                            match boot_core.start().await {
                                Ok(()) => break,
                                Err(e) => {
                                    eprintln!(
                                        "[tachyon] initial core start attempt {}/3 failed: {e:#}",
                                        attempt + 1
                                    );
                                    if attempt < 2 {
                                        tokio::time::sleep(Duration::from_secs(if attempt == 0 {
                                            2
                                        } else {
                                            5
                                        }))
                                        .await;
                                    }
                                }
                            }
                        }
                    }
                    if boot_core.is_shutting_down()
                        || boot_shutting_down.load(std::sync::atomic::Ordering::SeqCst)
                    {
                        return;
                    }
                    boot_core.refresh_core_version().await;
                    boot_core.poll_telemetry_and_reconcile(0).await;
                    if boot_core.is_shutting_down()
                        || boot_shutting_down.load(std::sync::atomic::Ordering::SeqCst)
                    {
                        return;
                    }
                    boot_core.spawn_background_loop();
                    #[cfg(feature = "warp-auto")]
                    warp_auto::cleanup_stale_warp_probe_artifacts();
                    #[cfg(feature = "adguard-hosts")]
                    adguard_hosts::spawn_adguard_hosts_loop(
                        Arc::clone(&boot_state),
                        Arc::clone(&boot_core),
                    );
                    #[cfg(feature = "smart-detect")]
                    smart_detect::spawn_smart_detect_loop(
                        Arc::clone(&boot_state),
                        Arc::clone(&boot_core),
                    );
                    #[cfg(feature = "tg-bot")]
                    tg_bot::spawn_tg_bot_loop(Arc::clone(&boot_state), Arc::clone(&boot_core));
                    #[cfg(feature = "stream")]
                    stream_mgr::spawn_autostart_if_enabled(Arc::clone(&boot_state));
                    #[cfg(feature = "tv-skip")]
                    tv_skip::spawn_autostart_if_enabled(Arc::clone(&boot_state));
                });

                await_panel_server_or_graceful_shutdown(
                    server_handle,
                    &shutting_down,
                    shutdown_done_rx,
                    DAEMON_SHUTDOWN_BUDGET + Duration::from_millis(800),
                )
                .await
            }
            _ => {
                {
                    let d_snap = state.data.read().await;
                    ubus_bridge::sync_from_store_to_json_and_cache(&d_snap);
                }
                let (code, stdout, stderr) =
                    ubus_bridge::execute_tachyon_cli(&args, &state, &core).await;
                if !stdout.is_empty() {
                    print!("{stdout}");
                }
                if !stderr.is_empty() {
                    eprint!("{stderr}");
                }
                if code != 0 {
                    std::process::exit(code);
                }
                Ok(())
            }
        }
    })
}

pub(crate) async fn run_stop_and_restore_native_with<S, SFut, R, RFut>(
    stop_fn: S,
    restore_fn: R,
) -> anyhow::Result<()>
where
    S: FnOnce() -> SFut,
    SFut: std::future::Future<Output = anyhow::Result<()>>,
    R: FnOnce() -> RFut,
    RFut: std::future::Future<Output = anyhow::Result<()>>,
{
    stop_fn().await?;
    restore_fn().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn test_local_cli_subcommand_allowlist_includes_shutdown_commands() {
        assert!(is_local_cli_subcommand("stop-shutdown"));
        assert!(is_local_cli_subcommand("stop-and-restore-native"));
        assert!(is_local_cli_subcommand("stop_and_restore_native"));
        assert!(is_local_cli_subcommand("daemon"));
        assert!(is_local_cli_subcommand("status"));
        assert!(is_local_cli_subcommand("update-lists"));
        assert!(is_local_cli_subcommand("update_lists"));
        assert!(is_local_cli_subcommand("lists"));
        assert!(is_local_cli_subcommand("trs"));
        assert!(!is_local_cli_subcommand("reload"));
        assert!(!is_local_cli_subcommand("start"));
        assert!(!is_local_cli_subcommand("stop"));
    }

    #[tokio::test]
    async fn test_graceful_shutdown_completes_within_budget_even_if_core_stalls() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_main_shutdown_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let store_path = dir.join("store.json");
        let state = AppState::load_or_create(&store_path).expect("load state");
        {
            let mut d = state.data.write().await;
            d.settings.tun_mtu = 1412;
        }
        state
            .dirty
            .store(true, std::sync::atomic::Ordering::Release);
        let core = CoreManager::new(Arc::clone(&state));
        // Hold reload_lock to simulate an in-flight start/reload blocking stop_for_shutdown.
        let _lock_guard = core.reload_lock.lock().await;

        assert!(DAEMON_SHUTDOWN_BUDGET < Duration::from_millis(2500));
        let started = Instant::now();
        run_graceful_shutdown_with_budget(&state, &core, Duration::from_millis(250)).await;
        assert!(started.elapsed() < Duration::from_millis(1000));
        assert!(
            !state.is_dirty(),
            "dirty store must be saved before timeout"
        );

        let saved_raw = std::fs::read_to_string(&store_path).expect("saved store");
        assert!(saved_raw.contains("1412"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_bare_tachyon_prints_help_instead_of_daemon() {
        assert!(should_print_help_for_args(&[]));
        assert!(should_print_help_for_args(&["--help".to_string()]));
        assert!(should_print_help_for_args(&["-h".to_string()]));
        assert!(should_print_help_for_args(&["help".to_string()]));
        assert!(!should_print_help_for_args(&["daemon".to_string()]));
        assert!(!should_print_help_for_args(&["engine_status".to_string()]));
    }

    #[test]
    fn test_listen_port_from_store_reads_only_settings_port() {
        assert_eq!(
            listen_port_from_store(r#"{"settings":{"listen_port":8080}}"#),
            Some(8080)
        );
        assert_eq!(
            listen_port_from_store(r#"{"settings":{"listen_port":1681,"other":1}}"#),
            Some(1681)
        );
        // A server-level listen_port must never be mistaken for the panel port.
        assert_eq!(
            listen_port_from_store(
                r#"{"servers":[{"listen_port":8443}],"settings":{"listen_port":1682}}"#
            ),
            Some(1682)
        );
        assert_eq!(
            listen_port_from_store(r#"{"servers":[{"listen_port":8443}]}"#),
            None
        );
        assert_eq!(listen_port_from_store(r#"{"settings":{}}"#), None);
        assert_eq!(listen_port_from_store(r#"{"settings":null}"#), None);
        assert_eq!(
            listen_port_from_store(r#"{"settings":{"listen_port":70000}}"#),
            None
        );
        assert_eq!(
            listen_port_from_store(r#"{"settings":{"listen_port":"8080"}}"#),
            None
        );
        assert_eq!(listen_port_from_store("not json"), None);
        assert_eq!(
            listen_port_from_store(
                "schema: tachyon/v1\nrouter:\n  settings:\n    listen_port: 2680\n"
            ),
            Some(2680)
        );
        assert_eq!(
            listen_port_from_store(
                "schema: tachyon/v1\nlisteners:\n  - id: web\n    port: 8443\nrouter:\n  settings:\n    listen_port: 1689\n"
            ),
            Some(1689)
        );
    }

    #[test]
    fn test_listen_port_from_store_fast_scan_handles_large_yaml_and_fallback() {
        let mut large_yaml = String::with_capacity(1_500_000);
        large_yaml.push_str("schema: tachyon/v1\nlisteners:\n  - id: ebpf-in\n    listen_port: 1602\n    proxy_cidrs:\n");
        for i in 0..40_000u32 {
            let _ = std::fmt::Write::write_fmt(
                &mut large_yaml,
                format_args!("      - 198.51.{}.{}/32\n", (i >> 8) & 0xff, i & 0xff),
            );
        }
        large_yaml.push_str("router:\n  settings:\n    listen_port: 1699 # custom panel port\n");

        let started = std::time::Instant::now();
        assert_eq!(listen_port_from_store(&large_yaml), Some(1699));
        assert!(
            started.elapsed() < std::time::Duration::from_secs(1),
            "fast YAML listen_port scan took {:?}",
            started.elapsed()
        );

        // Flow mapping triggers full YAML fallback safely.
        assert_eq!(
            listen_port_from_store("router:\n  settings: {listen_port: 1691}\n"),
            Some(1691)
        );
        // Invalid values under router.settings.listen_port must return None.
        assert_eq!(
            listen_port_from_store("router:\n  settings:\n    listen_port: \"1692\"\n"),
            None
        );
        assert_eq!(
            listen_port_from_store("router:\n  settings:\n    listen_port: 70000\n"),
            None
        );
    }

    #[test]
    fn test_cleanup_daemon_runtime_markers_preserves_other_pid_owner() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_pid_cleanup_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let pid_path = dir.join("daemon.pid");
        let tok_path = dir.join("ipc.token");

        std::fs::write(&pid_path, "999991\n").expect("write foreign pid");
        std::fs::write(&tok_path, "foreign-token").expect("write foreign token");
        cleanup_daemon_runtime_markers_in_dir(&dir, 12345);
        assert!(pid_path.exists(), "foreign daemon.pid must be preserved");
        assert!(tok_path.exists(), "foreign ipc.token must be preserved");

        std::fs::write(&pid_path, "12345\n").expect("write own pid");
        cleanup_daemon_runtime_markers_in_dir(&dir, 12345);
        assert!(!pid_path.exists(), "own daemon.pid must be removed");
        assert!(!tok_path.exists(), "own ipc.token must be removed");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_cmdline_bytes_is_tachyon_daemon_and_proc_stat_zombie() {
        assert!(cmdline_bytes_is_tachyon_daemon(
            b"/usr/bin/tachyon\0daemon\0"
        ));
        assert!(cmdline_bytes_is_tachyon_daemon(
            b"/opt/bin/tachyon\0serve\0"
        ));
        assert!(cmdline_bytes_is_tachyon_daemon(
            b"tachyon\0--overlay\0/etc/tachyon/ov.json\0--daemon\0"
        ));
        assert!(!cmdline_bytes_is_tachyon_daemon(
            b"/usr/bin/tachyon\0reload\0"
        ));
        assert!(!cmdline_bytes_is_tachyon_daemon(
            b"/usr/bin/tachyon\0stop-shutdown\0"
        ));
        assert!(!cmdline_bytes_is_tachyon_daemon(
            b"/usr/bin/tachyon\0--version\0"
        ));
        assert!(!cmdline_bytes_is_tachyon_daemon(
            b"/bin/sh\0-c\0/usr/bin/tachyon daemon\0"
        ));
        assert!(!cmdline_bytes_is_tachyon_daemon(
            b"/usr/bin/tachyon-core\0run\0-c\0/etc/tachyon-core/config.json\0"
        ));

        assert!(proc_stat_str_is_zombie("421 (tachyon) Z 1 421 421 0 -1"));
        assert!(proc_stat_str_is_zombie(
            "422 (tachyon worker (1)) Z 1 422 422 0 -1"
        ));
        assert!(!proc_stat_str_is_zombie("423 (tachyon) S 1 423 423 0 -1"));
        assert!(!proc_stat_str_is_zombie("malformed"));

        assert!(should_skip_standalone_reload("reload", true));
        assert!(!should_skip_standalone_reload("reload", false));
        assert!(!should_skip_standalone_reload("restart", true));
        assert!(!should_skip_standalone_reload("start", true));
    }

    #[tokio::test]
    async fn test_await_panel_server_or_graceful_shutdown_waits_for_cleanup_and_returns_ok() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_sigterm_cancel_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).expect("create temp dir");
        let store_path = dir.join("store.json");
        let state = AppState::load_or_create(&store_path).expect("load state");
        {
            let mut d = state.data.write().await;
            d.settings.tun_mtu = 1392;
        }
        state
            .dirty
            .store(true, std::sync::atomic::Ordering::Release);
        let core = CoreManager::new(Arc::clone(&state));

        let server_handle = tokio::spawn(async {
            std::future::pending::<()>().await;
            Ok::<(), anyhow::Error>(())
        });
        let server_abort = server_handle.abort_handle();
        let shutting_down = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (shutdown_done_tx, shutdown_done_rx) = tokio::sync::oneshot::channel::<()>();

        let state_sig = Arc::clone(&state);
        let core_sig = Arc::clone(&core);
        let shutting_down_sig = Arc::clone(&shutting_down);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            shutting_down_sig.store(true, std::sync::atomic::Ordering::SeqCst);
            core_sig.mark_shutting_down();
            server_abort.abort();
            tokio::time::sleep(Duration::from_millis(40)).await;
            run_graceful_shutdown_with_budget(&state_sig, &core_sig, DAEMON_SHUTDOWN_BUDGET).await;
            let _ = shutdown_done_tx.send(());
        });

        let res = await_panel_server_or_graceful_shutdown(
            server_handle,
            &shutting_down,
            shutdown_done_rx,
            Duration::from_secs(2),
        )
        .await;
        assert!(
            res.is_ok(),
            "planned SIGTERM server abort must return Ok(()): {res:?}"
        );
        assert!(core.is_shutting_down());
        assert!(
            !state.is_dirty(),
            "main task must wait for graceful shutdown to finish saving dirty store"
        );
        let saved_raw = std::fs::read_to_string(&store_path).expect("saved store");
        assert!(saved_raw.contains("1392"));

        // Unexpected task cancellation without `shutting_down` must still surface an error.
        let rogue_handle = tokio::spawn(async {
            std::future::pending::<()>().await;
            Ok::<(), anyhow::Error>(())
        });
        rogue_handle.abort();
        let not_shutting_down = std::sync::atomic::AtomicBool::new(false);
        let (_tx, rx) = tokio::sync::oneshot::channel::<()>();
        let err = await_panel_server_or_graceful_shutdown(
            rogue_handle,
            &not_shutting_down,
            rx,
            Duration::from_millis(50),
        )
        .await
        .expect_err("unplanned cancellation must return Err");
        assert!(err.to_string().contains("panel server task failed"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn test_unix_daemon_ignores_sighup_signal_stream() {
        let mut sighup = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup())
            .expect("install SIGHUP handler");
        unsafe extern "C" {
            fn raise(sig: i32) -> i32;
        }
        // SIGHUP = 1 on Linux/Unix; raising it must be delivered to the stream without terminating.
        let rc = unsafe { raise(1) };
        assert_eq!(rc, 0);
        let recv = tokio::time::timeout(Duration::from_secs(2), sighup.recv())
            .await
            .expect("SIGHUP must be delivered within timeout");
        assert!(recv.is_some());
    }

    #[cfg(feature = "warp-auto")]
    #[test]
    fn test_parse_warp_scan_cli_args() {
        for flag in ["-h", "--help", "help"] {
            let act = parse_warp_scan_cli_args(&[flag.to_string()]).unwrap();
            assert!(matches!(act, WarpScanCliAction::Help));
        }
        let act_sub_help =
            parse_warp_scan_cli_args(&["scan".to_string(), "--help".to_string()]).unwrap();
        assert!(matches!(act_sub_help, WarpScanCliAction::Help));

        let args_ver = vec!["version".to_string(), "--json".to_string()];
        match parse_warp_scan_cli_args(&args_ver).unwrap() {
            WarpScanCliAction::Version { as_json } => assert!(as_json),
            other => panic!("unexpected action: {other:?}"),
        }

        let args_scan = vec![
            "scan".to_string(),
            "--protocol".to_string(),
            "auto".to_string(),
            "--account".to_string(),
            "/tmp/test_acct.json".to_string(),
            "--limit".to_string(),
            "4".to_string(),
            "--candidates".to_string(),
            "16".to_string(),
            "--target".to_string(),
            "162.159.198.1:443".to_string(),
            "--json".to_string(),
        ];
        match parse_warp_scan_cli_args(&args_scan).unwrap() {
            WarpScanCliAction::Scan {
                opts,
                as_json,
                account_path,
            } => {
                assert!(as_json);
                assert_eq!(opts.protocol, "auto");
                assert_eq!(opts.max_results, 4);
                assert_eq!(opts.max_candidates, 16);
                assert_eq!(opts.custom_targets, vec!["162.159.198.1:443".to_string()]);
                assert_eq!(
                    account_path.as_deref(),
                    Some(std::path::Path::new("/tmp/test_acct.json"))
                );
            }
            other => panic!("unexpected action: {other:?}"),
        }
    }

    #[cfg(feature = "warp-auto")]
    #[test]
    fn test_parse_warp_account_bundle_formats_and_data_dir_cache() {
        let flat = serde_json::json!({
            "private_key": "PRIV_FLAT=",
            "peer_public_key": "PEER_FLAT=",
            "client_id": "ESIz"
        });
        let b1 = parse_warp_account_bundle_json(&flat.to_string()).unwrap();
        assert_eq!(b1.wg_private_key, "PRIV_FLAT=");
        assert_eq!(b1.wg_peer_public_key, "PEER_FLAT=");
        assert_eq!(b1.wg_reserved, vec![0x11, 0x22, 0x33]);

        let dir = std::env::temp_dir().join(format!(
            "tachyon_cli_acct_test_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(dir.join("warp-auto")).unwrap();
        let state_json = serde_json::json!({
            "source_id": "src_warp_auto",
            "probe_wg_account": {
                "wg_private_key": "PRIV_STATE=",
                "wg_peer_public_key": "PEER_STATE=",
                "wg_reserved": [7, 8, 9]
            }
        });
        std::fs::write(
            dir.join("warp-auto/src_warp_auto.json"),
            state_json.to_string(),
        )
        .unwrap();
        let cached = find_cached_warp_account_in_data_dir(&dir).unwrap();
        assert_eq!(cached.wg_private_key, "PRIV_STATE=");
        assert_eq!(cached.wg_reserved, vec![7, 8, 9]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_try_forward_cli_to_addr_posts_internal_cli_exec() {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_cli_ipc_test_{}_{:08x}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let tok_path = dir.join("ipc.token");
        std::fs::write(&tok_path, "secret-ipc-tok").unwrap();

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut req_bytes = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = s.read(&mut chunk).unwrap();
                if n == 0 {
                    break;
                }
                req_bytes.extend_from_slice(&chunk[..n]);
                if let Some(pos) = req_bytes.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&req_bytes[..pos]);
                    let cl: usize = head
                        .lines()
                        .find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse().ok())?
                        })
                        .unwrap_or(0);
                    if req_bytes.len() >= pos + 4 + cl {
                        break;
                    }
                }
            }
            let req = String::from_utf8_lossy(&req_bytes).to_string();
            assert!(
                req.starts_with("POST /api/internal/cli-exec HTTP/1.1\r\n"),
                "{req}"
            );
            assert!(
                req.contains("X-Tachyon-Local-Token: secret-ipc-tok\r\n"),
                "{req}"
            );
            assert!(req.contains(r#"{"args":["engine_status"]}"#), "{req}");
            let body = r#"{"code":0,"stdout":"{\"running\":true,\"pid\":4242}\n","stderr":""}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            s.write_all(resp.as_bytes()).unwrap();
            s.flush().unwrap();
            drop(s);

            // Second request returns 404 -> helper must return None.
            let (mut s2, _) = listener.accept().unwrap();
            let mut buf2 = [0u8; 1024];
            let _ = s2.read(&mut buf2);
            let body2 = r#"{"error":"not found"}"#;
            let resp2 = format!(
                "HTTP/1.1 404 Not Found\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body2}",
                body2.len()
            );
            s2.write_all(resp2.as_bytes()).unwrap();
            s2.flush().unwrap();
            drop(s2);
        });

        let args = vec!["engine_status".to_string()];
        let ok = try_forward_cli_to_addr(&args, addr, &tok_path).expect("200 IPC response");
        assert_eq!(ok.0, 0);
        assert!(ok.1.contains("\"pid\":4242"), "{}", ok.1);
        assert!(ok.2.is_empty());

        let missing = try_forward_cli_to_addr(&args, addr, &tok_path);
        assert!(missing.is_none(), "404 must return None");

        server.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
