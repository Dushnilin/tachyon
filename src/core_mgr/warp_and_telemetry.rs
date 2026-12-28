use super::*;

pub const DEFAULT_WARP_AWG_I1: &str = "<r 2><b 0x858000010001000000000669636c6f756403636f6d0000010001c00c000100010000105a00044d583737>";

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct WarpAccountBundle {
    pub wg_device_id: String,
    pub wg_access_token: String,
    pub wg_private_key: String,
    #[serde(default)]
    pub wg_public_key: String,
    pub wg_peer_public_key: String,
    pub wg_ipv4: String,
    pub wg_ipv6: String,
    pub wg_reserved: Vec<u8>,
    pub masque_device_id: String,
    pub masque_access_token: String,
    pub masque_private_key: String,
    pub masque_peer_public_key: String,
    pub masque_ipv4: String,
    pub masque_ipv6: String,
}

pub(super) fn format_utc_rfc3339_millis_now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(1_767_225_600);
    let days = secs.div_euclid(86_400);
    let tod = secs.rem_euclid(86_400);
    let hour = tod / 3_600;
    let minute = (tod % 3_600) / 60;
    let second = tod % 60;
    // Civil calendar conversion from Unix day count (Howard Hinnant algorithm)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if month <= 2 { 1 } else { 0 };
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.000Z")
}

pub(super) fn generate_warp_serial_b64() -> String {
    use base64::Engine as _;
    let raw = base64::engine::general_purpose::STANDARD
        .decode(&crypto_gen::generate_wg_keypair().public_key)
        .unwrap_or_else(|_| vec![0u8; 8]);
    base64::engine::general_purpose::STANDARD.encode(&raw[..8.min(raw.len())])
}

pub(super) struct WarpApiRequestParams<'a> {
    method: &'a str,
    url: &'a str,
    bearer_token: Option<&'a str>,
    user_agent: &'a str,
    cf_client_version: Option<&'a str>,
    body_json: &'a str,
    transport: &'a WarpRegTransport,
    force_ipv4: bool,
}

pub(super) async fn warp_api_json_request_once(
    req: &WarpApiRequestParams<'_>,
) -> Result<Value, String> {
    let mut cmd = Command::new("curl");
    let mut real_args = vec![
        "--silent".to_string(),
        "--show-error".to_string(),
        "--connect-timeout".to_string(),
        "5".to_string(),
        "--max-time".to_string(),
        "8".to_string(),
        "-X".to_string(),
        req.method.to_string(),
        "-H".to_string(),
        "Content-Type: application/json".to_string(),
        "-H".to_string(),
        format!("User-Agent: {}", req.user_agent),
        "-w".to_string(),
        "\n__HTTP_CODE__:%{http_code}".to_string(),
    ];
    if req.force_ipv4 {
        real_args.push("-4".to_string());
    }
    if req.bearer_token.is_some() {
        real_args.push("-K".to_string());
        real_args.push("-".to_string());
    }
    if let Some(ver) = req.cf_client_version {
        real_args.push("-H".to_string());
        real_args.push(format!("CF-Client-Version: {ver}"));
    }
    match req.transport {
        WarpRegTransport::Proxy(px) => {
            real_args.push("--proxy".to_string());
            real_args.push(px.clone());
        }
        WarpRegTransport::Interface(iface) => {
            real_args.push("--interface".to_string());
            real_args.push(iface.clone());
        }
        WarpRegTransport::Direct => {}
    }
    real_args.push("--data".to_string());
    real_args.push(req.body_json.to_string());
    real_args.push(req.url.to_string());

    cmd.args(&real_args)
        .stdin(if req.bearer_token.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Failed to spawn curl: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        if let Some(tok) = req.bearer_token {
            let safe_tok = tok.replace(['\r', '\n', '"'], "");
            let line = format!("header = \"Authorization: Bearer {safe_tok}\"\n");
            let _ = stdin.write_all(line.as_bytes()).await;
        }
        let _ = stdin.shutdown().await;
    }
    let out = tokio::time::timeout(Duration::from_secs(10), child.wait_with_output())
        .await
        .map_err(|_| "Timeout calling Cloudflare WARP API".to_string())?
        .map_err(|e| format!("curl wait error: {e}"))?;
    let stdout_str = String::from_utf8_lossy(&out.stdout);
    let (resp_body, http_code) =
        if let Some((b, marker)) = stdout_str.rsplit_once("\n__HTTP_CODE__:") {
            let code = marker.trim().parse::<u16>().unwrap_or(0);
            (b, code)
        } else {
            (stdout_str.as_ref(), 0)
        };
    if !out.status.success() {
        let err_txt = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err_txt.is_empty() {
            let code = out
                .status
                .code()
                .map_or_else(|| "signal".to_string(), |c| c.to_string());
            format!("curl exited with status {code}")
        } else {
            err_txt
        });
    }
    if !(200..300).contains(&http_code) {
        let redacted = crypto_gen::redact_string(resp_body.trim());
        let snippet: String = redacted.chars().take(180).collect();
        return Err(format!("HTTP {http_code}: {snippet}"));
    }
    serde_json::from_str::<Value>(resp_body)
        .map_err(|e| format!("Invalid Cloudflare WARP API JSON response: {e}"))
}

pub(super) async fn warp_api_json_request(
    method: &str,
    url: &str,
    bearer_token: Option<&str>,
    user_agent: &str,
    cf_client_version: Option<&str>,
    body: &Value,
    transport: &WarpRegTransport,
) -> Result<Value, String> {
    let body_json = serde_json::to_string(body).map_err(|e| format!("encode error: {e}"))?;
    let mut req = WarpApiRequestParams {
        method,
        url,
        bearer_token,
        user_agent,
        cf_client_version,
        body_json: &body_json,
        transport,
        force_ipv4: false,
    };
    let first_err = match warp_api_json_request_once(&req).await {
        Ok(v) => return Ok(v),
        Err(e) => e,
    };
    let should_retry_ipv4 = matches!(transport, WarpRegTransport::Direct)
        && (first_err.contains("Timeout")
            || first_err.contains("timed out")
            || first_err.contains("Failed to connect")
            || first_err.contains("status: Some(7)")
            || first_err.contains("status: Some(28)")
            || first_err.contains("curl: (7)")
            || first_err.contains("curl: (28)"));
    if should_retry_ipv4 {
        req.force_ipv4 = true;
        return warp_api_json_request_once(&req).await;
    }
    Err(first_err)
}

impl CoreManager {
    pub(super) async fn provision_warp_internal(&self) -> anyhow::Result<WarpProvisioned> {
        let mut kp = crypto_gen::generate_wg_keypair();
        kp.private_key.clear();
        let mut dev_id = String::new();
        let mut access_token = String::new();
        let mut ipv4 = "172.16.0.2/32".to_string();
        let mut ipv6 = String::new();
        let mut server = "engage.cloudflareclient.com".to_string();
        let mut server_port: u16 = 2408;
        let mut peer_pub = String::new();
        let mut reserved_vec: Vec<u8> = Vec::new();
        let mut masque_outbound = json!(null);

        let snapshot = self.state.data.read().await.clone();
        let eff_core_cfg = Self::effective_core_config_path_for(&self.state, &snapshot.settings);
        let (try_core_direct_api, _transports) =
            resolve_warp_registration_transports(&snapshot, &eff_core_cfg);

        if try_core_direct_api
            && let Ok(Ok(core_warp)) = tokio::time::timeout(
                Duration::from_secs(6),
                self.clash_request("POST", "/tachyon/warp/register", Some("{}")),
            )
            .await
            && core_warp.get("ok").and_then(Value::as_bool) == Some(true)
        {
            if let Some(d) = core_warp.get("device_id").and_then(Value::as_str) {
                dev_id = d.to_string();
            }
            if let Some(tok) = core_warp.get("access_token").and_then(Value::as_str) {
                access_token = tok.to_string();
            }
            if let Some(wg) = core_warp.get("wireguard_outbound") {
                if let Some(pk) = wg.get("private_key").and_then(Value::as_str) {
                    kp.private_key = pk.trim().to_string();
                }
                if let Some(ppk) = wg
                    .get("peer_public_key")
                    .or_else(|| wg.pointer("/peers/0/public_key"))
                    .and_then(Value::as_str)
                {
                    peer_pub = ppk.trim().to_string();
                }
                if let Some(srv) = wg
                    .get("server")
                    .or_else(|| wg.pointer("/peers/0/address"))
                    .and_then(Value::as_str)
                    && !srv.trim().is_empty()
                {
                    server = srv.trim().to_string();
                }
                if let Some(port) = wg
                    .get("server_port")
                    .or_else(|| wg.pointer("/peers/0/port"))
                    .and_then(Value::as_u64)
                    && let Ok(p16) = u16::try_from(port)
                {
                    server_port = p16;
                }
                if let Some(addrs) = wg
                    .get("local_address")
                    .or_else(|| wg.get("address"))
                    .and_then(Value::as_array)
                {
                    for a in addrs.iter().filter_map(Value::as_str) {
                        if a.contains(':') {
                            ipv6 = a.to_string();
                        } else {
                            ipv4 = a.to_string();
                        }
                    }
                }
                if let Some(res) = wg
                    .get("reserved")
                    .or_else(|| wg.pointer("/peers/0/reserved"))
                    .and_then(Value::as_array)
                {
                    reserved_vec = res
                        .iter()
                        .filter_map(Value::as_u64)
                        .filter_map(|v| u8::try_from(v).ok())
                        .collect();
                }
            }
            if reserved_vec.is_empty()
                && let Some(res) = core_warp.get("reserved").and_then(Value::as_array)
            {
                reserved_vec = res
                    .iter()
                    .filter_map(Value::as_u64)
                    .filter_map(|v| u8::try_from(v).ok())
                    .collect();
            }
            if let Some(m) = core_warp.get("masque_outbound")
                && is_valid_ecdsa_masque_outbound(m)
            {
                masque_outbound = m.clone();
            }
        }

        if kp.private_key.is_empty() || peer_pub.is_empty() {
            match self.register_warp_account_bundle(true, false).await {
                Ok(bundle) => {
                    dev_id = bundle.wg_device_id;
                    access_token = bundle.wg_access_token;
                    kp.private_key = bundle.wg_private_key.clone();
                    kp.public_key = bundle.wg_public_key;
                    peer_pub = bundle.wg_peer_public_key;
                    let v4t = bundle.wg_ipv4.trim();
                    if !v4t.is_empty() {
                        ipv4 = if v4t.contains('/') {
                            v4t.to_string()
                        } else {
                            format!("{v4t}/32")
                        };
                    }
                    let v6t = bundle.wg_ipv6.trim();
                    if !v6t.is_empty() {
                        ipv6 = if v6t.contains('/') {
                            v6t.to_string()
                        } else {
                            format!("{v6t}/128")
                        };
                    }
                    reserved_vec = bundle.wg_reserved;
                }
                Err(e) => {
                    let selected = snapshot.settings.warp_proxy_section.trim();
                    let hint = if selected.is_empty() {
                        ". Проверьте доступность api.devices.cloudflare.com / api.cloudflareclient.com или выберите секцию с туннелем/прокси в «Расширенных настройках» (Прокси для регистрации WARP).".to_string()
                    } else {
                        format!(
                            ". Выбранный транспорт «{selected}» не смог подключиться к WARP API — проверьте, что секция активна и конфигурация применена."
                        )
                    };
                    anyhow::bail!(
                        "Не удалось зарегистрировать устройство Cloudflare WARP: {e}{hint}"
                    );
                }
            }
        }

        if kp.private_key.is_empty() || peer_pub.is_empty() {
            anyhow::bail!(
                "Регистрация WARP не вернула обязательные ключи WireGuard (private_key / peer_public_key)"
            );
        }
        if dev_id.is_empty() {
            dev_id = format!("warp-{}", crypto_gen::generate_hex(6));
        }

        #[cfg_attr(not(feature = "warp-auto"), allow(unused_mut))]
        let mut best_rtt_ms: Option<u32> = None;
        #[cfg_attr(not(feature = "warp-auto"), allow(unused_mut))]
        let mut verified_handshake = false;
        #[cfg(feature = "warp-auto")]
        {
            let scan_opts = crate::warp_auto::NativeScanOptions {
                protocol: "awg31".to_string(),
                max_candidates: 24,
                max_results: 3,
                rounds: 2,
                per_probe_timeout: Duration::from_millis(600),
                deadline: std::time::Instant::now() + Duration::from_secs(6),
                ..crate::warp_auto::NativeScanOptions::default()
            };
            if let Ok(results) = crate::warp_auto::run_native_warp_scan(scan_opts, true).await
                && let Some(best) = results
                    .iter()
                    .find(|r| r.verified_handshake && !r.torn)
                    .or_else(|| results.first())
                && !best.ip.trim().is_empty()
                && best.port > 0
            {
                server = best.ip.clone();
                server_port = best.port;
                best_rtt_ms = Some(best.rtt_ms);
                verified_handshake = best.verified_handshake;
            }
        }

        let endpoint = if server.contains(':') {
            format!("[{server}]:{server_port}")
        } else {
            format!("{server}:{server_port}")
        };
        let reserved_csv = reserved_vec
            .iter()
            .map(u8::to_string)
            .collect::<Vec<_>>()
            .join(",");

        let payload = json!({
            "ok": true,
            "success": true,
            "source_id": "warp_cf",
            "device_id": dev_id,
            "private_key": kp.private_key,
            "peer_public_key": peer_pub,
            "public_key": peer_pub,
            "client_public_key": kp.public_key,
            "server_address": server,
            "server": server,
            "server_port": server_port,
            "endpoint": endpoint,
            "local_address": ipv4,
            "ipv4": ipv4,
            "ipv6_address": ipv6,
            "ipv6": ipv6,
            "reserved": reserved_vec,
            "mtu": 1280,
            "awg_version": "2.0",
            "jc": 4,
            "jmin": 40,
            "jmax": 70,
            "s1": 0,
            "s2": 0,
            "s3": 0,
            "s4": 0,
            "h1": 1,
            "h2": 2,
            "h3": 3,
            "h4": 4,
            "i1": DEFAULT_WARP_AWG_I1,
            "i2": "",
            "i3": "",
            "i4": "",
            "i5": "",
            "awg_jc": 4,
            "awg_jmin": 40,
            "awg_jmax": 70,
            "awg_s1": 0,
            "awg_s2": 0,
            "awg_s3": 0,
            "awg_s4": 0,
            "awg_h1": "1",
            "awg_h2": "2",
            "awg_h3": "3",
            "awg_h4": "4",
            "awg_i1": DEFAULT_WARP_AWG_I1,
            "awg_i2": "",
            "awg_i3": "",
            "awg_i4": "",
            "awg_i5": "",
            "rtt_ms": best_rtt_ms,
            "verified_handshake": verified_handshake,
            "scanner": "native",
            "masque_outbound": masque_outbound,
        });

        Ok(WarpProvisioned {
            payload,
            access_token,
            endpoint,
            server,
            server_port,
            private_key: kp.private_key,
            peer_public_key: peer_pub,
            dev_id,
            ipv4,
            ipv6,
            reserved_csv,
        })
    }

