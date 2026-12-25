use super::*;

pub(crate) fn read_log_tail(path: &Path, max_bytes: u64) -> String {
    use std::io::{Read as _, Seek as _, SeekFrom};

    let Ok(meta) = std::fs::metadata(path) else {
        return String::new();
    };
    if !meta.is_file() || meta.len() == 0 {
        return String::new();
    }
    let Ok(mut file) = std::fs::File::open(path) else {
        return String::new();
    };
    let start = meta.len().saturating_sub(max_bytes);
    if start > 0 && file.seek(SeekFrom::Start(start)).is_err() {
        return String::new();
    }
    let mut buf = Vec::new();
    if file.take(max_bytes).read_to_end(&mut buf).is_err() {
        return String::new();
    }
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    // The first line is usually cut mid-way when starting from an offset.
    if start > 0
        && let Some(pos) = text.find('\n')
    {
        text.drain(..=pos);
    }
    text
}

pub(crate) fn core_log_file_path(state: &Arc<AppState>) -> PathBuf {
    if cfg!(all(target_os = "linux", not(test))) {
        PathBuf::from("/tmp/tachyon-core/tachyon-core.log")
    } else {
        state
            .path
            .parent()
            .unwrap_or_else(|| Path::new("data"))
            .join("logs/tachyon-core.log")
    }
}

pub(crate) fn panel_log_file_path() -> PathBuf {
    crate::store::runtime_state_dir().join("daemon.log")
}

pub(super) const UI_LOG_TAIL_BYTES: u64 = 96 * 1024;

/// Logs are plain files and syslog, not live core state: they must stay
/// readable while tachyon-core is stopped, crashing or still starting.
pub(super) fn build_ui_logs_text(
    state: &Arc<AppState>,
    core_running: bool,
    core_pid: Option<u32>,
    core_version: &str,
    recent_logs: &[String],
    core_only: bool,
) -> String {
    let mut out = String::new();
    let core_state = if core_running {
        match core_pid {
            Some(pid) => format!("running (pid {pid}, v{core_version})"),
            None => format!("running (v{core_version})"),
        }
    } else {
        "not running".to_string()
    };

    if core_only {
        out.push_str(&format!("=== tachyon-core: {core_state} ===\n"));
    } else {
        out.push_str(&format!(
            "=== Tachyon logs ===\ntachyon-core: {core_state}\n"
        ));
    }

    let core_log_path = core_log_file_path(state);
    let core_log = read_log_tail(&core_log_path, UI_LOG_TAIL_BYTES);
    if !core_log.trim().is_empty() {
        out.push_str(&format!("\n--- {} ---\n", core_log_path.display()));
        out.push_str(core_log.trim_end());
        out.push('\n');
    }

    if core_only {
        if core_log.trim().is_empty() {
            if !recent_logs.is_empty() {
                out.push_str("\n--- recent tachyon-core output ---\n");
                out.push_str(&recent_logs.join("\n"));
                out.push('\n');
            } else {
                out.push_str("\nNo tachyon-core log entries yet.\n");
            }
        }
        return out;
    }

    let panel_log_path = panel_log_file_path();
    let panel_log = read_log_tail(&panel_log_path, UI_LOG_TAIL_BYTES);
    if !panel_log.trim().is_empty() {
        out.push_str(&format!("\n--- {} ---\n", panel_log_path.display()));
        out.push_str(panel_log.trim_end());
        out.push('\n');
    }

    if !recent_logs.is_empty() {
        out.push_str("\n--- recent tachyon-core output ---\n");
        out.push_str(&recent_logs.join("\n"));
        out.push('\n');
    }

    out
}

/// `logread` is part of the router image but is absent on dev hosts; call it
/// through a short timeout so a hung syslog never blocks the UI.
pub(crate) async fn read_syslog_tachyon_lines() -> String {
    let bin = if Path::new("/sbin/logread").exists() {
        "/sbin/logread"
    } else if Path::new("/usr/sbin/logread").exists() {
        "/usr/sbin/logread"
    } else {
        return String::new();
    };
    let args = ["-e", "tachyon", "-l", "500"];
    match tokio::time::timeout(
        Duration::from_secs(2),
        Command::new(bin).args(args).output(),
    )
    .await
    {
        Ok(Ok(out)) if out.status.success() => String::from_utf8_lossy(&out.stdout).into_owned(),
        _ => String::new(),
    }
}
