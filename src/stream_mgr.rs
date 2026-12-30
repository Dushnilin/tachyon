//! Built-in Full-only management helpers for the embedded `tachyon-stream` BitTorrent engine.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use serde_json::{Value, json};
use tachyon_stream::{StreamEngine, StreamSettings, is_safe_disk_cache_path_with_mounts};
use tokio::net::TcpListener;
use tokio::sync::{Mutex, watch};
use tokio::task::JoinHandle;

use crate::core_mgr::CoreManager;
use crate::store::AppState;

struct RunningStream {
    port: u16,
    dlna_enabled: bool,
    engine: Arc<StreamEngine>,
    stop_tx: watch::Sender<bool>,
    task: JoinHandle<()>,
}

static STREAM_CTRL: OnceLock<Mutex<Option<RunningStream>>> = OnceLock::new();
static STREAM_RUNNING: AtomicBool = AtomicBool::new(false);

fn stream_ctrl() -> &'static Mutex<Option<RunningStream>> {
    STREAM_CTRL.get_or_init(|| Mutex::new(None))
}

/// Fast non-blocking check whether the embedded `tachyon-stream` engine is running.
pub fn is_stream_running() -> bool {
    STREAM_RUNNING.load(Ordering::Acquire)
}

/// Checks in-process stream state and falls back to probing the local stream TCP port
/// so standalone CLI commands (`tachyon doctor`) detect the daemon's embedded streamer.
pub fn is_stream_reachable(port: u16) -> bool {
    if is_stream_running() {
        return true;
    }
    let port = if port == 0 { 8090 } else { port };
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(120)).is_ok()
}

/// Persistent directory where `tachyon-stream` stores metadata and `settings.json`.
pub fn stream_data_dir(state: &AppState) -> PathBuf {
    crate::snapshots::data_dir_for_state(state).join("stream")
}

fn write_file_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn load_persisted_settings(dir: &Path, direct_bypass_fallback: bool) -> StreamSettings {
    let path = dir.join("settings.json");
    if let Ok(raw) = std::fs::read_to_string(path)
        && let Ok(parsed) = crate::store::from_json_str_via_value::<StreamSettings>(&raw)
    {
        return parsed.normalized();
    }
    StreamSettings {
        direct_bypass: direct_bypass_fallback,
        ..StreamSettings::default()
    }
}

fn save_persisted_settings(dir: &Path, settings: &StreamSettings) -> Result<(), String> {
    let bytes = crate::store::to_json_vec_pretty_via_compact(settings)
        .map_err(|e| format!("Failed to serialize tachyon-stream settings: {e}"))?;
    write_file_atomic(&dir.join("settings.json"), &bytes).map_err(|e| {
        format!(
            "Failed to save {}: {e}",
            dir.join("settings.json").display()
        )
    })
}

fn validate_disk_cache_path(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let p = Path::new(trimmed);
    #[cfg(all(target_os = "linux", not(test)))]
    let (mounts, enforce) = (
        std::fs::read_to_string("/proc/mounts").unwrap_or_default(),
        true,
    );
    #[cfg(not(all(target_os = "linux", not(test))))]
    let (mounts, enforce) = (String::new(), false);
    is_safe_disk_cache_path_with_mounts(p, &mounts, enforce)?;
    Ok(trimmed.to_string())
}

fn effective_stream_port(raw: u16) -> u16 {
    if raw == 0 { 8090 } else { raw }
}