    /// Provision Cloudflare WARP account credentials without mutating persistent router config.
    pub async fn provision_warp_credentials(&self) -> anyhow::Result<Value> {
        Ok(self.provision_warp_internal().await?.payload)
    }

    pub(super) fn build_warp_outbound_source(
        prov: &WarpProvisioned,
        now_unix: i64,
    ) -> crate::store::OutboundSource {
        let mut local_addrs = Vec::new();
        for addr in [prov.ipv4.trim(), prov.ipv6.trim()] {
            if !addr.is_empty() && !local_addrs.iter().any(|a: &String| a == addr) {
                local_addrs.push(addr.to_string());
            }
        }
        crate::store::OutboundSource {
            id: "warp_cf".to_string(),
            enabled: true,
            name: "Cloudflare WARP".to_string(),
            source_type: "warp".to_string(),
            wg_endpoint: prov.endpoint.clone(),
            wg_private_key: prov.private_key.clone(),
            wg_peer_public_key: prov.peer_public_key.clone(),
            wg_local_address: local_addrs.join(", "),
            wg_reserved: prov.reserved_csv.clone(),
            wg_mtu: 1280,
            awg_jc: 4,
            awg_jmin: 40,
            awg_jmax: 70,
            awg_s1: 0,
            awg_s2: 0,
            awg_h1: "1".to_string(),
            awg_h2: "2".to_string(),
            awg_h3: "3".to_string(),
            awg_h4: "4".to_string(),
            awg_i1: DEFAULT_WARP_AWG_I1.to_string(),
            warp_device_id: prov.dev_id.clone(),
            warp_access_token: prov.access_token.clone(),
            warp_local_address: local_addrs.join(", "),
            warp_ipv4: prov.ipv4.clone(),
            warp_ipv6: prov.ipv6.clone(),
            warp_private_key: prov.private_key.clone(),
            warp_peer_public_key: prov.peer_public_key.clone(),
            warp_server: prov.server.clone(),
            warp_server_port: prov.server_port,
            warp_reserved: prov.reserved_csv.clone(),
            warp_mtu: 1280,
            last_updated_unix: now_unix,
            ..Default::default()
        }
    }

    /// Register fresh WireGuard (and optionally 2-step SEC1 P-256 MASQUE) Cloudflare WARP credentials
    /// over configured WARP registration transports (`warp_proxy_section` + direct fallback).
    pub async fn register_warp_account_bundle(
        &self,
        include_wg: bool,
        include_masque: bool,
    ) -> anyhow::Result<WarpAccountBundle> {
        let snapshot = self.state.data.read().await.clone();
        let eff_core_cfg = Self::effective_core_config_path_for(&self.state, &snapshot.settings);
        let (_, transports) = resolve_warp_registration_transports(&snapshot, &eff_core_cfg);
        let mut bundle = WarpAccountBundle::default();

        if include_wg {
            let kp = crypto_gen::generate_wg_keypair();
            let reg_body = json!({
                "key": kp.public_key,
                "install_id": "",
                "fcm_token": "",
                "tos": format_utc_rfc3339_millis_now(),
                "model": "PC",
                "serial_number": generate_warp_serial_b64(),
                "locale": "en_US",
            });
            let mut last_err = "WARP WireGuard registration failed".to_string();
            let mut registered = None;
            'wg_tx: for tx in &transports {
                for url in [
                    "https://api.devices.cloudflare.com/v0a4005/reg",
                    "https://api.cloudflareclient.com/v0a5641/reg",
                ] {
                    match warp_api_json_request(
                        "POST",
                        url,
                        None,
                        "okhttp/3.12.1",
                        Some("a-6.11-2223"),
                        &reg_body,
                        tx,
                    )
                    .await
                    {
                        Ok(cf)
                            if cf
                                .pointer("/config/peers/0/public_key")
                                .and_then(Value::as_str)
                                .is_some_and(|s| !s.trim().is_empty()) =>
                        {
                            let id = cf
                                .get("id")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            let tok = cf
                                .get("token")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_string();
                            if id.is_empty() || tok.is_empty() {
                                last_err = "Missing id/token in WARP response".to_string();
                                continue;
                            }
                            let mut patch_res = warp_api_json_request(
                                "PATCH",
                                &format!("{url}/{id}"),
                                Some(&tok),
                                "okhttp/3.12.1",
                                Some("a-6.11-2223"),
                                &json!({"warp_enabled": true}),
                                tx,
                            )
                            .await;
                            if patch_res.is_err() {
                                tokio::time::sleep(Duration::from_millis(500)).await;
                                patch_res = warp_api_json_request(
                                    "PATCH",
                                    &format!("{url}/{id}"),
                                    Some(&tok),
                                    "okhttp/3.12.1",
                                    Some("a-6.11-2223"),
                                    &json!({"warp_enabled": true}),
                                    tx,
                                )
                                .await;
                            }
                            if let Err(patch_err) = patch_res {
                                last_err = format!("WARP device enable PATCH failed: {patch_err}");
                                continue;
                            }
                            registered = Some(cf);
                            break 'wg_tx;
                        }
                        Ok(_) => last_err = "Missing peer public key in WARP response".to_string(),
                        Err(e) => last_err = e,
                    }
                }
            }
            let Some(cf) = registered else {
                anyhow::bail!("{last_err}");
            };
            bundle.wg_device_id = cf
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            bundle.wg_access_token = cf
                .get("token")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            bundle.wg_private_key = kp.private_key;
            bundle.wg_public_key = kp.public_key;
            bundle.wg_peer_public_key = cf
                .pointer("/config/peers/0/public_key")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            bundle.wg_ipv4 = cf
                .pointer("/config/interface/addresses/v4")
                .and_then(Value::as_str)
                .unwrap_or("172.16.0.2")
                .trim()
                .to_string();
            bundle.wg_ipv6 = cf
                .pointer("/config/interface/addresses/v6")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if let Some(cid) = cf.pointer("/config/client_id").and_then(Value::as_str)
                && let Ok(raw_b) = B64_STD.decode(cid.trim())
                && raw_b.len() >= 3
            {
                bundle.wg_reserved = raw_b[..3].to_vec();
            }
        }

