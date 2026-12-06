//! Optional external WARP endpoint scanner binary detection, semver validation, and accelerator.

use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tokio::process::Command;

use crate::core_mgr::WarpAccountBundle;
use crate::crypto_gen::{redact_string, write_bytes_with_mode_if_changed};
use crate::store::OutboundSource;

use super::policy::normalize_code_list;
use super::probe::{TempDirGuard, run_cancellable_cmd};
use super::types::*;

static SCANNER_VERSION_CACHE: OnceLock<StdMutex<Option<(String, u64, String)>>> = OnceLock::new();

pub fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64)> {
    let clean = raw
        .trim()
        .trim_start_matches(['v', 'V'])
        .split(['-', '+', ' '])
        .next()?
        .trim();
    if clean.is_empty() {
        return None;
    }
    let mut parts = clean.split('.');
    let major: u64 = parts.next()?.parse().ok()?;
    let minor: u64 = parts.next().unwrap_or("0").parse().ok()?;
    let patch: u64 = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

pub fn is_compatible_scanner_version(ver: &str) -> bool {
    parse_semver_tuple(ver).is_some_and(|v| v >= MIN_COMPATIBLE_SCANNER_VERSION)
}

#[cfg_attr(not(unix), allow(clippy::needless_bool))]
pub(super) fn is_regular_executable_file(p: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(p) else {
        return false;
    };
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        meta.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        true
    }
}

pub fn detect_scanner_binary() -> Option<String> {
    if let Ok(env_bin) = std::env::var("TACHYON_WARP_SCANNER_BIN") {
        let trimmed = env_bin.trim();
        let p = Path::new(trimmed);
        if !trimmed.is_empty() && p.is_absolute() && is_regular_executable_file(p) {
            return Some(trimmed.to_string());
        }
    }
    let bin_dir = &crate::platform::paths().bin_dir;
    let candidates = [
        "/usr/bin/tachyon-warp-scanner".to_string(),
        "/usr/bin/warpscout".to_string(),
        bin_dir
            .join("tachyon-warp-scanner")
            .to_string_lossy()
            .into_owned(),
        bin_dir.join("warpscout").to_string_lossy().into_owned(),
    ];
    candidates
        .into_iter()
        .find(|c| is_regular_executable_file(Path::new(c)))
}

/// Sanitize warpscout stderr by stripping temp acct file paths, redacting secrets,
/// and collapsing multi-line progress noise.
pub(super) fn sanitize_warpscout_stderr(raw: &str) -> String {
    let mut cleaned_lines: Vec<String> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("Using cached WARP account from ") {
            continue;
        }
        let mut s = trimmed.to_string();
        while let Some(idx) = s.find("tachyon_ws_accel_") {
            let prefix_start = s[..idx]
                .char_indices()
                .rfind(|&(_, c)| c.is_whitespace())
                .map(|(i, c)| i + c.len_utf8())
                .unwrap_or(0);
            let suffix_end = s[idx..]
                .find(|c: char| c.is_whitespace())
                .map(|off| idx + off)
                .unwrap_or(s.len());
            s.replace_range(prefix_start..suffix_end, "<temp_account>");
        }
        cleaned_lines.push(s);
    }
    let msg = if let Some(last) = cleaned_lines.last() {
        if cleaned_lines.len() > 1 {
            cleaned_lines[cleaned_lines.len().saturating_sub(2)..].join(": ")
        } else {
            last.clone()
        }
    } else {
        raw.trim().to_string()
    };
    let redacted = redact_string(&msg);
    let single: String = redacted
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(220)
        .collect();
    single.trim().to_string()
}

fn scanner_bin_stamp(bin: &str) -> u64 {
    let Ok(meta) = std::fs::symlink_metadata(bin) else {
        return 0;
    };
    let len = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    mtime ^ (len.rotate_left(16))
}

pub(super) fn cached_scanner_version(bin: &str) -> String {
    if bin.trim().is_empty() {
        return String::new();
    }
    let stamp = scanner_bin_stamp(bin);
    if let Ok(guard) = SCANNER_VERSION_CACHE
        .get_or_init(|| StdMutex::new(None))
        .lock()
        && let Some((ref cached_bin, cached_stamp, ref cached_ver)) = *guard
        && cached_bin == bin
        && cached_stamp == stamp
    {
        return cached_ver.clone();
    }
    String::new()
}