#[cfg(target_os = "linux")]
async fn bind_dual_stack_tcp_listener(port: u16) -> Option<TcpListener> {
    use std::os::fd::FromRawFd;

    const AF_INET6: i32 = 10;
    const SOCK_STREAM: i32 = 1;
    const IPPROTO_IPV6: i32 = 41;
    const IPV6_V6ONLY: i32 = 26;
    const F_SETFD: i32 = 2;
    const FD_CLOEXEC: i32 = 1;

    #[cfg(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    ))]
    const SOL_SOCKET: i32 = 0xffff;
    #[cfg(not(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    )))]
    const SOL_SOCKET: i32 = 1;

    #[cfg(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    ))]
    const SO_REUSEADDR: i32 = 0x0004;
    #[cfg(not(any(
        target_arch = "mips",
        target_arch = "mips32r6",
        target_arch = "mips64",
        target_arch = "mips64r6"
    )))]
    const SO_REUSEADDR: i32 = 2;

    #[repr(C)]
    struct SockAddrIn6 {
        sin6_family: u16,
        sin6_port: u16,
        sin6_flowinfo: u32,
        sin6_addr: [u8; 16],
        sin6_scope_id: u32,
    }

    unsafe extern "C" {
        fn socket(domain: i32, ty: i32, protocol: i32) -> i32;
        fn fcntl(fd: i32, cmd: i32, ...) -> i32;
        fn setsockopt(
            sockfd: i32,
            level: i32,
            optname: i32,
            optval: *const core::ffi::c_void,
            optlen: u32,
        ) -> i32;
        fn bind(fd: i32, addr: *const SockAddrIn6, addrlen: u32) -> i32;
        fn listen(fd: i32, backlog: i32) -> i32;
        fn close(fd: i32) -> i32;
    }

    let fd = unsafe { socket(AF_INET6, SOCK_STREAM, 0) };
    if fd < 0 {
        return None;
    }
    let one: i32 = 1;
    let zero: i32 = 0;
    unsafe {
        let _ = fcntl(fd, F_SETFD, FD_CLOEXEC);
        let _ = setsockopt(
            fd,
            SOL_SOCKET,
            SO_REUSEADDR,
            (&raw const one).cast::<core::ffi::c_void>(),
            std::mem::size_of::<i32>() as u32,
        );
        if setsockopt(
            fd,
            IPPROTO_IPV6,
            IPV6_V6ONLY,
            (&raw const zero).cast::<core::ffi::c_void>(),
            std::mem::size_of::<i32>() as u32,
        ) != 0
        {
            close(fd);
            return None;
        }
    }
    let addr = SockAddrIn6 {
        sin6_family: AF_INET6 as u16,
        sin6_port: port.to_be(),
        sin6_flowinfo: 0,
        sin6_addr: [0u8; 16],
        sin6_scope_id: 0,
    };
    let rc = unsafe {
        bind(
            fd,
            &addr as *const SockAddrIn6,
            std::mem::size_of::<SockAddrIn6>() as u32,
        )
    };
    if rc != 0 || unsafe { listen(fd, 128) } != 0 {
        unsafe { close(fd) };
        return None;
    }
    let std_listener = unsafe { std::net::TcpListener::from_raw_fd(fd) };
    if std_listener.set_nonblocking(true).is_err() {
        return None;
    }
    TcpListener::from_std(std_listener).ok()
}

async fn bind_stream_listener(port: u16) -> Result<TcpListener, String> {
    #[cfg(target_os = "linux")]
    if port != 0
        && let Some(listener) = bind_dual_stack_tcp_listener(port).await
    {
        return Ok(listener);
    }
    TcpListener::bind(("0.0.0.0", port))
        .await
        .map_err(|e| format!("Failed to bind tachyon-stream on port {port}: {e}"))
}