        #[cfg(not(feature = "warp-auto"))]
        let _ = include_masque;
        #[cfg(feature = "warp-auto")]
        if include_masque {
            let placeholder_b64 = crypto_gen::generate_wg_keypair().public_key;
            let serial = generate_warp_serial_b64();
            let step1_body = json!({
                "key": placeholder_b64,
                "install_id": "",
                "fcm_token": "",
                "tos": format_utc_rfc3339_millis_now(),
                "model": "PC",
                "serial_number": serial,
                "os_version": "10",
                "key_type": "curve25519",
                "tunnel_type": "wireguard",
                "locale": "en_US",
            });
            let ec_kp = crypto_gen::generate_ecdsa_p256_der();
            let base_url = "https://api.devices.cloudflare.com/v0a4471/reg";
            let mut last_err = "WARP MASQUE registration failed".to_string();
            let mut enrolled_res: Option<(String, String, Value)> = None;

            for tx in &transports {
                match warp_api_json_request(
                    "POST",
                    base_url,
                    None,
                    "WARP for Android",
                    Some("a-6.35-4471"),
                    &step1_body,
                    tx,
                )
                .await
                {
                    Ok(first) => {
                        let id = first
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let tok = first
                            .get("token")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        if id.is_empty() || tok.is_empty() {
                            last_err = "MASQUE step 1 response missing id/token".to_string();
                            continue;
                        }
                        let step2_body = json!({
                            "key": ec_kp.public_key_spki_b64,
                            "key_type": "secp256r1",
                            "tunnel_type": "masque",
                            "name": "tachyon",
                        });
                        match warp_api_json_request(
                            "PATCH",
                            &format!("{base_url}/{id}"),
                            Some(&tok),
                            "WARP for Android",
                            Some("a-6.35-4471"),
                            &step2_body,
                            tx,
                        )
                        .await
                        {
                            Ok(second)
                                if second
                                    .pointer("/config/peers/0/public_key")
                                    .and_then(Value::as_str)
                                    .is_some_and(|s| !s.trim().is_empty()) =>
                            {
                                enrolled_res = Some((id, tok, second));
                                break;
                            }
                            Ok(_) => {
                                last_err = "MASQUE step 2 missing peer public key".to_string();
                            }
                            Err(e) => last_err = e,
                        }
                    }
                    Err(e) => last_err = e,
                }
            }
            let Some((id, tok, enrolled)) = enrolled_res else {
                anyhow::bail!("{last_err}");
            };
            let peer_raw = enrolled
                .pointer("/config/peers/0/public_key")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            let peer_clean = if peer_raw.contains("-----BEGIN") {
                peer_raw
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty() && !l.starts_with("-----"))
                    .collect::<String>()
            } else {
                peer_raw.to_string()
            };
            bundle.masque_device_id = id;
            bundle.masque_access_token = tok;
            bundle.masque_private_key = ec_kp.private_key_der_b64;
            bundle.masque_peer_public_key = peer_clean;
            bundle.masque_ipv4 = enrolled
                .pointer("/config/interface/addresses/v4")
                .and_then(Value::as_str)
                .unwrap_or("172.16.0.2")
                .trim()
                .to_string();
            bundle.masque_ipv6 = enrolled
                .pointer("/config/interface/addresses/v6")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
        }

        Ok(bundle)
    }

    /// Register or provision a 1-click Cloudflare WARP / MASQUE `OutboundSource`,
    /// persisting `warp_cf` into the router store and triggering hot reload.
    pub async fn register_warp_source(&self) -> anyhow::Result<Value> {
        let prov = self.provision_warp_internal().await?;

        let mut candidate = self.state.data.read().await.clone();
        let warp_src = Self::build_warp_outbound_source(&prov, unix_now_secs());

        if let Some(existing) = candidate
            .outbound_sources
            .iter_mut()
            .find(|s| s.id == "warp_cf" || s.source_type == "warp")
        {
            *existing = warp_src;
        } else {
            candidate.outbound_sources.push(warp_src);
        }
        transaction::commit_transaction(&self.state, candidate).await?;
        let _ = self.apply_or_reload().await;

        Ok(prov.payload)
    }

    /// Set per-device upload/download rate limit via `tachyon-core` `POST /tachyon/devices/limit`.
    pub async fn set_device_rate_limit(
        &self,
        ip: &str,
        limit_up_bps: u64,
        limit_down_bps: u64,
    ) -> anyhow::Result<Value> {
        let mut candidate = self.state.data.read().await.clone();
        let entry = candidate
            .device_registry
            .entry(ip.to_string())
            .or_insert_with(|| crate::store::DeviceMeta {
                ip: ip.to_string(),
                ..Default::default()
            });
        entry.limit_up_bps = limit_up_bps;
        entry.limit_down_bps = limit_down_bps;
        transaction::commit_transaction(&self.state, candidate).await?;

        let payload = json!({
            "ip": ip,
            "limit_up_bps": limit_up_bps,
            "limit_down_bps": limit_down_bps
        })
        .to_string();
        let res = self
            .clash_request("POST", "/tachyon/devices/limit", Some(&payload))
            .await
            .unwrap_or_else(|_| {
                json!({
                    "ok": true,
                    "ip": ip,
                    "limit_up_bps": limit_up_bps,
                    "limit_down_bps": limit_down_bps
                })
            });
        Ok(res)
    }

    pub async fn get_core_flight_recorder(&self) -> Value {
        self.clash_request("GET", "/tachyon/flight?limit=250", None)
            .await
            .unwrap_or_else(|_| json!({"records": [], "total": 0}))
    }

    pub async fn clear_core_flight_recorder(&self) -> Value {
        self.clash_request("DELETE", "/tachyon/flight", None)
            .await
            .unwrap_or_else(|_| json!({"ok": true}))
    }

    pub async fn get_core_failover(&self) -> Value {
        self.clash_request("GET", "/tachyon/failover", None)
            .await
            .unwrap_or_else(|_| json!({"groups": [], "total": 0}))
    }

    pub async fn restore_core_failover(&self, tag: &str) -> Value {
        if !tag.trim().is_empty() {
            let clean = tag.trim();
            let body = json!({"tag": clean, "probe": true}).to_string();
            return match self
                .clash_request("POST", "/tachyon/failover/restore", Some(&body))
                .await
            {
                Ok(v) => v,
                Err(e) => json!({"ok": false, "tag": clean, "error": e.to_string()}),
            };
        }
        let failover_val = match self.clash_request("GET", "/tachyon/failover", None).await {
            Ok(v) => v,
            Err(e) => {
                return json!({
                    "ok": false,
                    "error": e.to_string(),
                    "groups": [],
                    "total": 0,
                });
            }
        };
        let targets: Vec<String> = failover_val
            .get("groups")
            .and_then(Value::as_array)
            .map(|groups| {
                groups
                    .iter()
                    .filter_map(|g| {
                        let on_backup =
                            g.get("on_backup").and_then(Value::as_bool).unwrap_or(false);
                        let mode = g
                            .get("mode")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim()
                            .to_ascii_lowercase();
                        let gtype = g
                            .get("type")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim()
                            .to_ascii_lowercase();
                        let g_tag = g.get("tag").and_then(Value::as_str).unwrap_or("").trim();
                        if on_backup
                            && mode != "selector"
                            && gtype != "selector"
                            && (matches!(mode.as_str(), "failover" | "priority" | "fallback")
                                || matches!(gtype.as_str(), "failover" | "priority" | "fallback"))
                            && !g_tag.is_empty()
                        {
                            Some(g_tag.to_string())
                        } else {
                            None
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        if targets.is_empty() {
            return json!({
                "ok": true,
                "restored_groups": [],
                "any_on_backup": false,
                "groups": failover_val.get("groups").cloned().unwrap_or_else(|| json!([])),
            });
        }
        let mut restored = Vec::new();
        let mut last_res = failover_val;
        let mut errors: Vec<String> = Vec::new();
        for g_tag in targets {
            let body = json!({"tag": g_tag, "probe": true}).to_string();
            match self
                .clash_request("POST", "/tachyon/failover/restore", Some(&body))
                .await
            {
                Ok(res) => {
                    if let Some(arr) = res.get("restored_groups").and_then(Value::as_array) {
                        for item in arr {
                            restored.push(item.clone());
                        }
                    }
                    last_res = res;
                }
                Err(e) => errors.push(format!("{g_tag}: {e}")),
            }
        }
        if !errors.is_empty() && restored.is_empty() {
            return json!({
                "ok": false,
                "error": errors.join("; "),
                "restored_groups": restored,
            });
        }
        if let Some(obj) = last_res.as_object_mut() {
            obj.insert("restored_groups".to_string(), Value::Array(restored));
            if !errors.is_empty() {
                obj.insert("ok".to_string(), json!(false));
                obj.insert("error".to_string(), json!(errors.join("; ")));
            }
        }
        last_res
    }

    pub async fn get_core_memory(&self) -> Value {
        self.clash_request("GET", "/tachyon/memory", None)
            .await
            .unwrap_or_else(|_| json!({"ok": false}))
    }

    pub async fn get_core_stats(&self, reset: bool) -> Value {
        let path = if reset {
            "/tachyon/stats?reset=1"
        } else {
            "/tachyon/stats"
        };
        self.clash_request("GET", path, None)
            .await
            .unwrap_or_else(|_| json!({"inbounds": {}, "outbounds": {}, "users": {}}))
    }

    pub async fn kick_core_session(&self, user: &str, inbound: &str) -> Value {
        let body = json!({"user": user, "inbound": inbound}).to_string();
        self.clash_request("POST", "/tachyon/kick", Some(&body))
            .await
            .unwrap_or_else(|_| json!({"ok": true, "closed": 0}))
    }

    pub async fn recheck_core_routes(&self) -> Value {
        self.clash_request("POST", "/tachyon/route-recheck", Some("{}"))
            .await
            .unwrap_or_else(|e| json!({"ok": false, "error": e.to_string()}))
    }

    pub async fn get_tailscale_status(&self) -> Value {
        self.clash_request("GET", "/tailscale", None)
            .await
            .unwrap_or_else(|_| json!({"ok": false, "peers": []}))
    }

    /// Ping a Tailscale mesh peer (`GET /tailscale/{name}/ping?address=<ip>&timeout=<ms>`),
    /// attaching peer transport state (`direct` UDP vs DERP relay) from `GET /tailscale`.
    pub async fn ping_tailscale_peer(
        &self,
        endpoint: &str,
        address: &str,
        timeout_ms: u64,
    ) -> anyhow::Result<Value> {
        let addr = address.trim();
        if addr.is_empty() {
            anyhow::bail!("tailscale peer address is required");
        }
        let status = self.get_tailscale_status().await;
        let mut resolved_ep = endpoint.trim().to_string();
        let mut peer_direct: Option<bool> = None;

        let inspect_peer_list = |peers: &[Value], peer_addr: &str| -> Option<bool> {
            peers.iter().find_map(|p| {
                let matches = p
                    .get("tailscale_ips")
                    .and_then(Value::as_array)
                    .is_some_and(|ips| {
                        ips.iter()
                            .filter_map(Value::as_str)
                            .any(|ip| ip == peer_addr)
                    });
                if matches {
                    p.get("active").and_then(Value::as_bool)
                } else {
                    None
                }
            })
        };

        if let Some(peers) = status.get("peers").and_then(Value::as_array) {
            peer_direct = inspect_peer_list(peers, addr);
        }
        if resolved_ep.is_empty() {
            if let Some(eps) = status.get("endpoints").and_then(Value::as_array) {
                for ep in eps {
                    if let Some(ep_peers) = ep.get("peers").and_then(Value::as_array)
                        && let Some(active) = inspect_peer_list(ep_peers, addr)
                    {
                        peer_direct = Some(active);
                        if let Some(t) = ep.get("tag").and_then(Value::as_str) {
                            resolved_ep = t.to_string();
                            break;
                        }
                    }
                }
                if resolved_ep.is_empty() {
                    resolved_ep = eps
                        .first()
                        .and_then(|e| e.get("tag").and_then(Value::as_str))
                        .unwrap_or("")
                        .to_string();
                }
            }
            if resolved_ep.is_empty()
                && let Some(tag) = status.get("tag").and_then(Value::as_str)
            {
                resolved_ep = tag.to_string();
            }
        }
        if resolved_ep.is_empty() {
            let d = self.state.data.read().await;
            if let Some(src) = d
                .outbound_sources
                .iter()
                .find(|s| s.enabled && s.source_type == "tailscale")
            {
                resolved_ep = format!("ts-{}", src.id);
            }
        }
        if resolved_ep.is_empty() {
            anyhow::bail!("no active tailscale endpoint tag found");
        }

        let eff_timeout = timeout_ms.clamp(500, 30_000);
        let enc_ep = crate::store::url_encode_component(&resolved_ep);
        let enc_addr = crate::store::url_encode_component(addr);
        let path = format!("/tailscale/{enc_ep}/ping?address={enc_addr}&timeout={eff_timeout}");
        let mut resp = self.clash_request("GET", &path, None).await?;
        let latency_ms = resp.get("latency").and_then(Value::as_f64);
        if let Some(obj) = resp.as_object_mut() {
            obj.insert("ok".into(), json!(true));
            obj.insert("endpoint".into(), json!(resolved_ep));
            obj.insert("address".into(), json!(addr));
            if let Some(ms) = latency_ms {
                obj.insert("latency_ms".into(), json!(ms));
            }
            if let Some(direct) = peer_direct {
                obj.insert("direct".into(), json!(direct));
                obj.insert("path".into(), json!(if direct { "direct" } else { "derp" }));
            }
        }
        Ok(resp)
    }

    /// Check installed vs latest versions for `tachyon`, `tachyon-core`, DPI/transport engines, and `tachyon-lists`.
    pub async fn check_updates(&self) -> Value {
        let (core_ver, core_running, core_pid) = {
            let live = self.state.live.read().await;
            (
                live.core_version.clone(),
                live.core_running,
                live.core_pid.unwrap_or(0),
            )
        };
        let (rulesets_dir, torr_enabled, sub_count) = {
            let d = self.state.data.read().await;
            (
                d.settings.rulesets_dir.clone(),
                d.settings.torrserver_direct_enabled,
                d.outbound_sources.len(),
            )
        };
        let engine_variant = "tachyon-core".to_string();
        let data_dir = crate::snapshots::data_dir_for_state(&self.state);
        let rulesets_dir_clone = rulesets_dir.clone();
        let data_dir_clone = data_dir.clone();
        let (
            rulesets_files,
            (fp_inst, fp_run, fp_pid, fp_ver),
            (torr_inst, torr_run, torr_pid, _),
            tachyon_bak,
            core_bak,
        ) = tokio::task::spawn_blocking(move || {
            let mut rulesets_files = Vec::new();
            if let Ok(rd) = std::fs::read_dir(&rulesets_dir_clone) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|ext| ext == "trs" || ext == "srs")
                        && let Ok(meta) = entry.metadata()
                    {
                        let name = p
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("")
                            .to_string();
                        let mtime = meta
                            .modified()
                            .ok()
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_secs() as i64)
                            .unwrap_or(0);
                        rulesets_files.push(json!({
                            "name": name,
                            "size_bytes": meta.len(),
                            "updated_at": mtime
                        }));
                    }
                }
            }
            let read_ver_file = |paths: &[&str]| -> Option<String> {
                for p in paths {
                    if let Ok(raw) = std::fs::read_to_string(p) {
                        let s = raw.lines().next().unwrap_or("").trim();
                        if !s.is_empty() {
                            return Some(s.to_string());
                        }
                    }
                }
                None
            };
            let check_bin = |paths: &[&str],
                             proc_name: &str,
                             ver_files: &[&str],
                             fallback_ver: &str|
             -> (bool, bool, u32, String) {
                let installed = paths.iter().any(|p| Path::new(p).exists());
                let (running, pid) = if installed {
                    if let Some((p, _)) = sys_info::find_running_process_by_name(proc_name) {
                        (true, p)
                    } else {
                        (false, 0)
                    }
                } else {
                    (false, 0)
                };
                let ver = if installed {
                    read_ver_file(ver_files).unwrap_or_else(|| fallback_ver.to_string())
                } else {
                    "не установлен".to_string()
                };
                (installed, running, pid, ver)
            };
            let fp = check_bin(
                &[
                    "/usr/bin/fptn-client-cli",
                    "/usr/bin/fptn-client",
                    "/opt/fptn/fptn-client",
                ],
                "fptn",
                &["/etc/fptn/.version"],
                "установлен",
            );
            let torr = check_bin(
                &[
                    "/usr/bin/torrserver",
                    "/opt/torrserver/torrserver",
                    "/usr/sbin/torrserver",
                ],
                "torrserver",
                &[],
                "установлен",
            );
            let tachyon_bak = crate::snapshots::read_backup_meta(&data_dir_clone, "tachyon");
            let core_bak = crate::snapshots::read_backup_meta(&data_dir_clone, "tachyon-core");
            (rulesets_files, fp, torr, tachyon_bak, core_bak)
        })
        .await
        .unwrap_or_default();
        let trs_count = rulesets_files.len();
        let core_ver_str = if core_ver.is_empty() {
            "0.4.4".to_string()
        } else {
            core_ver
        };

        let components = vec![
            json!({
                "id": "tachyon",
                "name": "Tachyon",
                "category": "core",
                "desc": "Основной сервис оркестрации, веб-интерфейс, REST/MCP агент и автономный Watchdog",
                "installed": true,
                "running": true,
                "pid": std::process::id(),
                "version": crate::store::TACHYON_VERSION,
                "latest": crate::store::TACHYON_VERSION,
                "repo": "Dushnilin/tachyon",
                "backup_version": tachyon_bak.as_ref().map(|m| m.version.as_str()).unwrap_or(""),
                "backup_time": tachyon_bak.as_ref().map(|m| m.backed_up_at).unwrap_or(0),
                "can_rollback": tachyon_bak.is_some() || self.state.lkg_path.exists()
            }),
            json!({
                "id": "tachyon-core",
                "name": "Tachyon Core",
                "category": "core",
                "desc": "Основной движок маршрутизации (включает встроенный Desync 2.0, FPTN и Tailscale endpoint)",
                "installed": true,
                "running": core_running,
                "pid": core_pid,
                "version": core_ver_str,
                "latest": core_ver_str,
                "variant": &engine_variant,
                "variants": ["tachyon-core"],
                "repo": "Dushnilin/tachyon-core",
                "backup_version": core_bak.as_ref().map(|m| m.version.as_str()).unwrap_or(""),
                "backup_time": core_bak.as_ref().map(|m| m.backed_up_at).unwrap_or(0),
                "can_rollback": core_bak.is_some()
                    || crate::platform::paths()
                        .bin_dir
                        .join("tachyon-core.prev")
                        .exists()
                    || crate::platform::paths()
                        .bin_dir
                        .join("tachyon-core.bak")
                        .exists()
                    || Path::new("/usr/bin/tachyon-core.prev").exists()
                    || Path::new("/usr/bin/tachyon-core.bak").exists()
            }),
            json!({
                "id": "fptn",
                "name": "FPTN",
                "category": "transport",
                "desc": "Клиент протокола FPTN (внешний пакет fptn-client; нативный режим доступен внутри tachyon-core)",
                "installed": fp_inst,
                "running": fp_run,
                "pid": fp_pid,
                "version": fp_ver,
                "latest": "0.3.2",
                "repo": "Dushnilin/fptn",
                "can_rollback": false
            }),
            json!({
                "id": "direct_bypass",
                "name": "Direct Bypass (cgroup / nftables)",
                "category": "service",
                "desc": "Прямой маршрут в обход туннелей для выбранных процессов и локальных служб роутера",
                "installed": true,
                "running": core_running,
                "pid": core_pid,
                "version": "встроен",
                "latest": "встроен",
                "repo": "Dushnilin/tachyon",
                "can_rollback": false
            }),
            json!({
                "id": "torrserver_direct",
                "name": "TorrServer Direct",
                "category": "service",
                "desc": "Прямой обход cgroup для локального медиасервера TorrServer",
                "installed": torr_inst,
                "running": torr_enabled && torr_run,
                "pid": torr_pid,
                "version": if torr_inst { if torr_enabled { "активен" } else { "выключен" } } else { "не установлен" },
                "latest": "встроен",
                "repo": "Dushnilin/tachyon",
                "can_rollback": false
            }),
        ];

        json!({
            "ok": true,
            "orchestrator_version": crate::store::TACHYON_VERSION,
            "orchestrator_latest": crate::store::TACHYON_VERSION,
            "core_installed": core_ver_str,
            "core_latest": core_ver_str,
            "arch": std::env::consts::ARCH,
            "lists_installed_count": trs_count,
            "subscriptions_count": sub_count,
            "rulesets": rulesets_files,
            "components": components,
            "lists_repo": "https://github.com/Dushnilin/tachyon-lists",
            "core_repo": "https://github.com/Dushnilin/tachyon-core",
            "tachyon_repo": "https://github.com/Dushnilin/tachyon"
        })
    }

    /// Run a background component/lists update or lifecycle action and record progress in `LiveTelemetry.jobs`.
    pub async fn run_update_job(&self, target: &str) -> Value {
        Box::pin(self.component_action(target, "update", None)).await
    }

    /// Unified component lifecycle & update manager (`check`, `update`, `backup`, `restart`, `stop`, `rollback`, `set_variant`).
    pub async fn component_action(
        &self,
        component: &str,
        action: &str,
        variant: Option<&str>,
    ) -> Value {
        let Some(_canon) = crate::updater::resolve_known_component(component) else {
            return json!({
                "ok": false,
                "job_id": "",
                "result": {
                    "ok": false,
                    "component": component,
                    "action": action,
                    "error": format!("Unsupported component: {component}")
                }
            });
        };
        let job_id = self.state.live.write().await.start_job(
            component,
            &format!("Выполнение действия '{action}' для компонента '{component}'"),
        );

        let data_dir = crate::snapshots::data_dir_for_state(&self.state);
        let (backup_enabled, core_bin_cfg) = {
            let d = self.state.data.read().await;
            (
                d.settings.component_backup_enabled,
                d.settings.core_bin_path.clone(),
            )
        };
        let platform_core_bin = crate::platform::paths().bin_dir.join("tachyon-core");
        let core_bin_path =
            if !core_bin_cfg.trim().is_empty() && Path::new(core_bin_cfg.trim()).is_file() {
                Path::new(core_bin_cfg.trim()).to_path_buf()
            } else if platform_core_bin.is_file() {
                platform_core_bin
            } else {
                Path::new("/usr/bin/tachyon-core").to_path_buf()
            };
        let core_ver = {
            let live = self.state.live.read().await;
            if live.core_version.is_empty() {
                "0.4.8".to_string()
            } else {
                live.core_version.clone()
            }
        };

        if matches!(action, "update" | "install" | "reinstall") && backup_enabled {
            if component == "tachyon" {
                let src = crate::snapshots::resolve_tachyon_daemon_bin_path();
                let dd = data_dir.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    crate::snapshots::backup_binary(
                        &dd,
                        "tachyon",
                        &src,
                        crate::store::TACHYON_VERSION,
                    )
                })
                .await;
            } else if crate::snapshots::normalize_backup_component(component)
                == Some("tachyon-core")
            {
                let src = core_bin_path.clone();
                let dd = data_dir.clone();
                let cv = core_ver.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    crate::snapshots::backup_binary(&dd, "tachyon-core", &src, &cv)
                })
                .await;
            }
        }

        let res = match (component, action) {
            ("subscriptions", _) => {
                let cnt = boxed_fut(|| self.refresh_all_subscriptions())
                    .await
                    .unwrap_or(0);
                json!({ "ok": true, "component": component, "action": action, "updated_subscriptions": cnt, "message": format!("Обновлено подписок: {cnt}") })
            }
            ("lists" | "rulesets", _) => {
                let (
                    rulesets_dir,
                    github_mirror,
                    list_names,
                    subnet_services,
                    remote_plain_urls,
                    remote_subnet_urls,
                    proxy_opt,
                    low_ram,
                ) = {
                    let d = self.state.data.read().await;
                    let (names, subnets) = crate::updater::collect_community_sync_targets(&d);
                    let plain_urls = crate::updater::collect_remote_plain_list_urls(&d);
                    let subnet_urls = crate::updater::collect_remote_subnet_ruleset_urls(&d);
                    let px = Self::resolve_lists_download_proxy_url(&self.state, &d);
                    let low_ram = {
                        #[cfg(target_os = "linux")]
                        {
                            std::fs::read_to_string("/proc/meminfo")
                                .ok()
                                .and_then(|raw| {
                                    raw.lines()
                                        .find_map(|l| l.strip_prefix("MemTotal:"))
                                        .and_then(|rest| rest.split_whitespace().next())
                                        .and_then(|tok| tok.parse::<u64>().ok())
                                })
                                .is_some_and(|kb| kb > 0 && kb <= 256 * 1024)
                        }
                        #[cfg(not(target_os = "linux"))]
                        {
                            false
                        }
                    };
                    (
                        crate::diagnostics::effective_rulesets_dir(&d.settings),
                        d.settings.github_mirror.clone(),
                        names,
                        subnets,
                        plain_urls,
                        subnet_urls,
                        px,
                        low_ram,
                    )
                };
                let mut dead_hosts = std::collections::HashSet::new();
                let mut validators = crate::updater::read_list_validators();
                let catalog = Box::pin(crate::updater::fetch_tachyon_lists_catalog(
                    self,
                    &github_mirror,
                    proxy_opt.as_deref(),
                    &mut dead_hosts,
                ))
                .await;
                let trs_outcome = Box::pin(crate::updater::sync_community_trs_lists_with_catalog(
                    self,
                    &rulesets_dir,
                    &github_mirror,
                    proxy_opt.as_deref(),
                    &list_names,
                    low_ram,
                    &mut dead_hosts,
                    &mut validators,
                    catalog.as_ref(),
                ))
                .await;
                let mut any_changed = trs_outcome.any_changed;
                let sub_outcome = Box::pin(crate::updater::sync_community_subnet_lists(
                    self,
                    &rulesets_dir,
                    &github_mirror,
                    proxy_opt.as_deref(),
                    &subnet_services,
                    &mut dead_hosts,
                    &mut validators,
                ))
                .await;
                let plain_outcome = Box::pin(crate::updater::sync_remote_plain_lists(
                    self,
                    &rulesets_dir,
                    &github_mirror,
                    proxy_opt.as_deref(),
                    &remote_plain_urls,
                    &mut dead_hosts,
                    &mut validators,
                ))
                .await;
                let subnet_ruleset_outcome = Box::pin(crate::updater::sync_remote_subnet_rulesets(
                    self,
                    &rulesets_dir,
                    &github_mirror,
                    proxy_opt.as_deref(),
                    &remote_subnet_urls,
                    &mut dead_hosts,
                    &mut validators,
                    catalog.as_ref(),
                ))
                .await;
                crate::updater::write_list_validators(&validators);
                if sub_outcome.any_changed
                    || plain_outcome.any_changed
                    || subnet_ruleset_outcome.any_changed
                {
                    any_changed = true;
                }
                if any_changed {
                    let _ = self.apply_or_reload_boxed().await;
                }
                let info = boxed_fut(|| self.check_updates()).await;
                let cnt = info
                    .get("lists_installed_count")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                json!({ "ok": true, "component": component, "action": action, "lists_count": cnt, "message": format!("Синхронизировано наборов правил (.trs/.srs): {cnt}") })
            }
            ("torrserver_direct", "toggle" | "restart" | "update" | "start" | "stop") => {
                let mut candidate = self.state.data.read().await.clone();
                candidate.settings.torrserver_direct_enabled = match action {
                    "stop" => false,
                    "start" | "update" => true,
                    _ => !candidate.settings.torrserver_direct_enabled,
                };
                let new_state = candidate.settings.torrserver_direct_enabled;
                let _ = transaction::commit_transaction(&self.state, candidate).await;
                let _ = self.apply_or_reload().await;
                json!({ "ok": true, "component": component, "enabled": new_state, "message": if new_state { "TorrServer Direct включён" } else { "TorrServer Direct выключен" } })
            }
            ("tachyon-core", "stop") => {
                let _ = self.stop().await;
                json!({ "ok": true, "component": component, "action": "stop", "message": "Ядро tachyon-core остановлено" })
            }
            ("tachyon-core", "set_variant") => {
                let mut candidate = self.state.data.read().await.clone();
                candidate.settings.core_bin_path = crate::platform::paths()
                    .bin_dir
                    .join("tachyon-core")
                    .to_string_lossy()
                    .into_owned();
                let _ = transaction::commit_transaction(&self.state, candidate).await;
                let _ = self.apply_or_reload().await;
                json!({ "ok": true, "component": component, "variant": variant.unwrap_or("tachyon-core"), "message": "Ядро tachyon-core активировано" })
            }
            (comp @ ("tachyon" | "tachyon-core" | "sing_box" | "sing-box"), "backup") => {
                let (src_bin, ver) = if comp == "tachyon" {
                    (
                        crate::snapshots::resolve_tachyon_daemon_bin_path(),
                        crate::store::TACHYON_VERSION.to_string(),
                    )
                } else {
                    (core_bin_path.clone(), core_ver.clone())
                };
                let dd = data_dir.clone();
                let comp_str = comp.to_string();
                match tokio::task::spawn_blocking(move || {
                    crate::snapshots::backup_binary(&dd, &comp_str, &src_bin, &ver)
                })
                .await
                {
                    Ok(Ok(meta)) => json!({
                        "ok": true,
                        "component": component,
                        "action": "backup",
                        "backup_version": meta.version,
                        "sha256": meta.sha256,
                        "size": meta.size,
                        "backed_up_at": meta.backed_up_at,
                        "message": format!("Создана резервная копия '{}' v{}", meta.component, meta.version)
                    }),
                    Ok(Err(e)) => json!({
                        "ok": false,
                        "component": component,
                        "action": "backup",
                        "error": format!("{e}")
                    }),
                    Err(e) => json!({
                        "ok": false,
                        "component": component,
                        "action": "backup",
                        "error": format!("{e}")
                    }),
                }
            }
            (_, "rollback") => {
                if let Some(norm) = crate::snapshots::normalize_backup_component(component) {
                    if crate::snapshots::read_backup_meta(&data_dir, norm).is_some() {
                        let target_bin = if norm == "tachyon" {
                            crate::snapshots::resolve_tachyon_daemon_bin_path()
                        } else {
                            core_bin_path.clone()
                        };
                        let dd = data_dir.clone();
                        let norm_str = norm.to_string();
                        match tokio::task::spawn_blocking(move || {
                            crate::snapshots::rollback_binary(&dd, &norm_str, &target_bin)
                        })
                        .await
                        {
                            Ok(Ok(meta)) => {
                                if norm == "tachyon-core" {
                                    let _ = self.stop().await;
                                    let _ = self.start().await;
                                    self.refresh_core_version().await;
                                }
                                json!({
                                    "ok": true,
                                    "component": component,
                                    "action": "rollback",
                                    "changed": true,
                                    "current_version": meta.version,
                                    "sha256": meta.sha256,
                                    "message": format!("Выполнен откат бинарной версии '{}' к {}", norm, meta.version)
                                })
                            }
                            Ok(Err(e)) => json!({
                                "ok": false,
                                "component": component,
                                "action": "rollback",
                                "error": format!("{e}")
                            }),
                            Err(e) => json!({
                                "ok": false,
                                "component": component,
                                "action": "rollback",
                                "error": format!("{e}")
                            }),
                        }
                    } else {
                        json!({
                            "ok": false,
                            "component": component,
                            "action": "rollback",
                            "error": format!("Резервная копия бинарной версии '{}' не найдена", norm)
                        })
                    }
                } else if let Ok(restored) = transaction::load_known_good(&self.state.lkg_path) {
                    let _ = transaction::commit_transaction_with_source(
                        &self.state,
                        restored,
                        "rollback",
                    )
                    .await;
                    let _ = self.apply_or_reload().await;
                    json!({ "ok": true, "component": component, "action": "rollback", "changed": true, "message": "Выполнен откат к проверенной конфигурации (Last Known Good)" })
                } else {
                    json!({ "ok": false, "component": component, "error": "Резервная копия или снимок Last Known Good не найдены" })
                }
            }
            (_, "check") => {
                let info = self.check_updates().await;
                let disp = crate::updater::component_display_name(component);
                json!({ "ok": true, "component": component, "action": "check", "updates": info, "message": format!("Проверка состояния '{disp}' завершена") })
            }
            (_, "reload" | "restart") => {
                let disp = crate::updater::component_display_name(component);
                let _ = self.apply_or_reload().await;
                json!({ "ok": true, "component": component, "action": action, "message": format!("{disp} перезапущен") })
            }
            _ => {
                let disp = crate::updater::component_display_name(component);
                json!({ "ok": false, "component": component, "action": action, "message": format!("Действие '{action}' для {disp} требует запуска через updater") })
            }
        };

        let ok = res.get("ok").and_then(Value::as_bool).unwrap_or(true);
        let msg = res
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Операция завершена")
            .to_string();
        self.state
            .live
            .write()
            .await
            .complete_job(&job_id, ok, &msg, res.clone());
        json!({
            "ok": ok,
            "job_id": job_id,
            "result": res
        })
    }

    /// Parse or fetch a subscription URL, `happ://` link, proxy URI list, or WireGuard/AmneziaWG `.conf`
    /// and return a rich preview (parsed nodes, country distribution, protocol distribution) for the Connection Wizard.
    pub async fn preview_wizard_input(&self, raw_input: &str) -> Value {
        Box::pin(self.preview_wizard_input_inner(raw_input)).await
    }

    pub(super) async fn preview_wizard_input_inner(&self, raw_input: &str) -> Value {
        let trimmed = raw_input.trim_start_matches('\u{feff}').trim();
        if trimmed.is_empty() {
            return json!({
                "ok": false,
                "error": "Пустой ввод",
                "accepted": 0,
                "skipped": 0,
                "nodes": [],
                "countries": [],
                "protocols": []
            });
        }
        let mut nodes = Vec::new();
        let mut skipped_count = 0usize;
        let mut seen_node_keys: HashSet<String> = HashSet::new();
        let mut seen_hidden_keys: HashSet<(String, String)> = HashSet::new();
        let mut taken_tags: HashSet<String> = HashSet::new();
        let mut sub_meta = Box::new(crate::store::OutboundSource::default());
        let fallback_proxy_opt = {
            let d = self.state.data.read().await;
            read_service_mixed_port_from_config(&d.settings.core_config_path)
                .or_else(|| {
                    d.sections
                        .iter()
                        .filter(|s| s.enabled && s.mixed_proxy_enabled && s.mixed_proxy_port > 0)
                        .map(|s| s.mixed_proxy_port)
                        .min()
                })
                .map(|p| format!("http://127.0.0.1:{p}"))
        };

        let entry_whole = Self::strip_sub_entry_label(trimmed);
        if !entry_whole.contains('\n') && Self::is_remote_or_wrapper_sub_entry(entry_whole) {
            let mut res = Box::pin(self.try_core_subscription_fetch(
                entry_whole,
                None,
                true,
                None,
                false,
                None,
                &[],
            ))
            .await;
            if let Err(ref first_err) = res
                && let Some(fb_px) = fallback_proxy_opt.as_deref()
                && !is_terminal_subscription_fetch_error(first_err)
            {
                let retry_res = Box::pin(self.try_core_subscription_fetch(
                    entry_whole,
                    None,
                    true,
                    None,
                    false,
                    Some(fb_px),
                    &[],
                ))
                .await;
                if retry_res.is_ok() {
                    res = retry_res;
                }
            }
            if let Ok((core_nodes, stubs, core_meta, _)) = res {
                skipped_count += stubs;
                skipped_count += Self::append_deduped_subscription_nodes_with_stats(
                    core_nodes,
                    &mut nodes,
                    &mut seen_node_keys,
                    &mut seen_hidden_keys,
                    &mut taken_tags,
                );
                merge_sub_source_metadata(&mut sub_meta, &core_meta);
            }
        } else if let Ok((core_nodes, stubs, core_meta)) =
            Box::pin(self.try_core_subscription_parse(trimmed.as_bytes(), "", None, None)).await
        {
            skipped_count += stubs;
            skipped_count += Self::append_deduped_subscription_nodes_with_stats(
                core_nodes,
                &mut nodes,
                &mut seen_node_keys,
                &mut seen_hidden_keys,
                &mut taken_tags,
            );
            merge_sub_source_metadata(&mut sub_meta, &core_meta);
        } else {
            let (fallback_nodes, _stubs, parse_skipped) =
                Self::parse_subscription_payload_with_full_stats(trimmed);
            skipped_count += parse_skipped;
            skipped_count += Self::append_deduped_subscription_nodes_with_stats(
                fallback_nodes,
                &mut nodes,
                &mut seen_node_keys,
                &mut seen_hidden_keys,
                &mut taken_tags,
            );
        }

        if nodes.is_empty() && trimmed.contains('\n') {
            skipped_count = 0;
            for line in trimmed.lines() {
                let entry = Self::strip_sub_entry_label(line);
                if entry.is_empty() || entry.starts_with('#') || entry.starts_with("//") {
                    continue;
                }
                let fetched_nodes = if Self::is_remote_or_wrapper_sub_entry(entry) {
                    let mut res = Box::pin(self.try_core_subscription_fetch(
                        entry,
                        None,
                        true,
                        None,
                        false,
                        None,
                        &[],
                    ))
                    .await;
                    if let Err(ref first_err) = res
                        && let Some(fb_px) = fallback_proxy_opt.as_deref()
                        && !is_terminal_subscription_fetch_error(first_err)
                    {
                        let retry_res = Box::pin(self.try_core_subscription_fetch(
                            entry,
                            None,
                            true,
                            None,
                            false,
                            Some(fb_px),
                            &[],
                        ))
                        .await;
                        if retry_res.is_ok() {
                            res = retry_res;
                        }
                    }
                    match res {
                        Ok((core_nodes, stubs, core_meta, _)) => {
                            skipped_count += stubs;
                            merge_sub_source_metadata(&mut sub_meta, &core_meta);
                            core_nodes
                        }
                        Err(_) => {
                            skipped_count += 1;
                            Vec::new()
                        }
                    }
                } else if let Ok((core_nodes, stubs, core_meta)) =
                    Box::pin(self.try_core_subscription_parse(entry.as_bytes(), "", None, None))
                        .await
                {
                    skipped_count += stubs;
                    merge_sub_source_metadata(&mut sub_meta, &core_meta);
                    core_nodes
                } else {
                    let (fallback_nodes, _stubs, parse_skipped) =
                        Self::parse_subscription_payload_with_full_stats(entry);
                    if fallback_nodes.is_empty() {
                        skipped_count += parse_skipped.max(1);
                    } else {
                        skipped_count += parse_skipped;
                    }
                    fallback_nodes
                };
                skipped_count += Self::append_deduped_subscription_nodes_with_stats(
                    fetched_nodes,
                    &mut nodes,
                    &mut seen_node_keys,
                    &mut seen_hidden_keys,
                    &mut taken_tags,
                );
            }
        }

        let mut country_counts: HashMap<String, usize> = HashMap::new();
        let mut proto_counts: HashMap<String, usize> = HashMap::new();
        for n in &nodes {
            let cc = if n.country.trim().is_empty() {
                "UN".to_string()
            } else {
                n.country.to_uppercase()
            };
            *country_counts.entry(cc).or_insert(0) += 1;
            let pr = if n.protocol.trim().is_empty() {
                "vless".to_string()
            } else {
                n.protocol.to_lowercase()
            };
            *proto_counts.entry(pr).or_insert(0) += 1;
        }
        let mut countries: Vec<Value> = country_counts
            .into_iter()
            .map(|(code, count)| json!({ "code": code, "count": count }))
            .collect();
        countries.sort_by(|a, b| {
            b.get("count")
                .and_then(Value::as_u64)
                .cmp(&a.get("count").and_then(Value::as_u64))
        });
        let mut protocols: Vec<Value> = proto_counts
            .into_iter()
            .map(|(proto, count)| json!({ "proto": proto, "count": count }))
            .collect();
        protocols.sort_by(|a, b| {
            b.get("count")
                .and_then(Value::as_u64)
                .cmp(&a.get("count").and_then(Value::as_u64))
        });

        json!({
            "ok": !nodes.is_empty(),
            "total": nodes.len(),
            "accepted": nodes.len(),
            "skipped": skipped_count,
            "title": sub_meta.sub_title,
            "upload_bytes": sub_meta.sub_upload_bytes,
            "download_bytes": sub_meta.sub_download_bytes,
            "total_bytes": sub_meta.sub_total_bytes,
            "expire_unix": sub_meta.sub_expire_unix,
            "countries": countries,
            "protocols": protocols,
            "nodes": nodes
        })
    }

    /// Background Autonomous Watchdog, Reconciler, Telemetry Poller, and LKG Observer loop.
    pub fn spawn_background_loop(self: &Arc<Self>) {
        let mgr = Arc::clone(self);
        tokio::spawn(async move {
            let mut tick_count = 0u64;
            let mut interval = telemetry_poll_interval();
            // Consume the immediate first tick so `tick_count = 1` runs after one full period
            // rather than duplicating the startup `poll_telemetry_and_reconcile(0)` call.
            interval.tick().await;
            loop {
                interval.tick().await;
                if mgr.is_shutting_down() {
                    break;
                }
                tick_count = tick_count.wrapping_add(1);
                mgr.poll_telemetry_and_reconcile_boxed(tick_count).await;
                if tick_count == 5 || tick_count.is_multiple_of(100) {
                    let sub_mgr = Arc::clone(&mgr);
                    tokio::spawn(async move {
                        let _ = Box::pin(sub_mgr.refresh_due_subscriptions(None)).await;
                    });
                }
                if tick_count == 8 || tick_count.is_multiple_of(100) {
                    let list_mgr = Arc::clone(&mgr);
                    tokio::spawn(async move {
                        let _ =
                            Box::pin(crate::diagnostics::tick_list_updates_if_due(&list_mgr)).await;
                    });
                }
                if tick_count == 10 || tick_count.is_multiple_of(200) {
                    let upd_mgr = Arc::clone(&mgr);
                    tokio::spawn(async move {
                        Box::pin(crate::updater::maybe_run_auto_update_tick(&upd_mgr)).await;
                    });
                }
                #[cfg(feature = "warp-auto")]
                // Lightweight in-memory /tachyon/health check every 60s (20 × 3s tick);
                // scheduled full rescans still honor each source's configured interval_mins.
                if tick_count == 12 || tick_count.is_multiple_of(20) {
                    let warp_mgr = Arc::clone(&mgr);
                    tokio::spawn(async move {
                        Box::pin(crate::warp_auto::tick_due_warp_auto_sources(&warp_mgr)).await;
                    });
                }
                #[cfg(feature = "server-inbounds")]
                if tick_count.is_multiple_of(12) {
                    let cli_mgr = Arc::clone(&mgr);
                    tokio::spawn(async move {
                        Box::pin(cli_mgr.reconcile_active_inbound_clients_tick()).await;
                    });
                }
                if tick_count.is_multiple_of(12) {
                    let qos_mgr = Arc::clone(&mgr);
                    tokio::spawn(async move {
                        Box::pin(qos_mgr.reconcile_expired_device_qos_tick()).await;
                    });
                }
                if tick_count.is_multiple_of(60) {
                    let ckpt_mgr = Arc::clone(&mgr);
                    tokio::spawn(async move {
                        let _ = Box::pin(crate::adaptive_checkpoints::sync_adaptive_checkpoint(
                            &ckpt_mgr, false,
                        ))
                        .await;
                    });
                }
                if tick_count == 10 || tick_count.is_multiple_of(20) {
                    let pm = Arc::clone(&mgr);
                    tokio::spawn(async move {
                        pm.keenetic_policy_tick().await;
                    });
                }
            }
        });
    }

    /// Periodically refresh the Keenetic policy→MAC snapshot from RCI, apply it
    /// to the store, and — only when the resolution actually changed —
    /// reconcile the network stack and reload the core.
    pub(super) async fn keenetic_policy_tick(&self) {
        if !crate::platform::is_keenetic() {
            return;
        }
        if self.is_manually_stopped() {
            return;
        }
        match crate::keenetic_policy::refresh_and_apply(&self.state).await {
            Ok(true) => {
                let d = self.state.data.read().await.clone();
                if let Err(e) = crate::net_stack::reconcile_network_stack(&d).await {
                    eprintln!("[tachyon] keenetic-policy reconcile-net failed: {e:#}");
                }
                if !self.is_manually_stopped() {
                    let _ = self.apply_or_reload().await;
                }
                self.state.live.write().await.push_event(
                    "info",
                    "keenetic-policy",
                    "Keenetic policy MACs changed",
                );
            }
            Ok(false) => {}
            Err(e) => {
                // Throttle error logging to at most once per 5 minutes.
                static LAST_LOG: PortableAtomicU64 = PortableAtomicU64::new(0);
                let now = crate::store::unix_now_secs() as u64;
                let last = LAST_LOG.load(std::sync::atomic::Ordering::Relaxed);
                if now.saturating_sub(last) >= 300 {
                    LAST_LOG.store(now, std::sync::atomic::Ordering::Relaxed);
                    eprintln!("[tachyon] keenetic-policy refresh failed: {e:#}");
                }
            }
        }
    }

    #[cfg(feature = "server-inbounds")]
    pub(crate) fn server_protocol_supports_client_traffic(protocol: &str) -> bool {
        matches!(
            protocol.trim().to_ascii_lowercase().as_str(),
            "vless"
                | "vmess"
                | "trojan"
                | "shadowsocks"
                | "ss"
                | "hysteria2"
                | "tuic"
                | "anytls"
                | "naive"
                | "mieru"
                | "fptn"
                | "trusttunnel"
                | "wdtt"
                | "mixed"
                | "socks"
                | "http"
        )
    }

    #[cfg(feature = "server-inbounds")]
    pub(crate) fn apply_inbound_users_stats_deltas(
        servers: &mut [crate::store::InboundServer],
        inbound_users: &[Value],
        seen: &mut std::collections::HashMap<(String, String), (u64, u64)>,
    ) -> (u64, Vec<(String, String)>) {
        let mut total_delta_bytes = 0u64;
        let mut newly_exceeded: Vec<(String, String)> = Vec::new();
        for item in inbound_users {
            let Some(inbound_tag) = item.get("inbound").and_then(Value::as_str) else {
                continue;
            };
            let Some(user) = item.get("user").and_then(Value::as_str) else {
                continue;
            };
            let Some(srv_id) = inbound_tag.strip_prefix("srv-") else {
                continue;
            };
            if user.is_empty() {
                continue;
            }
            let cur_up = item.get("up").and_then(Value::as_u64).unwrap_or(0);
            let cur_down = item.get("down").and_then(Value::as_u64).unwrap_or(0);
            let key = (inbound_tag.to_string(), user.to_string());
            let (prev_up, prev_down) = seen.get(&key).copied().unwrap_or((0, 0));
            let delta_up = if cur_up >= prev_up {
                cur_up - prev_up
            } else {
                cur_up
            };
            let delta_down = if cur_down >= prev_down {
                cur_down - prev_down
            } else {
                cur_down
            };
            seen.insert(key, (cur_up, cur_down));
            if delta_up == 0 && delta_down == 0 {
                continue;
            }
            let Some(srv) = servers.iter_mut().find(|s| s.id == srv_id) else {
                continue;
            };
            let matched_idx = srv
                .clients
                .iter()
                .position(|c| {
                    let eff = if c.name.is_empty() {
                        c.id.as_str()
                    } else {
                        c.name.as_str()
                    };
                    eff == user || c.id == user
                })
                .or_else(|| (srv.clients.len() == 1 && srv.label == user).then_some(0));
            let Some(cli_idx) = matched_idx else {
                continue;
            };
            let cli = &mut srv.clients[cli_idx];
            let was_exceeded = cli.total_limit_bytes > 0
                && cli.up.saturating_add(cli.down) >= cli.total_limit_bytes;
            cli.up = cli.up.saturating_add(delta_up);
            cli.down = cli.down.saturating_add(delta_down);
            total_delta_bytes = total_delta_bytes
                .saturating_add(delta_up)
                .saturating_add(delta_down);
            let now_exceeded = cli.total_limit_bytes > 0
                && cli.up.saturating_add(cli.down) >= cli.total_limit_bytes;
            if !was_exceeded && now_exceeded {
                newly_exceeded.push((inbound_tag.to_string(), user.to_string()));
            }
        }
        (total_delta_bytes, newly_exceeded)
    }

    /// Poll `tachyon-core` `GET /tachyon/stats` and accumulate non-decreasing per-client
    /// `(up, down)` byte deltas into `srv.clients`, persisting to disk on a 5-minute debounce
    /// (or immediately on quota breach / explicit `force_persist`) to avoid flash wear.
    #[cfg(feature = "server-inbounds")]
    pub(crate) async fn sync_inbound_client_traffic_from_core(&self, force_persist: bool) {
        use std::sync::{Mutex, OnceLock};
        struct BaselineState {
            pid: Option<u32>,
            seen: std::collections::HashMap<(String, String), (u64, u64)>,
            last_poll_unix: u64,
            last_persisted_unix: u64,
            dirty_bytes: u64,
        }
        static BASELINE: OnceLock<Mutex<BaselineState>> = OnceLock::new();

        let (running, core_pid) = {
            let live = self.state.live.read().await;
            (live.core_running, live.core_pid)
        };
        if !running {
            return;
        }
        let has_clients = {
            let d = self.state.data.read().await;
            d.servers.iter().any(|s| s.enabled && !s.clients.is_empty())
        };
        if !has_clients {
            return;
        }

        let now = crate::store::unix_now_secs().max(0) as u64;
        let lock = BASELINE.get_or_init(|| {
            Mutex::new(BaselineState {
                pid: None,
                seen: std::collections::HashMap::new(),
                last_poll_unix: 0,
                last_persisted_unix: 0,
                dirty_bytes: 0,
            })
        });
        if !force_persist
            && let Ok(guard) = lock.lock()
            && guard.pid == core_pid
            && now.saturating_sub(guard.last_poll_unix) < 2
        {
            return;
        }

        let stats = self.get_core_stats(false).await;
        let Some(inbound_users) = stats.get("inbound_users").and_then(Value::as_array) else {
            return;
        };

        let mut newly_exceeded: Vec<(String, String)> = Vec::new();
        {
            let mut d = self.state.data.write().await;
            if let Ok(mut guard) = lock.lock() {
                if guard.pid != core_pid {
                    guard.pid = core_pid;
                    guard.seen.clear();
                }
                guard.last_poll_unix = now;
                let (delta, exceeded) = Self::apply_inbound_users_stats_deltas(
                    &mut d.servers,
                    inbound_users,
                    &mut guard.seen,
                );
                guard.dirty_bytes = guard.dirty_bytes.saturating_add(delta);
                newly_exceeded = exceeded;
                let should_save = guard.dirty_bytes > 0
                    && (force_persist
                        || !newly_exceeded.is_empty()
                        || guard.last_persisted_unix == 0
                        || now.saturating_sub(guard.last_persisted_unix) >= 300);
                if should_save && self.state.save_locked(&d).is_ok() {
                    guard.dirty_bytes = 0;
                    guard.last_persisted_unix = now;
                }
            }
        }

        for (inbound_tag, user) in newly_exceeded {
            let _ = self.kick_core_session(&user, &inbound_tag).await;
        }
    }

    #[cfg(feature = "server-inbounds")]
    pub(super) async fn reconcile_active_inbound_clients_tick(&self) {
        use std::sync::Mutex;
        use std::sync::OnceLock;
        static LAST_CLIENTS_FP: OnceLock<Mutex<Option<String>>> = OnceLock::new();

        if self.is_manually_stopped() || !self.state.live.read().await.core_running {
            return;
        }
        self.sync_inbound_client_traffic_from_core(false).await;
        let fp = {
            let d = self.state.data.read().await;
            let mut parts: Vec<String> = Vec::new();
            for srv in d.servers.iter().filter(|s| s.enabled) {
                let mut ids: Vec<String> = crate::config_gen::active_inbound_clients(srv)
                    .into_iter()
                    .map(|c| c.id.clone())
                    .collect();
                ids.sort();
                parts.push(format!(
                    "{}:{}:{}",
                    srv.id,
                    srv.clients_managed,
                    ids.join(",")
                ));
            }
            parts.sort();
            parts.join("|")
        };
        let lock = LAST_CLIENTS_FP.get_or_init(|| Mutex::new(None));
        let changed = {
            let Ok(mut guard) = lock.lock() else {
                return;
            };
            match guard.as_ref() {
                None => {
                    *guard = Some(fp);
                    false
                }
                Some(prev) if prev == &fp => false,
                Some(_) => {
                    *guard = Some(fp);
                    true
                }
            }
        };
        if changed {
            let _ = self.apply_or_reload().await;
        }
    }

    pub(super) async fn reconcile_expired_device_qos_tick(&self) {
        let now_unix = crate::store::unix_now_secs();
        let (expired_ips, snapshot_opt) = {
            let mut d = self.state.data.write().await;
            let mut expired = Vec::new();
            for (ip, meta) in &mut d.device_registry {
                if meta.qos_profile.eq_ignore_ascii_case("boost")
                    && meta.qos_boost_until > 0
                    && meta.qos_boost_until <= now_unix
                {
                    let restored = meta.qos_base_profile.trim().to_ascii_lowercase();
                    meta.qos_profile = if !restored.is_empty()
                        && restored != "boost"
                        && matches!(restored.as_str(), "normal" | "gaming" | "bulk")
                    {
                        restored
                    } else {
                        "normal".to_string()
                    };
                    meta.qos_base_profile.clear();
                    meta.qos_boost_until = 0;
                    meta.qos_boost_duration_mins = 0;
                    expired.push(ip.clone());
                }
            }
            if expired.is_empty() {
                (expired, None)
            } else {
                let _ = self.state.save_locked(&d);
                (expired, Some(d.clone()))
            }
        };
        if let Some(snapshot) = snapshot_opt {
            crate::net_stack::apply_device_qos_stack(&snapshot).await;
            let msg = format!("Device QoS boost expired for: {}", expired_ips.join(", "));
            self.state
                .live
                .write()
                .await
                .push_event("info", "qos", &msg);
        }
    }

    pub(super) fn build_connections_sample_from_raw_str(
        raw_conns: &str,
        prev: &mut Option<TrafficSampleBaseline>,
        pid_opt: Option<u32>,
        sampled_at: TokioInstant,
    ) -> ConnectionsSample {
        match try_parse_connections_summary_json(raw_conns) {
            Ok((total_up, total_down, active_conns)) => {
                let (up_bps, down_bps) = if let Some(base) = prev.as_ref()
                    && base.pid == pid_opt
                {
                    let elapsed = sampled_at.saturating_duration_since(base.sampled_at);
                    (
                        compute_rate_bps(base.total_up, total_up, elapsed),
                        compute_rate_bps(base.total_down, total_down, elapsed),
                    )
                } else {
                    (0, 0)
                };
                *prev = Some(TrafficSampleBaseline {
                    pid: pid_opt,
                    total_up,
                    total_down,
                    sampled_at,
                });
                ConnectionsSample::PollOk {
                    total_up,
                    total_down,
                    active_conns,
                    up_bps,
                    down_bps,
                }
            }
            Err(_) => ConnectionsSample::PollErr,
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(super) fn build_connections_sample_from_raw(
        raw_res: anyhow::Result<String>,
        prev: &mut Option<TrafficSampleBaseline>,
        pid_opt: Option<u32>,
        sampled_at: TokioInstant,
    ) -> ConnectionsSample {
        match raw_res {
            Ok(raw_conns) => {
                Self::build_connections_sample_from_raw_str(&raw_conns, prev, pid_opt, sampled_at)
            }
            Err(_) => ConnectionsSample::PollErr,
        }
    }

    pub(super) fn apply_connections_sample(
        live: &mut crate::store::LiveTelemetry,
        sample: ConnectionsSample,
        pid_changed: bool,
    ) -> (u64, u64) {
        match sample {
            ConnectionsSample::Stopped => {
                live.core_identity = None;
                live.total_up_bps = 0;
                live.total_down_bps = 0;
                live.total_up_bytes = 0;
                live.total_down_bytes = 0;
                live.active_connections = 0;
                for dev in &mut live.lan_devices {
                    dev.upload_bps = 0;
                    dev.download_bps = 0;
                    dev.active_sessions = 0;
                }
                (0, 0)
            }
            ConnectionsSample::PollOk {
                total_up,
                total_down,
                active_conns,
                up_bps,
                down_bps,
            } => {
                live.total_up_bps = up_bps;
                live.total_down_bps = down_bps;
                live.total_up_bytes = total_up;
                live.total_down_bytes = total_down;
                live.active_connections = active_conns;
                (up_bps, down_bps)
            }
            ConnectionsSample::PollErr => {
                if pid_changed {
                    live.total_up_bytes = 0;
                    live.total_down_bytes = 0;
                }
                live.total_up_bps = 0;
                live.total_down_bps = 0;
                live.active_connections = 0;
                for dev in &mut live.lan_devices {
                    dev.upload_bps = 0;
                    dev.download_bps = 0;
                    if pid_changed {
                        dev.active_sessions = 0;
                    }
                }
                (0, 0)
            }
            ConnectionsSample::IdleSkipped => {
                if pid_changed {
                    live.total_up_bytes = 0;
                    live.total_down_bytes = 0;
                    live.active_connections = 0;
                }
                live.total_up_bps = 0;
                live.total_down_bps = 0;
                for dev in &mut live.lan_devices {
                    dev.upload_bps = 0;
                    dev.download_bps = 0;
                    if pid_changed {
                        dev.active_sessions = 0;
                    }
                }
                (0, 0)
            }
            ConnectionsSample::BusySkipped {
                preserve_recent_bps,
            } => {
                if pid_changed {
                    live.total_up_bytes = 0;
                    live.total_down_bytes = 0;
                    live.active_connections = 0;
                }
                if !preserve_recent_bps {
                    live.total_up_bps = 0;
                    live.total_down_bps = 0;
                    for dev in &mut live.lan_devices {
                        dev.upload_bps = 0;
                        dev.download_bps = 0;
                        if pid_changed {
                            dev.active_sessions = 0;
                        }
                    }
                }
                (live.total_up_bps, live.total_down_bps)
            }
        }
    }

    pub async fn poll_telemetry_and_reconcile(self: &Arc<Self>, tick_count: u64) {
        Box::pin(self.poll_telemetry_and_reconcile_inner(tick_count)).await
    }

    pub(super) async fn poll_telemetry_and_reconcile_inner(self: &Arc<Self>, tick_count: u64) {
        if self.is_shutting_down() {
            return;
        }
        let now = unix_now_secs();
        let mut core_alive = false;
        let mut pid_opt = None;
        let mut uptime_secs = 0u64;

        {
            let mut guard = self.proc.lock().await;
            if let Some((child, started_at)) = guard.as_mut() {
                if let Ok(None) = child.try_wait() {
                    core_alive = true;
                    pid_opt = child.id();
                    uptime_secs = started_at.elapsed().as_secs();
                } else {
                    *guard = None;
                }
            }
        }
        if core_alive
            && let Some(ref id) = self.state.live.read().await.core_identity
            && !sys_info::verify_process_identity(id)
        {
            core_alive = false;
            pid_opt = None;
            uptime_secs = 0;
        }
        if !core_alive
            && let Some((ext_pid, ext_uptime)) =
                sys_info::find_running_process_by_name("tachyon-core")
        {
            core_alive = true;
            pid_opt = Some(ext_pid);
            uptime_secs = ext_uptime;
            let mut live = self.state.live.write().await;
            if live.core_identity.as_ref().map(|i| i.pid) != Some(ext_pid) {
                live.core_identity = sys_info::capture_process_identity(ext_pid);
            }
        }

        let (watchdog_on, proxy_mode, lite_mode, desync_should_run) = {
            let d = self.state.data.read().await;
            let should_run = core_alive
                && !self.is_manually_stopped()
                && self.check_desync_failover_fast_gate(&d);
            (
                d.settings.enable_watchdog,
                d.settings.proxy_mode.clone(),
                d.settings.lite_mode,
                should_run,
            )
        };
        let prev_core_pid = self.state.live.read().await.core_pid;
        let pid_changed = prev_core_pid.is_some() && prev_core_pid != pid_opt;
        let data_plane_busy = sys_info::is_lite_data_plane_busy(lite_mode);
        let telemetry_active = self
            .state
            .is_telemetry_active(crate::store::unix_now_u64(), TELEMETRY_ACTIVE_WINDOW_SECS);

        // Adaptive polling of Clash API `/connections`: skip `:9090` requests when no UI/TG
        // subscriber queried telemetry recently or while a lite-mode data plane is busy.
        let (sample, raw_conns_for_desync) = if !core_alive {
            *self.prev_totals.lock().await = None;
            (ConnectionsSample::Stopped, None)
        } else if !telemetry_active {
            *self.prev_totals.lock().await = None;
            (ConnectionsSample::IdleSkipped, None)
        } else if data_plane_busy {
            let now_mono = TokioInstant::now();
            let mut prev = self.prev_totals.lock().await;
            let preserve_recent_bps = !pid_changed
                && prev.as_ref().is_some_and(|base| {
                    base.pid == pid_opt
                        && now_mono.saturating_duration_since(base.sampled_at)
                            <= Duration::from_secs(TELEMETRY_ACTIVE_WINDOW_SECS)
                });
            if !preserve_recent_bps {
                *prev = None;
            }
            (
                ConnectionsSample::BusySkipped {
                    preserve_recent_bps,
                },
                None,
            )
        } else {
            if pid_changed {
                *self.prev_totals.lock().await = None;
            }
            let raw_res = self.clash_request_raw("GET", "/connections", None).await;
            let sampled_at = TokioInstant::now();
            let mut prev = self.prev_totals.lock().await;
            match raw_res {
                Ok(raw_conns) => {
                    let sample = Self::build_connections_sample_from_raw_str(
                        &raw_conns, &mut prev, pid_opt, sampled_at,
                    );
                    (
                        sample,
                        if desync_should_run {
                            Some(raw_conns)
                        } else {
                            None
                        },
                    )
                }
                Err(_) => (ConnectionsSample::PollErr, None),
            }
        };

        let rss_bytes = pid_opt.map(sys_info::process_rss_bytes).unwrap_or(0);

        // Update LiveTelemetry and LKG 180s observation window
        let mut promote_lkg = false;
        let mut promoted_rev_id = String::new();
        {
            let mut live = self.state.live.write().await;
            live.core_running = core_alive;
            live.core_pid = pid_opt;
            live.core_uptime_secs = uptime_secs;
            live.core_rss_bytes = rss_bytes;

            let (pt_up_bps, pt_down_bps) =
                Self::apply_connections_sample(&mut live, sample, pid_changed);

            if live.throughput_history.len() >= MAX_THROUGHPUT_POINTS {
                live.throughput_history.remove(0);
            }
            live.throughput_history.push((now, pt_up_bps, pt_down_bps));

            if live.throughput.len() >= MAX_THROUGHPUT_POINTS {
                live.throughput.remove(0);
            }
            live.throughput.push(ThroughputSample {
                ts: now,
                rx_bps: pt_down_bps,
                tx_bps: pt_up_bps,
            });

            if should_tick_lkg_promotion(&live, core_alive, self.is_manually_stopped()) {
                live.lkg_remaining_secs = live.lkg_remaining_secs.saturating_sub(3);
                if live.lkg_remaining_secs == 0 {
                    live.lkg_observing = false;
                    promote_lkg = true;
                    promoted_rev_id = live.active_revision_id.clone();
                }
            }
        }

        if promote_lkg {
            let promoted_ok = {
                let d = self.state.data.read().await;
                transaction::promote_to_known_good(&self.state.lkg_path, &d).is_ok()
            };
            if promoted_ok {
                #[cfg(feature = "config-history")]
                {
                    let target_opt = if promoted_rev_id.trim().is_empty() {
                        None
                    } else {
                        Some(promoted_rev_id.as_str())
                    };
                    let _ = crate::config_history::mark_revision_status(
                        target_opt,
                        "working",
                        "Проверен и подтверждён (LKG)",
                    );
                }
                #[cfg(not(feature = "config-history"))]
                let _ = &promoted_rev_id;
                let mut live = self.state.live.write().await;
                live.last_auto_rollback_reason.clear();
                live.last_auto_rollback_ts = 0;
                live.push_event(
                    "info",
                    "known_good",
                    "Promoted stable configuration to Last Known Good snapshot",
                );
            }
        }

        if desync_should_run {
            self.dispatch_desync_failover_tick_3s(raw_conns_for_desync);
        }

        if core_alive
            && proxy_mode == "tproxy"
            && crate::platform::is_keenetic()
            && let Err(err) = Box::pin(crate::net_stack_iptables::refresh_if_needed(
                self,
                tick_count.is_multiple_of(10),
            ))
            .await
        {
            eprintln!("[tachyon] Keenetic policy refresh: {err}");
        }

        // Every 5 ticks (15s), run Reconciler checks (`nftables` drift & adaptive LAN devices refresh via `/tachyon/devices`)
        if tick_count.is_multiple_of(5) {
            if core_alive && proxy_mode == "ebpf" {
                let ebpf_store = { self.state.data.read().await.clone() };
                boxed_fut(|| self.reconcile_ebpf_runtime_fallback_periodic(&ebpf_store)).await;
            }
            let nft_ok = Self::check_nft_table_active_boxed(&proxy_mode).await;

            let devices_opt = if telemetry_active && !data_plane_busy {
                let mut devices = sys_info::discover_lan_devices_async().await;
                let default_lan_iface = crate::platform::detect_default_lan_iface();
                if core_alive
                    && let Ok(core_devs) = self.clash_request("GET", "/tachyon/devices", None).await
                    && let Some(arr) = core_devs.get("devices").and_then(Value::as_array)
                {
                    for cd in arr {
                        let Some(ip) = cd.get("ip").and_then(Value::as_str) else {
                            continue;
                        };
                        let existing = if let Some(d) = devices.iter_mut().find(|x| x.ip == ip) {
                            d
                        } else {
                            let mac = cd
                                .get("mac")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_ascii_uppercase();
                            let vendor = sys_info::lookup_mac_vendor(&mac);
                            devices.push(sys_info::LanDevice {
                                ip: ip.to_string(),
                                mac,
                                hostname: cd
                                    .get("hostname")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_string(),
                                vendor,
                                interface: cd
                                    .get("interface")
                                    .and_then(Value::as_str)
                                    .unwrap_or(default_lan_iface.as_str())
                                    .to_string(),
                                reachable: cd
                                    .get("reachable")
                                    .and_then(Value::as_bool)
                                    .unwrap_or(true),
                                ..Default::default()
                            });
                            devices.last_mut().unwrap()
                        };
                        existing.upload_bytes =
                            cd.get("upload").and_then(Value::as_u64).unwrap_or(0);
                        existing.download_bytes =
                            cd.get("download").and_then(Value::as_u64).unwrap_or(0);
                        existing.proxied_upload = cd
                            .get("proxied_upload")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        existing.proxied_download = cd
                            .get("proxied_download")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        existing.direct_upload =
                            cd.get("direct_upload").and_then(Value::as_u64).unwrap_or(0);
                        existing.direct_download = cd
                            .get("direct_download")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        existing.upload_bps =
                            cd.get("upload_bps").and_then(Value::as_u64).unwrap_or(0);
                        existing.download_bps =
                            cd.get("download_bps").and_then(Value::as_u64).unwrap_or(0);
                        existing.limit_up_bps =
                            cd.get("limit_up_bps").and_then(Value::as_u64).unwrap_or(0);
                        existing.limit_down_bps = cd
                            .get("limit_down_bps")
                            .and_then(Value::as_u64)
                            .unwrap_or(0);
                        existing.active_sessions =
                            cd.get("connections").and_then(Value::as_u64).unwrap_or(0) as usize;
                    }
                }

                let d = self.state.data.read().await;
                sys_info::merge_configured_offline_devices(&mut devices, &d);
                Some(devices)
            } else {
                None
            };

            {
                let mut live = self.state.live.write().await;
                live.nft_table_active = nft_ok;
                if let Some(devices) = devices_opt {
                    live.lan_devices = devices;
                }
            }
            if self.is_shutting_down() {
                return;
            }
            if !core_alive && prev_core_pid.is_some() && !self.is_manually_stopped() {
                self.hold_kill_switch_boxed().await;
            }
            crate::watchdog::check_and_repair_nft_drift_boxed(
                &self.state,
                watchdog_on && !self.is_shutting_down() && !self.is_manually_stopped(),
                core_alive,
                &proxy_mode,
                nft_ok,
            )
            .await;
            if self.is_shutting_down() {
                return;
            }
            if !self.in_verify_fix.load(Ordering::Acquire) {
                crate::watchdog::run_watchdog_tick_boxed(self, core_alive, tick_count).await;
            }
            if self.is_shutting_down() {
                return;
            }
            if core_alive && uptime_secs >= 60 {
                self.boot_recovery_attempts.store(0, Ordering::Release);
            } else if crate::ubus_bridge::is_daemon_mode()
                && !watchdog_on
                && !core_alive
                && !self.is_shutting_down()
                && !self.is_manually_stopped()
            {
                let bin_path = self.resolve_bin_path().await;
                if Path::new(&bin_path).exists() {
                    let attempts = self.boot_recovery_attempts.load(Ordering::Acquire);
                    let now_u64 = crate::store::unix_now_u64();
                    let last_try = self.last_boot_recovery_ts.load(Ordering::Acquire);
                    if attempts < 5 && now_u64.saturating_sub(last_try) >= 30 {
                        self.last_boot_recovery_ts.store(now_u64, Ordering::Release);
                        self.boot_recovery_attempts
                            .store(attempts.saturating_add(1), Ordering::Release);
                        self.state.live.write().await.push_event(
                            "warn",
                            "core_mgr",
                            &format!(
                                "tachyon-core не запущен; попытка автовосстановления {}/5",
                                attempts + 1
                            ),
                        );
                        let _ = self.start_boxed().await;
                    }
                }
            }
            if watchdog_on
                && !self.is_manually_stopped()
                && core_alive
                && tick_count.is_multiple_of(20)
            {
                let wan6 = crate::store::probe_wan6_runtime_state();
                let drifted_state = {
                    let store_guard = self.state.data.read().await;
                    let ipv6_state = crate::store::resolve_effective_ipv6_state(
                        &store_guard.settings,
                        wan6.wan6_available,
                    );
                    let cfg_path =
                        Self::effective_core_config_path_for(&self.state, &store_guard.settings);
                    if !Self::core_config_ipv6_matches(&cfg_path, &store_guard, ipv6_state) {
                        Some(ipv6_state)
                    } else {
                        None
                    }
                };
                if let Some(ipv6_state) = drifted_state {
                    let now_u64 = crate::store::unix_now_u64();
                    let last_sync = self.last_ipv6_resync_ts.load(Ordering::Acquire);
                    if now_u64.saturating_sub(last_sync) >= 120 {
                        self.last_ipv6_resync_ts.store(now_u64, Ordering::Release);
                        self.state.live.write().await.push_event(
                            "warn",
                            "watchdog",
                            &format!(
                                "FakeIPv6 runtime config drifted from {} state; reloading",
                                ipv6_state.as_str()
                            ),
                        );
                        let _ = self.apply_or_reload_boxed().await;
                    }
                }
            }
        }
    }

    #[inline(never)]
    pub(super) fn apply_or_reload_boxed(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send + '_>> {
        Box::pin(self.apply_or_reload())
    }

    #[inline(never)]
    pub(super) fn hold_kill_switch_boxed(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + '_>> {
        Box::pin(async move {
            let d_snap = self.state.data.read().await.clone();
            let _ = net_stack::hold_kill_switch(&d_snap).await;
        })
    }

    #[inline(never)]
    pub(super) fn check_nft_table_active_boxed<'a>(
        proxy_mode: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send + 'a>> {
        Box::pin(net_stack::check_nft_table_active_for_mode(proxy_mode))
    }

    #[inline(never)]
    pub fn poll_telemetry_and_reconcile_boxed<'a>(
        self: &'a Arc<Self>,
        tick_count: u64,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'a>> {
        Box::pin(self.poll_telemetry_and_reconcile_inner(tick_count))
    }
}