pub async fn detect_scanner_version() -> String {
    let Some(bin) = detect_scanner_binary() else {
        return String::new();
    };
    let stamp = scanner_bin_stamp(&bin);
    let mut cmd = Command::new(&bin);
    cmd.arg("version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    let Ok(Ok(out)) = tokio::time::timeout(Duration::from_secs(2), cmd.output()).await else {
        return String::new();
    };
    if !out.status.success() {
        return String::new();
    }
    let raw = String::from_utf8_lossy(&out.stdout);
    let ver = raw
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .trim_start_matches(['v', 'V'])
        .to_string();
    if let Ok(mut guard) = SCANNER_VERSION_CACHE
        .get_or_init(|| StdMutex::new(None))
        .lock()
    {
        *guard = Some((bin, stamp, ver.clone()));
    }
    ver
}

pub fn parse_warpscout_scan_json(
    raw: &str,
    proto: &str,
    sni: &str,
) -> Result<Vec<CandidateEndpoint>, String> {
    let val = serde_json::from_str::<Value>(raw)
        .map_err(|e| format!("invalid warpscout JSON output: {e}"))?;
    if let Some(schema_ver) = val
        .get("schema_version")
        .or_else(|| val.get("version"))
        .and_then(Value::as_u64)
        && schema_ver > 1
    {
        return Err(format!(
            "unsupported warpscout JSON schema version {schema_ver}"
        ));
    }
    let Some(arr) = val.get("working").and_then(Value::as_array) else {
        return Err("warpscout JSON missing 'working' array".to_string());
    };
    let mut out = Vec::new();
    for item in arr {
        if item.get("torn").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let ep = item
            .get("endpoint")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let ip = item.get("ip").and_then(Value::as_str).unwrap_or("").trim();
        let port = item
            .get("port")
            .and_then(Value::as_u64)
            .and_then(|p| u16::try_from(p).ok())
            .unwrap_or(2408);
        if ep.is_empty() || ip.is_empty() {
            continue;
        }
        out.push(CandidateEndpoint {
            protocol: proto.to_string(),
            endpoint: ep.to_string(),
            host: ip.to_string(),
            port,
            sni: sni.to_string(),
        });
    }
    Ok(out)
}

pub(super) fn build_warpscout_account_json(bundle: &WarpAccountBundle, is_mq: bool) -> Value {
    const MQ_PLACEHOLDER_PRIV: &str = "AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=";
    const MQ_PLACEHOLDER_PEER: &str = "bmXOC+F1FxEMF9dyiK2H5/1SUtzH0JuVo51h2wPfgyo=";
    let use_mq_placeholders = is_mq && bundle.wg_private_key.is_empty();
    let (top_id, top_tok, top_priv, top_peer, top_v4, top_v6) = if use_mq_placeholders {
        (
            "masque-only",
            "masque-only",
            MQ_PLACEHOLDER_PRIV,
            MQ_PLACEHOLDER_PEER,
            "172.16.0.2",
            "2606:4700:110::2",
        )
    } else {
        (
            bundle.wg_device_id.as_str(),
            bundle.wg_access_token.as_str(),
            bundle.wg_private_key.as_str(),
            bundle.wg_peer_public_key.as_str(),
            bundle.wg_ipv4.split('/').next().unwrap_or("172.16.0.2"),
            bundle.wg_ipv6.split('/').next().unwrap_or(""),
        )
    };
    let peer_pem = if bundle.masque_peer_public_key.is_empty() {
        String::new()
    } else if bundle.masque_peer_public_key.contains("-----BEGIN") {
        bundle.masque_peer_public_key.clone()
    } else {
        format!(
            "-----BEGIN PUBLIC KEY-----\n{}\n-----END PUBLIC KEY-----\n",
            bundle.masque_peer_public_key
        )
    };
    json!({
        "id": top_id,
        "token": top_tok,
        "private_key": top_priv,
        "peer_public_key": top_peer,
        "ipv4": top_v4,
        "ipv6": top_v6,
        "masque": {
            "id": bundle.masque_device_id,
            "token": bundle.masque_access_token,
            "private_key": bundle.masque_private_key,
            "peer_public_key": peer_pem,
            "ipv4": bundle.masque_ipv4.split('/').next().unwrap_or("172.16.0.2"),
            "ipv6": bundle.masque_ipv6.split('/').next().unwrap_or(""),
        }
    })
}