async fn start_stream_at(state: &AppState, bind_port: u16, dir: PathBuf) -> Result<(), String> {
    let mut ctrl = stream_ctrl().lock().await;
    if ctrl.is_some() {
        return Ok(());
    }

    let (direct_fallback, proxy_mode) = {
        let d = state.data.read().await;
        (
            d.settings.torrserver_direct_enabled,
            d.settings.proxy_mode.clone(),
        )
    };
    let bypass_mark = if proxy_mode.trim().eq_ignore_ascii_case("tun") {
        tachyon_stream::TUN_BYPASS_FWMARK_U32
    } else {
        tachyon_stream::BYPASS_FWMARK_U32
    };
    tachyon_stream::set_bypass_fwmark(bypass_mark);
    let initial = load_persisted_settings(&dir, direct_fallback);

    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to create stream data dir {}: {e}", dir.display()))?;

    let listener = bind_stream_listener(bind_port).await?;
    let actual_port = listener.local_addr().map(|a| a.port()).unwrap_or(bind_port);

    let dlna_enabled = initial.enable_dlna;
    let engine = StreamEngine::new(actual_port, Some(dir), false, initial);
    let (stop_tx, stop_rx) = watch::channel(false);

    if dlna_enabled {
        tachyon_stream::dlna::spawn_ssdp_responder(actual_port, stop_rx.clone());
    }

    let engine_srv = Arc::clone(&engine);
    let task = tokio::spawn(async move {
        let _ = tachyon_stream::http_api::serve_http(listener, engine_srv, stop_rx).await;
        STREAM_RUNNING.store(false, Ordering::Release);
    });

    *ctrl = Some(RunningStream {
        port: actual_port,
        dlna_enabled,
        engine,
        stop_tx,
        task,
    });
    STREAM_RUNNING.store(true, Ordering::Release);
    Ok(())
}

async fn start_stream_inner(state: &AppState) -> Result<(), String> {
    let port = {
        let d = state.data.read().await;
        effective_stream_port(d.settings.stream_port)
    };
    let dir = stream_data_dir(state);
    start_stream_at(state, port, dir).await
}

async fn stop_stream_inner() {
    let running = {
        let mut ctrl = stream_ctrl().lock().await;
        let prev = ctrl.take();
        STREAM_RUNNING.store(false, Ordering::Release);
        prev
    };
    if let Some(mut handle) = running {
        let _ = handle.stop_tx.send(true);
        handle.engine.shutdown();
        if tokio::time::timeout(Duration::from_millis(2500), &mut handle.task)
            .await
            .is_err()
        {
            handle.task.abort();
            let _ = handle.task.await;
        }
        tokio::task::yield_now().await;
        STREAM_RUNNING.store(false, Ordering::Release);
    }
}

/// Spawn the built-in `tachyon-stream` engine on daemon startup if `stream_enabled` is true.
pub fn spawn_autostart_if_enabled(state: Arc<AppState>) {
    tokio::spawn(async move {
        let enabled = {
            let d = state.data.read().await;
            d.settings.stream_enabled
        };
        if enabled && let Err(e) = start_stream_inner(&state).await {
            eprintln!("[tachyon-stream] autostart skipped: {e}");
        }
    });
}

/// Immediately align the embedded `tachyon-stream` runtime with `stream_enabled`.
pub async fn sync_stream_enabled_state(state: &Arc<AppState>, enabled: bool) {
    if enabled && !is_stream_running() {
        if let Err(e) = start_stream_inner(state).await {
            eprintln!("[tachyon-stream] start failed after settings update: {e}");
        }
    } else if !enabled && is_stream_running() {
        stop_stream_inner().await;
    }
}

fn validate_stream_action(action: &str) -> Result<&'static str, String> {
    match action.trim().to_ascii_lowercase().as_str() {
        "start" => Ok("start"),
        "stop" => Ok("stop"),
        "restart" => Ok("restart"),
        other => Err(format!(
            "Unsupported stream action '{other}'. Expected start, stop, or restart."
        )),
    }
}

/// Inspect live status and current configuration of the built-in `tachyon-stream` service.
pub async fn get_stream_status(state: &AppState) -> Value {
    let (enabled, configured_port, direct_fallback) = {
        let d = state.data.read().await;
        (
            d.settings.stream_enabled,
            effective_stream_port(d.settings.stream_port),
            d.settings.torrserver_direct_enabled,
        )
    };

    let running_snapshot = {
        let ctrl = stream_ctrl().lock().await;
        ctrl.as_ref().map(|r| (r.port, Arc::clone(&r.engine)))
    };

    if let Some((live_port, engine)) = running_snapshot {
        let torrents = engine.list_torrents().await;
        let settings = engine.get_settings().await;
        let active_torrents = torrents.len();
        let active_peers: usize = torrents.iter().map(|t| t.active_peers).sum();
        let cached_bytes: u64 = torrents.iter().map(|t| t.cached_bytes as u64).sum();
        json!({
            "available": true,
            "builtin": true,
            "installed": true,
            "enabled": enabled,
            "running": true,
            "port": live_port,
            "version": tachyon_stream::VERSION,
            "active_torrents": active_torrents,
            "active_peers": active_peers,
            "cached_bytes": cached_bytes,
            "direct_bypass": settings.direct_bypass,
            "settings": settings,
        })
    } else {
        let dir = stream_data_dir(state);
        let settings = load_persisted_settings(&dir, direct_fallback);
        json!({
            "available": true,
            "builtin": true,
            "installed": true,
            "enabled": enabled,
            "running": false,
            "port": configured_port,
            "version": tachyon_stream::VERSION,
            "active_torrents": 0,
            "active_peers": 0,
            "cached_bytes": 0,
            "direct_bypass": settings.direct_bypass,
            "settings": settings,
        })
    }
}