pub(super) fn encode_query_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for b in raw.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Build an awaited future inside this helper's own frame. Debug builds keep a
/// permanent stack slot for every temporary of the calling poll frame, so a
/// direct `.await` of the subscription/CLASH sub-futures would add ~210 KB to
/// `refresh_subscription_source` — more than the 512 KB stacks CI test threads
/// get via `RUST_MIN_STACK=524288`.
pub(super) fn boxed_fut<F, Fut>(make: F) -> std::pin::Pin<Box<Fut>>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future,
{
    Box::pin(make())
}

pub(super) fn merge_sub_source_metadata(
    dst: &mut crate::store::OutboundSource,
    meta: &crate::store::OutboundSource,
) {
    if !meta.sub_title.trim().is_empty() {
        dst.sub_title = meta.sub_title.clone();
    }
    if !meta.sub_support_url.trim().is_empty() {
        dst.sub_support_url = meta.sub_support_url.clone();
    }
    if !meta.sub_web_page_url.trim().is_empty() {
        dst.sub_web_page_url = meta.sub_web_page_url.clone();
    }
    if !meta.sub_announce.trim().is_empty() {
        dst.sub_announce = meta.sub_announce.clone();
    }
    if meta.sub_upload_bytes > 0 {
        dst.sub_upload_bytes = meta.sub_upload_bytes;
    }
    if meta.sub_download_bytes > 0 {
        dst.sub_download_bytes = meta.sub_download_bytes;
    }
    if meta.sub_total_bytes > 0 {
        dst.sub_total_bytes = meta.sub_total_bytes;
    }
    if meta.sub_expire_unix > 0 {
        dst.sub_expire_unix = meta.sub_expire_unix;
    }
    if dst.subscription_update_interval.trim().is_empty()
        && !meta.subscription_update_interval.trim().is_empty()
    {
        dst.subscription_update_interval = meta.subscription_update_interval.clone();
    }
}