pub(super) fn build_warpscout_scan_args(
    acct_path: &Path,
    proto: &str,
    sni: &str,
    i1: &str,
    src: &OutboundSource,
) -> Vec<String> {
    let is_mq = proto == "masque" || proto == "masque-h2";
    let mut args = vec![
        "scan".to_string(),
        "-a".to_string(),
        acct_path.to_string_lossy().into_owned(),
        "-p".to_string(),
        proto.to_string(),
        "-n".to_string(),
        "1".to_string(),
        "-jt".to_string(),
        "4".to_string(),
        "-no-report".to_string(),
        "-json".to_string(),
    ];
    if is_mq {
        args.push("-masque-sni".to_string());
        args.push(sni.to_string());
    } else {
        if proto == "awg31" && !i1.trim().is_empty() {
            args.push("-i1".to_string());
            args.push(i1.trim().to_string());
        }
        if !src.warp_auto_include_colos.is_empty() {
            args.push("-node".to_string());
            args.push(normalize_code_list(&src.warp_auto_include_colos).join(","));
        }
        if !src.warp_auto_exclude_colos.is_empty() {
            args.push("-exclude-node".to_string());
            args.push(normalize_code_list(&src.warp_auto_exclude_colos).join(","));
        }
    }
    // Exit country is verified by Tachyon after dialing each candidate.
    args
}

pub(super) async fn run_warpscout_accelerator(
    scanner_bin: &str,
    src: &OutboundSource,
    bundle: &WarpAccountBundle,
    ctrl: Option<&Arc<ScanControl>>,
    deadline: Instant,
) -> anyhow::Result<Vec<CandidateEndpoint>> {
    let protocols: Vec<&'static str> = match WarpAutoProtocol::parse(&src.warp_auto_protocol) {
        WarpAutoProtocol::Auto => {
            let mut list = Vec::new();
            if !bundle.wg_private_key.trim().is_empty() {
                list.push("awg31");
            }
            if !bundle.masque_private_key.trim().is_empty() {
                list.push("masque");
                list.push("masque-h2");
            }
            if list.is_empty() {
                list.extend(["awg31", "masque", "masque-h2"]);
            }
            list
        }
        other => vec![other.as_str()],
    };
    let sni = if src.warp_auto_sni.trim().is_empty() {
        DEFAULT_MASQUE_SNI.to_string()
    } else {
        super::policy::validate_masque_sni(&src.warp_auto_sni)
            .map_err(|e| anyhow::anyhow!("{e}"))?
    };
    let i1 = if src.warp_auto_awg_i1.trim().is_empty() {
        DEFAULT_AWG_I1
    } else {
        src.warp_auto_awg_i1.trim()
    };

    let mut combined = Vec::new();
    let mut last_err: Option<anyhow::Error> = None;
    for proto in protocols {
        if ctrl.is_some_and(|c| c.is_cancelled()) || Instant::now() >= deadline {
            break;
        }
        let is_mq = proto == "masque" || proto == "masque-h2";
        if is_mq && bundle.masque_private_key.is_empty() {
            last_err = Some(anyhow::anyhow!(
                "MASQUE account missing for warpscout accelerator"
            ));
            continue;
        }
        if !is_mq && bundle.wg_private_key.is_empty() {
            last_err = Some(anyhow::anyhow!(
                "WG account missing for warpscout accelerator"
            ));
            continue;
        }
        let td = create_private_temp_dir("tachyon_ws_accel")?;
        let _guard = TempDirGuard { path: td.clone() };
        let acct_path = td.join("acct.json");
        let acct_json = build_warpscout_account_json(bundle, is_mq);
        write_bytes_with_mode_if_changed(&acct_path, acct_json.to_string().as_bytes(), 0o600)?;

        let args = build_warpscout_scan_args(&acct_path, proto, &sni, i1, src);

        let mut cmd = Command::new(scanner_bin);
        cmd.args(&args).env("TMPDIR", &td);
        let out = match run_cancellable_cmd(cmd, Duration::from_secs(35), ctrl, deadline).await {
            Ok(o) => o,
            Err(r) => {
                last_err = Some(anyhow::anyhow!("warpscout terminated: {r}"));
                continue;
            }
        };
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let detail = sanitize_warpscout_stderr(&stderr);
            last_err = Some(anyhow::anyhow!(
                "warpscout exited with {}: {}",
                out.status,
                detail
            ));
            continue;
        }
        let stdout = String::from_utf8_lossy(&out.stdout);
        match parse_warpscout_scan_json(&stdout, proto, &sni) {
            Ok(hits) => combined.extend(hits),
            Err(e) => last_err = Some(anyhow::anyhow!("{e}")),
        }
    }
    if combined.is_empty()
        && let Some(err) = last_err
    {
        return Err(err);
    }
    Ok(combined)
}