/// Return current settings of the built-in `tachyon-stream` service.
pub async fn get_stream_settings(state: &AppState) -> Value {
    get_stream_status(state).await
}

async fn set_stream_enabled_flag(state: &Arc<AppState>, enabled: bool) -> Result<(), String> {
    let mut candidate = state.data.read().await.clone();
    if candidate.settings.stream_enabled == enabled {
        return Ok(());
    }
    candidate.settings.stream_enabled = enabled;
    crate::api::commit_and_sync(state, candidate)
        .await
        .map(|_| ())
        .map_err(|e| format!("Failed to persist stream_enabled state: {e}"))
}

/// Control the built-in `tachyon-stream` engine (`start`, `stop`, `restart`).
pub async fn run_stream_service_action(
    state: &Arc<AppState>,
    action: &str,
) -> Result<Value, String> {
    let verb = validate_stream_action(action)?;
    match verb {
        "start" => {
            start_stream_inner(state).await?;
            set_stream_enabled_flag(state, true).await?;
        }
        "stop" => {
            stop_stream_inner().await;
            set_stream_enabled_flag(state, false).await?;
        }
        "restart" => {
            stop_stream_inner().await;
            start_stream_inner(state).await?;
            set_stream_enabled_flag(state, true).await?;
        }
        _ => unreachable!(),
    }

    let mut status = get_stream_status(state).await;
    if let Some(obj) = status.as_object_mut() {
        obj.insert("ok".to_string(), Value::Bool(true));
        obj.insert("action".to_string(), Value::String(verb.to_string()));
    }
    Ok(status)
}