/// Apply freshly fetched subscription metadata onto `dst` after a refresh attempt.
/// On success, replaces provider-driven metadata (including resetting `sub_expire_unix` and
/// traffic quota counters to `0` when the provider omits `subscription-userinfo` on HTTP 200).
/// On failure (`refresh_succeeded == false`), keeps previous cached metadata intact.
pub(super) fn apply_refreshed_sub_metadata(
    dst: &mut crate::store::OutboundSource,
    fresh_meta: &crate::store::OutboundSource,
    refresh_succeeded: bool,
) {
    if !refresh_succeeded {
        return;
    }
    dst.sub_title = fresh_meta.sub_title.clone();
    dst.sub_support_url = fresh_meta.sub_support_url.clone();
    dst.sub_web_page_url = fresh_meta.sub_web_page_url.clone();
    dst.sub_announce = fresh_meta.sub_announce.clone();
    dst.sub_upload_bytes = fresh_meta.sub_upload_bytes;
    dst.sub_download_bytes = fresh_meta.sub_download_bytes;
    dst.sub_total_bytes = fresh_meta.sub_total_bytes;
    dst.sub_expire_unix = fresh_meta.sub_expire_unix.max(0);
    if dst.subscription_update_interval.trim().is_empty()
        && !fresh_meta.subscription_update_interval.trim().is_empty()
    {
        dst.subscription_update_interval = fresh_meta.subscription_update_interval.clone();
    }
}

pub(crate) struct CurlFetchResult {
    pub status_code: u16,
    pub raw: Vec<u8>,
}

pub(crate) struct CurlPostResult {
    pub status_code: u16,
    pub body: Vec<u8>,
    pub retry_after_secs: Option<u64>,
}

pub(super) fn parse_retry_after_header(headers: &str) -> Option<u64> {
    for line in headers.lines() {
        let Some((name, val)) = line.split_once(':') else {
            continue;
        };
        if !name.trim().eq_ignore_ascii_case("retry-after") {
            continue;
        }
        let raw = val.trim();
        if let Ok(secs) = raw.parse::<u64>() {
            return Some(secs.clamp(1, 86_400));
        }
        // Basic RFC 7231 IMF-fixdate support: "Wed, 21 Oct 2015 07:28:00 GMT"
        let parts: Vec<&str> = raw.split_whitespace().collect();
        if parts.len() == 6 && parts[5].eq_ignore_ascii_case("gmt") {
            let day: u32 = parts[1].parse().ok()?;
            let month: u32 = match parts[2].to_ascii_lowercase().as_str() {
                "jan" => 1,
                "feb" => 2,
                "mar" => 3,
                "apr" => 4,
                "may" => 5,
                "jun" => 6,
                "jul" => 7,
                "aug" => 8,
                "sep" => 9,
                "oct" => 10,
                "nov" => 11,
                "dec" => 12,
                _ => return None,
            };
            let year: i64 = parts[3].parse().ok()?;
            let mut hms = parts[4].split(':');
            let hour: i64 = hms.next()?.parse().ok()?;
            let min: i64 = hms.next()?.parse().ok()?;
            let sec: i64 = hms.next()?.parse().ok()?;
            // Howard Hinnant days_from_civil
            let y = if month <= 2 { year - 1 } else { year };
            let era = y.div_euclid(400);
            let yoe = y - era * 400;
            let m = i64::from(month);
            let d = i64::from(day);
            let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
            let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
            let days = era * 146_097 + doe - 719_468;
            let target = days * 86_400 + hour * 3600 + min * 60 + sec;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            let delta = target.saturating_sub(now);
            return Some((delta.max(1) as u64).min(86_400));
        }
    }
    None
}