fn parse_bool_field(val: &Value) -> Option<bool> {
    match val {
        Value::Bool(b) => Some(*b),
        Value::Number(n) => n.as_u64().map(|v| v != 0),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Some(true),
            "0" | "false" | "no" | "off" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

fn parse_usize_field(val: &Value) -> Option<usize> {
    match val {
        Value::Number(n) => n.as_u64().map(|v| v as usize),
        Value::String(s) => s.trim().parse::<usize>().ok(),
        _ => None,
    }
}

fn parse_port_field(val: &Value) -> Result<u16, String> {
    let parsed = match val {
        Value::Number(n) => n.as_u64().and_then(|v| u16::try_from(v).ok()),
        Value::String(s) => {
            let trimmed = s.trim();
            if trimmed.is_empty() {
                Some(8090)
            } else {
                trimmed.parse::<u16>().ok()
            }
        }
        _ => None,
    };
    match parsed {
        Some(p) if p >= 1 => Ok(p),
        _ => Err("Invalid port: expected an integer in range 1..=65535.".to_string()),
    }
}

/// Update and apply settings for the built-in `tachyon-stream` engine.
pub async fn save_stream_settings(
    state: &Arc<AppState>,
    core: &Arc<CoreManager>,
    body: &Value,
) -> Result<Value, String> {
    let is_reset = body
        .get("reset")
        .and_then(parse_bool_field)
        .unwrap_or(false);

    let (old_port, old_direct) = {
        let d = state.data.read().await;
        (
            effective_stream_port(d.settings.stream_port),
            d.settings.torrserver_direct_enabled,
        )
    };
    let dir = stream_data_dir(state);
    let running_info = {
        let ctrl = stream_ctrl().lock().await;
        ctrl.as_ref()
            .map(|r| (r.port, r.dlna_enabled, Arc::clone(&r.engine)))
    };

    let (mut next_settings, mut next_port) = if is_reset {
        (StreamSettings::default(), 8090u16)
    } else {
        let cur = if let Some((_, _, ref eng)) = running_info {
            eng.get_settings().await
        } else {
            load_persisted_settings(&dir, old_direct)
        };
        let src = body.get("settings").unwrap_or(body);
        let mut next = cur.clone();

        if let Some(v) = src.get("cache_size_mb").and_then(parse_usize_field) {
            next.cache_size_mb = v;
        }
        if let Some(v) = src.get("readahead_pieces").and_then(parse_usize_field) {
            next.readahead_pieces = v;
        }
        if let Some(v) = src.get("connections_limit").and_then(parse_usize_field) {
            next.connections_limit = v;
        }
        if let Some(v) = src.get("max_total_peers").and_then(parse_usize_field) {
            next.max_total_peers = v;
        }
        if let Some(v) = src
            .get("disconnect_timeout_secs")
            .and_then(parse_usize_field)
        {
            next.disconnect_timeout_secs = v;
        }
        if let Some(v) = src.get("enable_dht").and_then(parse_bool_field) {
            next.enable_dht = v;
        }
        if let Some(v) = src.get("enable_dlna").and_then(parse_bool_field) {
            next.enable_dlna = v;
        }
        if let Some(v) = src.get("disk_cache_path").and_then(Value::as_str) {
            next.disk_cache_path = v.trim().to_string();
        }
        if let Some(v) = body
            .get("direct_bypass")
            .or_else(|| src.get("direct_bypass"))
            .and_then(parse_bool_field)
        {
            next.direct_bypass = v;
        }
        if let Some(v) = src.get("username").and_then(Value::as_str) {
            next.username = v.trim().to_string();
        }
        if let Some(v) = src.get("password").and_then(Value::as_str) {
            next.password = v.to_string();
        }
        if let Some(v) = src.get("responsive_mode").and_then(parse_bool_field) {
            next.responsive_mode = v;
        }
        if let Some(v) = src.get("disable_utp").and_then(parse_bool_field) {
            next.disable_utp = v;
        }
        if let Some(v) = src.get("read_only_db").and_then(parse_bool_field) {
            next.read_only_db = v;
        }
        if let Some(v) = src.get("proxy_url").and_then(Value::as_str) {
            next.proxy_url = v.trim().to_string();
        }

        let target_port = if let Some(pv) = body.get("port").or_else(|| src.get("port")) {
            parse_port_field(pv)?
        } else {
            old_port
        };
        (next.normalized(), target_port)
    };

    if next_port == 0 {
        next_port = 8090;
    }

    // Validate disk cache path on stopped/reset too so flash paths fail loudly before saving.
    next_settings.disk_cache_path = validate_disk_cache_path(&next_settings.disk_cache_path)?;

    if let Some((_, _, ref engine)) = running_info {
        next_settings = engine
            .update_settings(next_settings.clone())
            .await
            .map_err(|e| format!("{e}"))?;
    } else {
        save_persisted_settings(&dir, &next_settings)?;
    }

    let next_direct = next_settings.direct_bypass;
    let store_changed = next_port != old_port || next_direct != old_direct;
    let direct_changed = next_direct != old_direct;
    if store_changed {
        let mut candidate = state.data.read().await.clone();
        candidate.settings.stream_port = next_port;
        candidate.settings.torrserver_direct_enabled = next_direct;
        if next_direct && !candidate.settings.torrserver_ports.contains(&next_port) {
            candidate.settings.torrserver_ports.push(next_port);
        }
        crate::api::commit_and_sync(state, candidate)
            .await
            .map_err(|e| format!("Failed to save stream settings to store: {e}"))?;
        if direct_changed {
            let _ = core.apply_or_reload().await;
        }
    }

    if let Some((live_port, live_dlna, _)) = running_info
        && (live_port != next_port || live_dlna != next_settings.enable_dlna)
    {
        stop_stream_inner().await;
        start_stream_inner(state).await?;
    }

    let mut status = get_stream_status(state).await;
    if let Some(obj) = status.as_object_mut() {
        obj.insert("ok".to_string(), Value::Bool(true));
        if is_reset {
            obj.insert("reset".to_string(), Value::Bool(true));
        }
    }
    Ok(status)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;

    static TEST_GUARD: OnceLock<Mutex<()>> = OnceLock::new();

    fn test_guard() -> &'static Mutex<()> {
        TEST_GUARD.get_or_init(|| Mutex::new(()))
    }

    #[test]
    fn test_validate_stream_action_allowlist() {
        assert_eq!(validate_stream_action("Start").unwrap(), "start");
        assert_eq!(validate_stream_action("stop").unwrap(), "stop");
        assert_eq!(validate_stream_action("restart").unwrap(), "restart");
        assert!(validate_stream_action("install").is_err());
        assert!(validate_stream_action("restart; rm -rf /").is_err());
    }

    #[test]
    fn test_persisted_settings_roundtrip_and_clamp() {
        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("tachyon-stream-cfg-test-{uniq}"));
        let custom = StreamSettings {
            cache_size_mb: 128,
            readahead_pieces: 16,
            connections_limit: 32,
            max_total_peers: 96,
            enable_dht: false,
            enable_dlna: true,
            disk_cache_path: String::new(),
            disconnect_timeout_secs: 60,
            direct_bypass: true,
            username: "admin".to_string(),
            password: "secret".to_string(),
            ..StreamSettings::default()
        };
        save_persisted_settings(&dir, &custom).expect("save settings");
        let loaded = load_persisted_settings(&dir, false);
        assert_eq!(loaded.cache_size_mb, 128);
        assert_eq!(loaded.readahead_pieces, 16);
        assert_eq!(loaded.connections_limit, 32);
        assert_eq!(loaded.max_total_peers, 96);
        assert!(!loaded.enable_dht);
        assert!(loaded.enable_dlna);
        assert!(loaded.direct_bypass);
        assert_eq!(loaded.username, "admin");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn test_builtin_stream_start_echo_status_and_stop() {
        let _lock = test_guard().lock().await;
        stop_stream_inner().await;

        let uniq = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let tmp_dir = std::env::temp_dir().join(format!("tachyon-stream-srv-test-{uniq}"));
        std::fs::create_dir_all(&tmp_dir).expect("mkdir");
        let store_path = tmp_dir.join("tachyon.json");
        let state = AppState::load_or_create(&store_path).expect("state");
        let stream_dir = stream_data_dir(&state);

        start_stream_at(&state, 0, stream_dir)
            .await
            .expect("start builtin stream");

        let status = get_stream_status(&state).await;
        assert_eq!(status["builtin"], true);
        assert_eq!(status["installed"], true);
        assert_eq!(status["running"], true);
        let live_port = status["port"].as_u64().expect("live port") as u16;
        assert!(live_port > 0);

        let mut sock = tokio::time::timeout(
            Duration::from_secs(2),
            TcpStream::connect(("127.0.0.1", live_port)),
        )
        .await
        .expect("connect timeout")
        .expect("connect");
        let req = format!(
            "GET /echo HTTP/1.1\r\nHost: 127.0.0.1:{live_port}\r\nConnection: close\r\n\r\n"
        );
        sock.write_all(req.as_bytes()).await.expect("write");
        let mut raw = Vec::new();
        tokio::time::timeout(Duration::from_secs(2), sock.read_to_end(&mut raw))
            .await
            .expect("read timeout")
            .expect("read");
        let resp_text = String::from_utf8_lossy(&raw);
        assert!(resp_text.contains("200 OK"));
        assert!(resp_text.contains("MatriX.152"));
        assert!(resp_text.contains("tachyon-stream"));

        stop_stream_inner().await;
        let stopped = get_stream_status(&state).await;
        assert_eq!(stopped["running"], false);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