pub(crate) struct CurlFetchError {
    #[allow(dead_code)]
    pub exit_code: Option<i32>,
    pub message: String,
}

pub(super) fn decode_base64_flex_bytes(input: &str) -> Option<Vec<u8>> {
    let mut normalized = String::with_capacity(input.len());
    for ch in input.chars() {
        if ch.is_ascii_whitespace() || ch == '=' {
            continue;
        }
        match ch {
            '-' => normalized.push('+'),
            '_' => normalized.push('/'),
            c if c.is_ascii_alphanumeric() || c == '+' || c == '/' => normalized.push(c),
            _ => return None,
        }
    }
    if normalized.is_empty() || normalized.len() % 4 == 1 {
        return None;
    }
    while !normalized.len().is_multiple_of(4) {
        normalized.push('=');
    }
    B64_STD.decode(&normalized).ok()
}

pub(super) fn decode_text_lossy_with_bom(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let u16s: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes(*c))
            .collect();
        return String::from_utf16_lossy(&u16s);
    }
    let body = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    String::from_utf8_lossy(body).into_owned()
}

pub(super) fn strip_subscription_comment_wrapper(raw: &str) -> &str {
    let mut s = raw.trim_start_matches('\u{feff}').trim();
    for _ in 0..64 {
        if let Some(nl) = s.find('\n') {
            let line = s[..nl].trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
                s = s[nl + 1..].trim_start();
                continue;
            }
        }
        break;
    }
    for _ in 0..32 {
        if let Some(nl) = s.rfind('\n') {
            let line = s[nl + 1..].trim();
            if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
                s = s[..nl].trim_end();
                continue;
            }
        }
        break;
    }
    s.trim()
}

pub(super) fn looks_like_wireguard_ini_payload(raw: &str) -> bool {
    let mut has_iface = false;
    let mut has_peer = false;
    for line in raw.lines().take(200) {
        let t = line.trim();
        if t.eq_ignore_ascii_case("[interface]") {
            has_iface = true;
        } else if t.eq_ignore_ascii_case("[peer]") {
            has_peer = true;
        }
        if has_iface && has_peer {
            return true;
        }
    }
    false
}

pub(super) fn extract_http_header_value(headers: &str, name: &str) -> Option<String> {
    for line in headers.lines() {
        if let Some((k, v)) = line.split_once(':')
            && k.trim().eq_ignore_ascii_case(name)
        {
            let val = v.trim();
            if !val.is_empty() {
                return Some(val.to_string());
            }
        }
    }
    None
}

pub(super) fn is_terminal_subscription_fetch_error(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("429")
        || lower.contains("rate limit")
        || lower.contains("device limit")
        || lower.contains("hwid limit")
        || lower.contains("лимит устройств")
        || lower.contains("subscription expired")
        || lower.contains("подписка истекла")
        || lower.contains("тариф истек")
}
