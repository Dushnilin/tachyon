use super::*;
use crate::store::JsonMapExt;

pub(super) fn resolve_subscription_proxy_policy(
    src: &crate::store::OutboundSource,
    sec_proxy_ports: &HashMap<String, u16>,
    global_sub_proxy: Option<u16>,
    service_mixed_port: Option<u16>,
) -> Result<(Option<String>, Option<String>), String> {
    if src.download_via_proxy_enabled && src.download_via_proxy_strict {
        let sec_id = src.download_via_proxy_section.trim();
        let port = if !sec_id.is_empty() {
            sec_proxy_ports.get(sec_id).copied()
        } else {
            global_sub_proxy.or(service_mixed_port)
        };
        let Some(p) = port else {
            return Err(
                "strict proxy mode: selected subscription proxy section is unavailable (direct fallback disabled)"
                    .to_string(),
            );
        };
        return Ok((Some(format!("http://127.0.0.1:{p}")), None));
    }
    let explicit_proxy_opt = if src.download_via_proxy_enabled {
        sec_proxy_ports
            .get(&src.download_via_proxy_section)
            .copied()
            .or(global_sub_proxy)
            .or(service_mixed_port)
    } else {
        global_sub_proxy
    }
    .map(|p| format!("http://127.0.0.1:{p}"));
    let auto_fallback_proxy_opt = if explicit_proxy_opt.is_none() {
        service_mixed_port
            .or_else(|| sec_proxy_ports.values().copied().min())
            .map(|p| format!("http://127.0.0.1:{p}"))
    } else {
        None
    };
    Ok((explicit_proxy_opt, auto_fallback_proxy_opt))
}

impl CoreManager {
    /// Fetch URL via `curl` with optional HTTP/SOCKS proxy, bootstrap non-FakeIP `--resolve`,
    /// and multi-resolver DoH fallback (`1.1.1.1`, `8.8.8.8`, `dns.google`, `common.dot.dns.yandex.net`).
    pub async fn curl_fetch_with_doh_fallback(
        &self,
        url: &str,
        include_headers: bool,
        timeout_secs: u64,
        proxy_url: Option<&str>,
    ) -> anyhow::Result<Vec<u8>> {
        self.curl_fetch_with_options(url, include_headers, timeout_secs, proxy_url, None)
            .await
    }

    pub(crate) fn strip_sub_entry_label(raw: &str) -> &str {
        let trimmed = raw.trim();
        let lower = trimmed.to_ascii_lowercase();
        if (lower.starts_with("http://") || lower.starts_with("https://"))
            && let Some((head, _label)) = trimmed.split_once(" | ")
            && !head.trim().is_empty()
        {
            return head.trim();
        }
        trimmed
    }

    /// Resolve a non-remote subscription entry into its payload: a local file
    /// path is read as the payload, any other entry (inline link list) passes
    /// through unchanged.
    pub(super) fn subscription_entry_payload(entry: &str) -> std::borrow::Cow<'_, str> {
        let trimmed = entry.trim();
        if !trimmed.contains("://")
            && std::path::Path::new(trimmed).is_file()
            && let Ok(bytes) = std::fs::read(trimmed)
        {
            return std::borrow::Cow::Owned(decode_text_lossy_with_bom(&bytes));
        }
        std::borrow::Cow::Borrowed(entry)
    }

    pub(crate) fn is_remote_or_wrapper_sub_entry(raw: &str) -> bool {
        let lower = Self::strip_sub_entry_label(raw).to_ascii_lowercase();
        [
            "http://",
            "https://",
            "happ://add/",
            "happ://import/",
            "happ://sub/",
            "happ://crypt",
            "crypt/",
            "crypt2/",
            "crypt3/",
            "crypt4/",
            "crypt5/",
            "v2raytun://import/",
            "v2raytun://add/",
            "v2raytun://crypt/",
            "incy://add/",
            "incy://import/",
            "incy://crypt1/",
            "hiddify://import/",
            "hiddify://add/",
            "clash://install-config",
            "clashmeta://install-config",
            "clash-verge://install-config",
            "mihomo://install-config",
            "flclash://install-config",
            "karing://install-config",
            "sing-box://import-remote-profile",
            "v2rayng://install-config",
            "v2rayng://install-sub",
            "v2rayng://import/",
            "v2rayng://add/",
            "v2rayn://install-config",
            "v2rayn://install-sub",
            "v2rayn://import/",
            "v2rayn://add/",
            "shadowrocket://add/",
            "shadowrocket://import/",
            "streisand://import/",
            "streisand://add/",
            "nekobox://install-config",
            "nekobox://import/",
            "nekobox://add/",
            "amnezia://import/",
            "amnezia://add/",
            "ssconf://",
            "sub://",
        ]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
    }

    pub(crate) const SUBSCRIPTION_UA_COMPAT_SINGBOX: &str =
        "tachyon-core/2.0 (compatible; sing-box 1.14.3)";

    pub(crate) fn normalize_subscription_user_agent(raw: &str) -> String {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
            return String::new();
        }
        match trimmed.to_ascii_lowercase().as_str() {
            "tachyon-core" | "tachyon" | "tachyon-core/2.0" | "sing-box" | "singbox" => {
                Self::SUBSCRIPTION_UA_COMPAT_SINGBOX.to_string()
            }
            "happ" => "Happ/4.6.2".to_string(),
            "v2rayng" => "v2rayNG/2.3.15".to_string(),
            "v2rayn" => "v2rayN/7.12".to_string(),
            "v2raytun" => "v2RayTun/5.18.0".to_string(),
            "incy" => "Incy/1.4.0".to_string(),
            "nekobox" => "NekoBox/1.3.9".to_string(),
            "karing" => "Karing/1.2.0".to_string(),
            "husi" => "Husi/1.0.0".to_string(),
            "mihomo" | "clash" | "clash-meta" | "clash.meta" => "Mihomo/1.19.16".to_string(),
            "flclash" => "FlClash/v0.8.72".to_string(),
            "hiddify" | "hiddifynext" => "HiddifyNext/2.5.7".to_string(),
            "throne" => "Throne/1.4.6".to_string(),
            "mantaray" => "MantaRay/1.0.0".to_string(),
            _ => trimmed.to_string(),
        }
    }

    pub(crate) fn resolve_subscription_hwid_args(
        src: &crate::store::OutboundSource,
    ) -> (bool, Option<String>) {
        let explicit = src.hwid.trim();
        let custom_hwid = (!explicit.is_empty()).then(|| explicit.to_string());
        let send_hwid = src.auto_hwid || custom_hwid.is_some();
        (send_hwid, custom_hwid)
    }

    pub(crate) fn resolve_subscription_user_agent(
        src: &crate::store::OutboundSource,
    ) -> Option<String> {
        let raw = if !src.auto_user_agent {
            &src.user_agent
        } else {
            &src.sub_preferred_user_agent
        };
        let normalized = Self::normalize_subscription_user_agent(raw);
        (!normalized.is_empty()).then_some(normalized)
    }

    /// Build only explicit user-configured custom headers for `tachyon-core subscription fetch -H`.
    /// Default device headers and HWID are managed natively by `tachyon-core` via `--hwid`/`--no-hwid`
    /// so it can downgrade HWID/device headers without leaking extra `X-HWID` headers.
    pub(crate) fn build_core_subscription_custom_headers(
        src: &crate::store::OutboundSource,
    ) -> Vec<(String, String)> {
        let mut headers = Vec::new();
        if !src.accept_language.trim().is_empty() {
            headers.push((
                "Accept-Language".to_string(),
                src.accept_language.trim().to_string(),
            ));
        }
        if src.custom_device_headers {
            for (name, val) in [
                ("x-device-os", src.device_os.trim()),
                ("x-ver-os", src.ver_os.trim()),
                ("x-device-model", src.device_model.trim()),
                ("x-device-locale", src.device_locale.trim()),
                ("x-app-version", src.app_version.trim()),
            ] {
                if !val.is_empty() {
                    headers.push((name.to_string(), val.to_string()));
                }
            }
        }
        headers
    }

    pub async fn curl_fetch_with_options(
        &self,
        url: &str,
        include_headers: bool,
        timeout_secs: u64,
        proxy_url: Option<&str>,
        user_agent: Option<&str>,
    ) -> anyhow::Result<Vec<u8>> {
        self.curl_fetch_with_headers(
            url,
            include_headers,
            timeout_secs,
            proxy_url,
            user_agent,
            &[],
        )
        .await
    }

    pub async fn curl_fetch_with_headers(
        &self,
        url: &str,
        include_headers: bool,
        timeout_secs: u64,
        proxy_url: Option<&str>,
        user_agent: Option<&str>,
        extra_headers: &[(String, String)],
    ) -> anyhow::Result<Vec<u8>> {
        self.curl_fetch_with_headers_policy(
            url,
            include_headers,
            timeout_secs,
            proxy_url,
            user_agent,
            extra_headers,
            false,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn curl_fetch_with_headers_policy(
        &self,
        url: &str,
        include_headers: bool,
        timeout_secs: u64,
        proxy_url: Option<&str>,
        user_agent: Option<&str>,
        extra_headers: &[(String, String)],
        strict_proxy: bool,
    ) -> anyhow::Result<Vec<u8>> {
        let detailed = self
            .curl_fetch_detailed_with_policy(
                url,
                include_headers,
                timeout_secs,
                proxy_url,
                None,
                user_agent,
                extra_headers,
                false,
                strict_proxy,
            )
            .await
            .map_err(|e| anyhow::anyhow!("{}", e.message))?;
        if detailed.status_code >= 400 {
            anyhow::bail!(
                "curl HTTP error (status 22, HTTP {}) for {url}",
                detailed.status_code
            );
        }
        Ok(detailed.raw)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn curl_fetch_detailed(
        &self,
        url: &str,
        include_headers: bool,
        timeout_secs: u64,
        proxy_url: Option<&str>,
        fallback_proxy_url: Option<&str>,
        user_agent: Option<&str>,
        extra_headers: &[(String, String)],
        insecure: bool,
    ) -> Result<CurlFetchResult, CurlFetchError> {
        self.curl_fetch_detailed_with_policy(
            url,
            include_headers,
            timeout_secs,
            proxy_url,
            fallback_proxy_url,
            user_agent,
            extra_headers,
            insecure,
            false,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn curl_fetch_detailed_with_policy(
        &self,
        url: &str,
        include_headers: bool,
        timeout_secs: u64,
        proxy_url: Option<&str>,
        fallback_proxy_url: Option<&str>,
        user_agent: Option<&str>,
        extra_headers: &[(String, String)],
        insecure: bool,
        strict_proxy: bool,
    ) -> Result<CurlFetchResult, CurlFetchError> {
        let max_t = timeout_secs.max(4).to_string();
        let ua = user_agent
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(Self::SUBSCRIPTION_UA_COMPAT_SINGBOX);
        let build_base_args = |inc_hdr: bool, use_compressed: bool| -> Vec<String> {
            let mut a = Vec::with_capacity(18 + extra_headers.len() * 2);
            if inc_hdr {
                a.push("-i".to_string());
            }
            a.extend([
                "-sSL".to_string(),
                "-b".to_string(),
                String::new(),
                "--max-filesize".to_string(),
                "16777216".to_string(),
                "--connect-timeout".to_string(),
                "8".to_string(),
                "--max-time".to_string(),
                max_t.clone(),
                "-A".to_string(),
                ua.to_string(),
            ]);
            if use_compressed {
                a.push("--compressed".to_string());
            }
            if insecure {
                a.push("-k".to_string());
            }
            for (k, v) in extra_headers {
                a.push("-H".to_string());
                if v.is_empty() {
                    a.push(format!("{k}:"));
                } else {
                    a.push(format!("{k}: {v}"));
                }
            }
            a
        };

        let mut last_http_err: Option<(u16, Vec<u8>)> = None;
        let mut last_exit_code: Option<i32> = None;
        let cmd_timeout = Duration::from_secs(timeout_secs.max(4).saturating_add(4));

        let run_curl_with_compressed_fallback =
            |args_comp: Vec<String>, args_plain: Vec<String>| async move {
                let out = Self::run_curl_args(&args_comp, cmd_timeout).await;
                if let Ok(ref res) = out
                    && res.status.code() == Some(2)
                {
                    return Self::run_curl_args(&args_plain, cmd_timeout).await;
                }
                out
            };

        let evaluate_curl_out = |stdout: Vec<u8>,
                                 status: std::process::ExitStatus,
                                 last_http_err: &mut Option<(u16, Vec<u8>)>,
                                 last_exit_code: &mut Option<i32>|
         -> Option<CurlFetchResult> {
            if let Some(code) = status.code()
                && code != 0
            {
                *last_exit_code = Some(code);
            }
            if status.success() && !stdout.is_empty() {
                if include_headers {
                    let (_, _, http_code) = split_http_response_bytes(&stdout);
                    if http_code >= 400 {
                        *last_http_err = Some((http_code, stdout));
                        return None;
                    }
                    return Some(CurlFetchResult {
                        status_code: if http_code == 0 { 200 } else { http_code },
                        raw: stdout,
                    });
                }
                return Some(CurlFetchResult {
                    status_code: 200,
                    raw: stdout,
                });
            }
            None
        };

        if let Some(px) = proxy_url.filter(|s| !s.trim().is_empty()) {
            let mut args_c = build_base_args(include_headers, true);
            let mut args_p = build_base_args(include_headers, false);
            for a in [&mut args_c, &mut args_p] {
                a.push("-x".to_string());
                a.push(px.trim().to_string());
                a.push(url.to_string());
            }
            if let Ok(out) = run_curl_with_compressed_fallback(args_c, args_p).await
                && let Some(res) = evaluate_curl_out(
                    out.stdout,
                    out.status,
                    &mut last_http_err,
                    &mut last_exit_code,
                )
            {
                return Ok(res);
            }
            if strict_proxy {
                let exit_desc = last_exit_code
                    .map(|c| format!(" (curl exit {c})"))
                    .unwrap_or_default();
                return Err(CurlFetchError {
                    exit_code: last_exit_code,
                    message: format!(
                        "strict proxy fetch failed{exit_desc} for {url} (direct fallback disabled)"
                    ),
                });
            }
        } else if strict_proxy {
            return Err(CurlFetchError {
                exit_code: None,
                message: format!(
                    "strict proxy fetch failed for {url}: proxy URL is unavailable (direct fallback disabled)"
                ),
            });
        }

        let resolve_spec_opt = self.resolve_url_host_via_bootstrap_dns(url).await;
        let mut direct_c = build_base_args(include_headers, true);
        let mut direct_p = build_base_args(include_headers, false);
        for a in [&mut direct_c, &mut direct_p] {
            if let Some(ref spec) = resolve_spec_opt {
                a.push("--resolve".to_string());
                a.push(spec.clone());
            }
            a.push(url.to_string());
        }
        if let Ok(out) = run_curl_with_compressed_fallback(direct_c, direct_p).await
            && let Some(res) = evaluate_curl_out(
                out.stdout,
                out.status,
                &mut last_http_err,
                &mut last_exit_code,
            )
        {
            return Ok(res);
        }

        if last_http_err.is_none() {
            for (doh, pin) in [
                ("https://1.1.1.1/dns-query", None),
                ("https://8.8.8.8/dns-query", None),
                (
                    "https://dns.google/dns-query",
                    Some("dns.google:443:8.8.8.8"),
                ),
                (
                    "https://common.dot.dns.yandex.net/dns-query",
                    Some("common.dot.dns.yandex.net:443:77.88.8.8"),
                ),
            ] {
                let mut doh_c = build_base_args(include_headers, true);
                let mut doh_p = build_base_args(include_headers, false);
                for a in [&mut doh_c, &mut doh_p] {
                    if let Some(p) = pin {
                        a.push("--resolve".to_string());
                        a.push(p.to_string());
                    }
                    a.push("--doh-url".to_string());
                    a.push(doh.to_string());
                    a.push(url.to_string());
                }
                if let Ok(out) = run_curl_with_compressed_fallback(doh_c, doh_p).await
                    && let Some(res) = evaluate_curl_out(
                        out.stdout,
                        out.status,
                        &mut last_http_err,
                        &mut last_exit_code,
                    )
                {
                    return Ok(res);
                }
                if last_http_err.is_some() {
                    break;
                }
            }
        }

        if last_http_err.is_none()
            && proxy_url.is_none()
            && let Some(fb_px) = fallback_proxy_url.filter(|s| !s.trim().is_empty())
        {
            let mut px_c = build_base_args(include_headers, true);
            let mut px_p = build_base_args(include_headers, false);
            for a in [&mut px_c, &mut px_p] {
                a.push("-x".to_string());
                a.push(fb_px.trim().to_string());
                a.push(url.to_string());
            }
            if let Ok(out) = run_curl_with_compressed_fallback(px_c, px_p).await
                && let Some(res) = evaluate_curl_out(
                    out.stdout,
                    out.status,
                    &mut last_http_err,
                    &mut last_exit_code,
                )
            {
                return Ok(res);
            }
        }

        if let Some((http_code, raw)) = last_http_err {
            return Ok(CurlFetchResult {
                status_code: http_code,
                raw,
            });
        }
        let exit_desc = last_exit_code
            .map(|c| format!(" (curl exit {c})"))
            .unwrap_or_default();
        Err(CurlFetchError {
            exit_code: last_exit_code,
            message: format!("curl fetch failed{exit_desc} for {url}"),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn curl_post_json_detailed(
        &self,
        url: &str,
        body_bytes: &[u8],
        timeout_secs: u64,
        proxy_url: Option<&str>,
        fallback_proxy_url: Option<&str>,
        user_agent: Option<&str>,
        extra_headers: &[(String, String)],
        insecure: bool,
    ) -> Result<CurlPostResult, CurlFetchError> {
        self.curl_post_json_detailed_with_policy(
            url,
            body_bytes,
            timeout_secs,
            proxy_url,
            fallback_proxy_url,
            user_agent,
            extra_headers,
            insecure,
            false,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn curl_post_json_detailed_with_policy(
        &self,
        url: &str,
        body_bytes: &[u8],
        timeout_secs: u64,
        proxy_url: Option<&str>,
        fallback_proxy_url: Option<&str>,
        user_agent: Option<&str>,
        extra_headers: &[(String, String)],
        insecure: bool,
        strict_proxy: bool,
    ) -> Result<CurlPostResult, CurlFetchError> {
        let trimmed_url = url.trim();
        if trimmed_url.is_empty()
            || trimmed_url.starts_with('-')
            || trimmed_url
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(CurlFetchError {
                exit_code: None,
                message: "invalid URL for POST request".to_string(),
            });
        }
        let max_t = timeout_secs.max(4).to_string();
        let cmd_timeout = Duration::from_secs(timeout_secs.max(4).saturating_add(4));
        let ua = user_agent
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(Self::SUBSCRIPTION_UA_COMPAT_SINGBOX);

        let is_ip_or_local = parse_http_url_host_port(trimmed_url).is_some_and(|(host, _)| {
            host.eq_ignore_ascii_case("localhost") || host.parse::<std::net::IpAddr>().is_ok()
        });

        let build_args = |use_compressed: bool| -> Vec<String> {
            let mut a = Vec::with_capacity(20 + extra_headers.len() * 2);
            a.extend([
                "-i".to_string(),
                "-sS".to_string(),
                "--max-filesize".to_string(),
                "16777216".to_string(),
                "--connect-timeout".to_string(),
                "8".to_string(),
                "--max-time".to_string(),
                max_t.clone(),
                "-X".to_string(),
                "POST".to_string(),
                "-A".to_string(),
                ua.to_string(),
                "--data-binary".to_string(),
                "@-".to_string(),
            ]);
            if use_compressed {
                a.push("--compressed".to_string());
            }
            if insecure {
                a.push("-k".to_string());
            }
            for (k, v) in extra_headers {
                a.push("-H".to_string());
                if v.is_empty() {
                    a.push(format!("{k}:"));
                } else {
                    a.push(format!("{k}: {v}"));
                }
            }
            a
        };

        let run_post_once = |args_comp: Vec<String>, args_plain: Vec<String>| async move {
            let mut cmd = Command::new("curl");
            cmd.args(&args_comp);
            let out = Self::run_command_stdin_output_with_timeout(
                &mut cmd,
                Some(body_bytes),
                cmd_timeout,
            )
            .await;
            if let Ok(ref res) = out
                && res.status.code() == Some(2)
            {
                let mut cmd2 = Command::new("curl");
                cmd2.args(&args_plain);
                return Self::run_command_stdin_output_with_timeout(
                    &mut cmd2,
                    Some(body_bytes),
                    cmd_timeout,
                )
                .await;
            }
            out
        };

        let mut last_exit_code: Option<i32> = None;
        let eval_out = |out: std::process::Output, last_exit_code: &mut Option<i32>| {
            if let Some(code) = out.status.code()
                && code != 0
            {
                *last_exit_code = Some(code);
            }
            if out.status.success() && !out.stdout.is_empty() {
                let (headers, body_slice, http_code) = split_http_response_bytes(&out.stdout);
                if http_code > 0 {
                    return Some(CurlPostResult {
                        status_code: http_code,
                        body: body_slice.to_vec(),
                        retry_after_secs: parse_retry_after_header(&headers),
                    });
                }
            }
            None
        };

        if let Some(px) = proxy_url.filter(|s| !s.trim().is_empty()) {
            let mut ac = build_args(true);
            let mut ap = build_args(false);
            for a in [&mut ac, &mut ap] {
                a.push("-x".to_string());
                a.push(px.trim().to_string());
                a.push("--".to_string());
                a.push(trimmed_url.to_string());
            }
            if let Ok(out) = run_post_once(ac, ap).await
                && let Some(res) = eval_out(out, &mut last_exit_code)
            {
                return Ok(res);
            }
            if strict_proxy {
                let exit_desc = last_exit_code
                    .map(|c| format!(" (curl exit {c})"))
                    .unwrap_or_default();
                return Err(CurlFetchError {
                    exit_code: last_exit_code,
                    message: format!(
                        "strict proxy POST failed{exit_desc} for {trimmed_url} (direct fallback disabled)"
                    ),
                });
            }
        } else if strict_proxy {
            return Err(CurlFetchError {
                exit_code: None,
                message: format!(
                    "strict proxy POST failed for {trimmed_url}: proxy URL is unavailable (direct fallback disabled)"
                ),
            });
        }

        let resolve_spec_opt = if is_ip_or_local {
            None
        } else {
            self.resolve_url_host_via_bootstrap_dns(trimmed_url).await
        };
        let mut dc = build_args(true);
        let mut dp = build_args(false);
        for a in [&mut dc, &mut dp] {
            if let Some(ref spec) = resolve_spec_opt {
                a.push("--resolve".to_string());
                a.push(spec.clone());
            }
            a.push("--".to_string());
            a.push(trimmed_url.to_string());
        }
        if let Ok(out) = run_post_once(dc, dp).await
            && let Some(res) = eval_out(out, &mut last_exit_code)
        {
            return Ok(res);
        }

        if !is_ip_or_local {
            for (doh, pin) in [
                ("https://1.1.1.1/dns-query", None),
                ("https://8.8.8.8/dns-query", None),
                (
                    "https://dns.google/dns-query",
                    Some("dns.google:443:8.8.8.8"),
                ),
                (
                    "https://common.dot.dns.yandex.net/dns-query",
                    Some("common.dot.dns.yandex.net:443:77.88.8.8"),
                ),
            ] {
                let mut ac = build_args(true);
                let mut ap = build_args(false);
                for a in [&mut ac, &mut ap] {
                    if let Some(p) = pin {
                        a.push("--resolve".to_string());
                        a.push(p.to_string());
                    }
                    a.push("--doh-url".to_string());
                    a.push(doh.to_string());
                    a.push("--".to_string());
                    a.push(trimmed_url.to_string());
                }
                if let Ok(out) = run_post_once(ac, ap).await
                    && let Some(res) = eval_out(out, &mut last_exit_code)
                {
                    return Ok(res);
                }
            }
        }

        if proxy_url.is_none()
            && let Some(fb_px) = fallback_proxy_url.filter(|s| !s.trim().is_empty())
        {
            let mut ac = build_args(true);
            let mut ap = build_args(false);
            for a in [&mut ac, &mut ap] {
                a.push("-x".to_string());
                a.push(fb_px.trim().to_string());
                a.push("--".to_string());
                a.push(trimmed_url.to_string());
            }
            if let Ok(out) = run_post_once(ac, ap).await
                && let Some(res) = eval_out(out, &mut last_exit_code)
            {
                return Ok(res);
            }
            if strict_proxy {
                let exit_desc = last_exit_code
                    .map(|c| format!(" (curl exit {c})"))
                    .unwrap_or_default();
                return Err(CurlFetchError {
                    exit_code: last_exit_code,
                    message: format!(
                        "strict proxy POST failed{exit_desc} for {trimmed_url} (direct fallback disabled)"
                    ),
                });
            }
        } else if strict_proxy {
            return Err(CurlFetchError {
                exit_code: None,
                message: format!(
                    "strict proxy POST failed for {trimmed_url}: proxy URL is unavailable (direct fallback disabled)"
                ),
            });
        }

        let exit_desc = last_exit_code
            .map(|c| format!(" (curl exit {c})"))
            .unwrap_or_default();
        Err(CurlFetchError {
            exit_code: last_exit_code,
            message: format!("curl POST failed{exit_desc} for {trimmed_url}"),
        })
    }

    pub async fn has_spawned_child(&self) -> bool {
        self.proc.lock().await.is_some()
    }

    #[cfg(feature = "switch-history")]
    pub(crate) fn enable_switch_history(&self) {
        self.switch_history
            .get_or_init(|| Arc::new(SwitchRecorder::spawn(crate::switch_history::path())));
    }

    #[cfg(feature = "switch-history")]
    pub(crate) fn switch_history_stats(&self) -> Option<crate::switch_history::RecorderStats> {
        self.switch_history.get().map(|r| r.stats())
    }

    #[cfg(feature = "switch-history")]
    pub(super) fn switch_history_core(&self) -> Option<(u32, u64)> {
        let live = self.state.live.try_read().ok()?;
        let identity = live.core_identity.as_ref()?;
        Some((identity.pid, identity.starttime_ticks))
    }

    #[cfg(feature = "switch-history")]
    pub(super) async fn clash_request_raw_internal(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
    ) -> anyhow::Result<(
        String,
        Option<(Arc<SwitchRecorder>, SwitchSource, (u32, u64))>,
        Option<Arc<SwitchGroups>>,
        Option<Instant>,
    )> {
        struct ClashConfig {
            path: String,
            mtime: u128,
            epoch: u64,
            addr: String,
            secret: String,
            groups: Arc<SwitchGroups>,
        }
        static CACHED_CLASH_CRED: std::sync::Mutex<Option<ClashConfig>> =
            std::sync::Mutex::new(None);
        let cur_epoch = CLASH_CRED_EPOCH.load(Ordering::Acquire);

        let observer = self.switch_history.get().map(Arc::clone);
        let source = match (method, path) {
            ("GET", "/proxies") => Some(SwitchSource::ClashProxies),
            ("GET", "/tachyon/failover") => Some(SwitchSource::CoreFailover),
            _ => None,
        };
        let observation = observer
            .as_ref()
            .zip(source)
            .and_then(|(observer, source)| {
                Some((Arc::clone(observer), source, self.switch_history_core()?))
            });
        let mut switch_groups = None;

        let (mut addr, mut secret, cfg_path, eff_path) = {
            let d = self.state.data.read().await;
            (
                d.settings.clash_api_addr.clone(),
                d.settings.clash_api_secret.clone(),
                d.settings.core_config_path.clone(),
                Self::effective_core_config_path_for(&self.state, &d.settings),
            )
        };
        let mut candidates = vec![eff_path];
        for p in Self::candidate_runtime_core_config_paths(&cfg_path) {
            if !candidates.contains(&p) {
                candidates.push(p);
            }
        }
        for candidate_path in &candidates {
            let candidate_cfg = candidate_path.to_string_lossy();
            if let Ok(meta) = std::fs::metadata(candidate_path) {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                if let Ok(guard) = CACHED_CLASH_CRED.lock()
                    && let Some(cached) = guard.as_ref()
                    && cached.epoch == cur_epoch
                    && cached.path == candidate_cfg.as_ref()
                    && cached.mtime == mtime
                    && !cached.addr.is_empty()
                {
                    addr = cached.addr.clone();
                    secret = cached.secret.clone();
                    if observation.is_some() {
                        switch_groups = Some(Arc::clone(&cached.groups));
                    }
                    break;
                }
                if let Ok(raw_cfg) = std::fs::read_to_string(candidate_path)
                    && let Some(val) = crate::yaml_codec::parse_json_or_yaml(&raw_cfg)
                    && let Some((raw_ext, raw_sec)) = crate::yaml_codec::extract_clash_api(&val)
                {
                    let found_addr = if let Some(port) = raw_ext.strip_prefix("0.0.0.0:") {
                        format!("127.0.0.1:{port}")
                    } else if let Some(port) = raw_ext.strip_prefix("[::]:") {
                        format!("127.0.0.1:{port}")
                    } else if let Some(port) = raw_ext.strip_prefix(':') {
                        format!("127.0.0.1:{port}")
                    } else if !raw_ext.is_empty() {
                        raw_ext.to_string()
                    } else {
                        addr.clone()
                    };
                    let found_sec = raw_sec.to_string();
                    addr = found_addr.clone();
                    secret = found_sec.clone();
                    if let Ok(mut guard) = CACHED_CLASH_CRED.lock() {
                        let groups = Arc::new(if observer.is_some() {
                            SwitchGroups::from_config(&val)
                        } else {
                            SwitchGroups::default()
                        });
                        if observation.is_some() {
                            switch_groups = Some(Arc::clone(&groups));
                        }
                        *guard = Some(ClashConfig {
                            path: candidate_cfg.into_owned(),
                            mtime,
                            epoch: cur_epoch,
                            addr: found_addr,
                            secret: found_sec,
                            groups,
                        });
                    }
                    break;
                }
            }
        }
        let started = observation.as_ref().map(|_| Instant::now());
        let mut stream =
            tokio::time::timeout(Duration::from_secs(2), TcpStream::connect(&addr)).await??;
        let _ = stream.set_nodelay(true);
        let body_bytes = body.unwrap_or("").as_bytes();
        let auth_hdr = if secret.is_empty() {
            String::new()
        } else {
            format!("Authorization: Bearer {secret}\r\n")
        };
        let req = format!(
            "{method} {path} HTTP/1.0\r\nHost: {addr}\r\n{auth_hdr}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body_bytes.len()
        );
        stream.write_all(req.as_bytes()).await?;
        if !body_bytes.is_empty() {
            stream.write_all(body_bytes).await?;
        }
        const MAX_CLASH_RESPONSE_BYTES: usize = 16 * 1024 * 1024;
        let mut buf = Vec::with_capacity(65536);
        let mut chunk = [0u8; 16384];
        let mut expected_total: Option<usize> = None;
        let read_fut = async {
            loop {
                let n = stream.read(&mut chunk).await?;
                if n == 0 {
                    break;
                }
                if buf.len().saturating_add(n) > MAX_CLASH_RESPONSE_BYTES {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "clash response exceeds 16 MiB limit",
                    ));
                }
                buf.extend_from_slice(&chunk[..n]);
                if expected_total.is_none()
                    && let Some(hdr_end) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                {
                    let body_start = hdr_end + 4;
                    let hdr_str = String::from_utf8_lossy(&buf[..hdr_end]);
                    let status_code = hdr_str
                        .lines()
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .and_then(|code| code.parse::<u16>().ok())
                        .unwrap_or(200);
                    if status_code == 204 || status_code == 304 || (100..200).contains(&status_code)
                    {
                        expected_total = Some(body_start);
                    } else {
                        for line in hdr_str.lines() {
                            if let Some((k, v)) = line.split_once(':')
                                && k.trim().eq_ignore_ascii_case("content-length")
                                && let Ok(cl) = v.trim().parse::<usize>()
                            {
                                let total = body_start.saturating_add(cl);
                                if total > MAX_CLASH_RESPONSE_BYTES {
                                    return Err(std::io::Error::new(
                                        std::io::ErrorKind::InvalidData,
                                        "clash response Content-Length exceeds 16 MiB limit",
                                    ));
                                }
                                expected_total = Some(total);
                                break;
                            }
                        }
                    }
                }
                if let Some(exp) = expected_total
                    && buf.len() >= exp
                {
                    break;
                }
            }
            Ok::<(), std::io::Error>(())
        };
        let read_timeout = clash_request_read_timeout(method, path, body);
        tokio::time::timeout(read_timeout, read_fut).await??;
        let raw = String::from_utf8_lossy(&buf);
        let (head_part, json_part) = raw.split_once("\r\n\r\n").unwrap_or(("", "{}"));
        let status_code = head_part
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .unwrap_or(200);
        if status_code >= 400 {
            anyhow::bail!(
                "clash api {method} {path} returned HTTP {status_code}: {}",
                json_part.trim()
            );
        }
        let trimmed = json_part.trim();
        let raw_body = if trimmed.is_empty() {
            "{}".to_string()
        } else {
            trimmed.to_string()
        };
        Ok((raw_body, observation, switch_groups, started))
    }

    #[cfg(not(feature = "switch-history"))]
    pub(super) async fn clash_request_raw_internal(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
    ) -> anyhow::Result<String> {
        struct ClashConfig {
            path: String,
            mtime: u128,
            epoch: u64,
            addr: String,
            secret: String,
        }
        static CACHED_CLASH_CRED: std::sync::Mutex<Option<ClashConfig>> =
            std::sync::Mutex::new(None);
        let cur_epoch = CLASH_CRED_EPOCH.load(Ordering::Acquire);

        let (mut addr, mut secret, cfg_path, eff_path) = {
            let d = self.state.data.read().await;
            (
                d.settings.clash_api_addr.clone(),
                d.settings.clash_api_secret.clone(),
                d.settings.core_config_path.clone(),
                Self::effective_core_config_path_for(&self.state, &d.settings),
            )
        };
        let mut candidates = vec![eff_path];
        for p in Self::candidate_runtime_core_config_paths(&cfg_path) {
            if !candidates.contains(&p) {
                candidates.push(p);
            }
        }
        for candidate_path in &candidates {
            let candidate_cfg = candidate_path.to_string_lossy();
            if let Ok(meta) = std::fs::metadata(candidate_path) {
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos())
                    .unwrap_or(0);
                if let Ok(guard) = CACHED_CLASH_CRED.lock()
                    && let Some(cached) = guard.as_ref()
                    && cached.epoch == cur_epoch
                    && cached.path == candidate_cfg.as_ref()
                    && cached.mtime == mtime
                    && !cached.addr.is_empty()
                {
                    addr = cached.addr.clone();
                    secret = cached.secret.clone();
                    break;
                }
                if let Ok(raw_cfg) = std::fs::read_to_string(candidate_path)
                    && let Some(val) = crate::yaml_codec::parse_json_or_yaml(&raw_cfg)
                    && let Some((raw_ext, raw_sec)) = crate::yaml_codec::extract_clash_api(&val)
                {
                    let found_addr = if let Some(port) = raw_ext.strip_prefix("0.0.0.0:") {
                        format!("127.0.0.1:{port}")
                    } else if let Some(port) = raw_ext.strip_prefix("[::]:") {
                        format!("127.0.0.1:{port}")
                    } else if let Some(port) = raw_ext.strip_prefix(':') {
                        format!("127.0.0.1:{port}")
                    } else if !raw_ext.is_empty() {
                        raw_ext.to_string()
                    } else {
                        addr.clone()
                    };
                    let found_sec = raw_sec.to_string();
                    addr = found_addr.clone();
                    secret = found_sec.clone();
                    if let Ok(mut guard) = CACHED_CLASH_CRED.lock() {
                        *guard = Some(ClashConfig {
                            path: candidate_cfg.into_owned(),
                            mtime,
                            epoch: cur_epoch,
                            addr: found_addr,
                            secret: found_sec,
                        });
                    }
                    break;
                }
            }
        }
        let mut stream =
            tokio::time::timeout(Duration::from_secs(2), TcpStream::connect(&addr)).await??;
        let _ = stream.set_nodelay(true);
        let body_bytes = body.unwrap_or("").as_bytes();
        let auth_hdr = if secret.is_empty() {
            String::new()
        } else {
            format!("Authorization: Bearer {secret}\r\n")
        };
        let req = format!(
            "{method} {path} HTTP/1.0\r\nHost: {addr}\r\n{auth_hdr}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body_bytes.len()
        );
        stream.write_all(req.as_bytes()).await?;
        if !body_bytes.is_empty() {
            stream.write_all(body_bytes).await?;
        }
        let _ = stream.shutdown().await;
        let mut buf = Vec::with_capacity(8192);
        let read_fut = async {
            let mut chunk = [0u8; 4096];
            loop {
                let n = stream.read(&mut chunk).await?;
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() > 2 * 1024 * 1024 {
                    break;
                }
            }
            Ok::<(), std::io::Error>(())
        };
        let read_timeout = clash_request_read_timeout(method, path, body);
        tokio::time::timeout(read_timeout, read_fut).await??;
        let raw = String::from_utf8_lossy(&buf);
        let (head_part, json_part) = raw.split_once("\r\n\r\n").unwrap_or(("", "{}"));
        let status_code = head_part
            .lines()
            .next()
            .and_then(|line| line.split_whitespace().nth(1))
            .and_then(|code| code.parse::<u16>().ok())
            .unwrap_or(200);
        if status_code >= 400 {
            anyhow::bail!(
                "clash api {method} {path} returned HTTP {status_code}: {}",
                json_part.trim()
            );
        }
        let trimmed = json_part.trim();
        let raw_body = if trimmed.is_empty() {
            "{}".to_string()
        } else {
            trimmed.to_string()
        };
        Ok(raw_body)
    }

    /// Perform an HTTP/1.1 request against the local `tachyon-core` Clash API and return the raw JSON string.
    pub async fn clash_request_raw(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
    ) -> anyhow::Result<String> {
        #[cfg(not(feature = "switch-history"))]
        {
            return self.clash_request_raw_internal(method, path, body).await;
        }
        #[cfg(feature = "switch-history")]
        {
            let (raw_body, observation, switch_groups, started) =
                self.clash_request_raw_internal(method, path, body).await?;
            if let (Some((recorder, source, identity)), Some(groups), Some(started)) =
                (observation, switch_groups, started)
                && self.switch_history_core() == Some(identity)
            {
                let raw_clone = raw_body.clone();
                let state_clone = Arc::clone(&self.state);
                tokio::task::spawn_blocking(move || {
                    if let Ok(result) = serde_json::from_str::<Value>(&raw_clone) {
                        let still_same = state_clone.live.try_read().ok().and_then(|live| {
                            live.core_identity
                                .as_ref()
                                .map(|id| (id.pid, id.starttime_ticks))
                        }) == Some(identity);
                        if still_same {
                            recorder.observe(groups, identity, started, source, &result);
                        }
                    }
                });
            }
            Ok(raw_body)
        }
    }

    /// Perform an HTTP/1.1 request against the local `tachyon-core` Clash API.
    pub async fn clash_request(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
    ) -> anyhow::Result<Value> {
        #[cfg(not(feature = "switch-history"))]
        {
            let raw_body = self.clash_request_raw_internal(method, path, body).await?;
            Ok(serde_json::from_str::<Value>(&raw_body).unwrap_or_else(|_| json!({})))
        }
        #[cfg(feature = "switch-history")]
        {
            let (raw_body, observation, switch_groups, started) =
                self.clash_request_raw_internal(method, path, body).await?;
            let result = serde_json::from_str::<Value>(&raw_body).unwrap_or_else(|_| json!({}));
            if let (Some((recorder, source, identity)), Some(groups), Some(started)) =
                (observation, switch_groups, started)
                && self.switch_history_core() == Some(identity)
            {
                recorder.observe(groups, identity, started, source, &result);
            }
            Ok(result)
        }
    }

    pub(crate) async fn push_ebpf_policy_body(&self, body: &str) -> anyhow::Result<Value> {
        let res = self
            .clash_request("PUT", "/tachyon/ebpf/policy", Some(body))
            .await?;
        let hash = crate::crypto_gen::sha256_bytes_hex(body.as_bytes());
        self.watchdog.lock().await.last_ebpf_mac_policy_hash = hash;
        Ok(res)
    }

    /// Push the current store's compiled eBPF TC policy straight into `tachyon-core`
    /// BPF maps in RAM via `PUT /tachyon/ebpf/policy` without regenerating nftables.
    pub async fn sync_ebpf_policy_live(
        &self,
        store: &crate::store::RouterStoreData,
        wan6_available: bool,
    ) -> anyhow::Result<Value> {
        let ipv6_active =
            crate::store::resolve_effective_ipv6_state(&store.settings, wan6_available).is_active();
        let policy = net_stack::build_ebpf_policy_json(store, ipv6_active);
        let body = serde_json::to_string(&policy)?;
        self.push_ebpf_policy_body(&body).await
    }

    /// Check live `/tachyon/ebpf/status` after core start/reload and restore classic
    /// TProxy nftables rules if `tachyon-core` had to fall back to `fallback_tproxy`.
    pub async fn reconcile_ebpf_runtime_fallback(&self, store: &crate::store::RouterStoreData) {
        self.reconcile_ebpf_runtime_fallback_with_attempts(store, 5)
            .await;
    }

    pub(super) async fn reconcile_ebpf_runtime_fallback_periodic(
        &self,
        store: &crate::store::RouterStoreData,
    ) {
        self.reconcile_ebpf_runtime_fallback_with_attempts(store, 1)
            .await;
    }

    pub(super) async fn reconcile_ebpf_runtime_fallback_with_attempts(
        &self,
        store: &crate::store::RouterStoreData,
        max_attempts: usize,
    ) {
        if store.settings.proxy_mode != "ebpf" || !store.settings.ebpf_auto_fallback_tproxy {
            net_stack::set_ebpf_runtime_fallback_active(false);
            return;
        }
        let attempts = max_attempts.max(1);
        let mut status_opt = None;
        for attempt in 0..attempts {
            if let Ok(status) = self
                .clash_request("GET", "/tachyon/ebpf/status", None)
                .await
            {
                let active = status
                    .get("active")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let fallback_active = status
                    .get("fallback_active")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                status_opt = Some(status);
                if active || fallback_active || attempt + 1 == attempts {
                    break;
                }
            } else if attempt + 1 == attempts {
                break;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        let Some(status) = status_opt else {
            return;
        };
        let active = status
            .get("active")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let fallback_active = status
            .get("fallback_active")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !fallback_active && active {
            if net_stack::ebpf_runtime_fallback_active() {
                net_stack::set_ebpf_runtime_fallback_active(false);
                if boxed_fut(|| net_stack::apply_network_stack(store))
                    .await
                    .is_ok()
                {
                    *self.last_net_stack_fingerprint.lock().await = None;
                    self.state.live.write().await.push_event(
                        "info",
                        "net_stack",
                        "eBPF TC runtime active; restored eBPF network stack",
                    );
                }
            }
            return;
        }
        let prev_fallback = net_stack::ebpf_runtime_fallback_active();
        net_stack::set_ebpf_runtime_fallback_active(true);
        if prev_fallback && net_stack::check_nft_table_active_for_mode("ebpf").await {
            return;
        }
        let reason = status
            .get("fallback_reason")
            .and_then(Value::as_str)
            .unwrap_or("eBPF TC runtime inactive");
        eprintln!(
            "[tachyon] tachyon-core eBPF TC fell back to TProxy ({reason}); applying TProxy nftables fallback"
        );
        match boxed_fut(|| net_stack::apply_tproxy_fallback_network_stack(store)).await {
            Ok(()) => {
                *self.last_net_stack_fingerprint.lock().await = None;
                self.state.live.write().await.push_event(
                    "warn",
                    "net_stack",
                    &format!(
                        "eBPF TC runtime fell back to TProxy ({reason}); restored TProxy nftables rules"
                    ),
                );
            }
            Err(e) => {
                eprintln!("[tachyon] apply_tproxy_fallback_network_stack failed: {e:#}");
                self.state.live.write().await.push_event(
                    "error",
                    "net_stack",
                    &format!("Failed to restore TProxy nftables after eBPF fallback: {e:#}"),
                );
            }
        }
    }

    /// Resolve live Clash API endpoint `(host:port, secret)` from runtime config or store settings.
    pub async fn resolve_clash_endpoint(&self) -> (String, String) {
        let (mut addr, mut secret, cfg_path, eff_path) = {
            let d = self.state.data.read().await;
            (
                d.settings.clash_api_addr.clone(),
                d.settings.clash_api_secret.clone(),
                d.settings.core_config_path.clone(),
                Self::effective_core_config_path_for(&self.state, &d.settings),
            )
        };
        let mut candidates = vec![eff_path];
        for p in Self::candidate_runtime_core_config_paths(&cfg_path) {
            if !candidates.contains(&p) {
                candidates.push(p);
            }
        }
        for candidate_path in &candidates {
            if let Ok(raw_cfg) = std::fs::read_to_string(candidate_path)
                && let Some(val) = crate::yaml_codec::parse_json_or_yaml(&raw_cfg)
                && let Some((raw_ext, raw_sec)) = crate::yaml_codec::extract_clash_api(&val)
            {
                if let Some(port) = raw_ext.strip_prefix("0.0.0.0:") {
                    addr = format!("127.0.0.1:{port}");
                } else if let Some(port) = raw_ext.strip_prefix("[::]:") {
                    addr = format!("127.0.0.1:{port}");
                } else if let Some(port) = raw_ext.strip_prefix(':') {
                    addr = format!("127.0.0.1:{port}");
                } else if !raw_ext.is_empty() {
                    addr = raw_ext.to_string();
                }
                secret = raw_sec.to_string();
                break;
            }
        }
        (addr, secret)
    }

    pub async fn get_core_health(&self) -> anyhow::Result<Value> {
        self.clash_request("GET", "/tachyon/health", None).await
    }

    pub(crate) fn build_core_anomalies_query_path(
        min_failures: Option<u32>,
        ports: &[u16],
        network: Option<&str>,
    ) -> String {
        let mut params: Vec<String> = Vec::new();
        if let Some(min_f) = min_failures {
            params.push(format!("min_failures={min_f}"));
        }
        if !ports.is_empty() {
            let joined: Vec<String> = ports.iter().map(|p| p.to_string()).collect();
            params.push(format!("ports={}", joined.join(",")));
        }
        if let Some(net) = network.map(str::trim).filter(|s| !s.is_empty()) {
            params.push(format!("network={}", encode_query_component(net)));
        }
        if params.is_empty() {
            "/tachyon/anomalies".to_string()
        } else {
            format!("/tachyon/anomalies?{}", params.join("&"))
        }
    }

    pub async fn get_core_anomalies(&self) -> anyhow::Result<Value> {
        self.get_core_anomalies_filtered(None, &[], None).await
    }

    pub async fn get_core_anomalies_filtered(
        &self,
        min_failures: Option<u32>,
        ports: &[u16],
        network: Option<&str>,
    ) -> anyhow::Result<Value> {
        let path = Self::build_core_anomalies_query_path(min_failures, ports, network);
        let raw = self.clash_request("GET", &path, None).await?;
        let blocked_tags = {
            let d = self.state.data.read().await;
            collect_blocked_outbound_tags(&d)
        };
        Ok(filter_anomalies_payload(raw, &blocked_tags))
    }

    pub async fn get_core_recent_logs(&self, level: &str, limit: usize) -> anyhow::Result<Value> {
        let lvl = encode_query_component(level);
        let path = format!("/tachyon/logs/recent?level={lvl}&limit={limit}");
        self.clash_request("GET", &path, None).await
    }

    pub async fn get_core_config_state(&self) -> anyhow::Result<Value> {
        self.clash_request("GET", "/tachyon/config-state", None)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build_core_flight_query_path(
        only_failed: bool,
        outbound: Option<&str>,
        inbound: Option<&str>,
        host: Option<&str>,
        auth_user: Option<&str>,
        since_ms: Option<u64>,
        limit: usize,
        include_blocked: Option<bool>,
        exclude_outbound: &[&str],
    ) -> String {
        let mut path = format!("/tachyon/flight?only_failed={only_failed}&limit={limit}");
        for (key, val) in [
            ("outbound", outbound),
            ("inbound", inbound),
            ("host", host),
            ("auth_user", auth_user),
        ] {
            if let Some(v) = val.map(str::trim).filter(|s| !s.is_empty()) {
                path.push('&');
                path.push_str(key);
                path.push('=');
                path.push_str(&encode_query_component(v));
            }
        }
        if let Some(ts) = since_ms.filter(|&v| v > 0) {
            path.push_str(&format!("&since_ms={ts}"));
        }
        if let Some(inc) = include_blocked {
            path.push_str(&format!("&include_blocked={inc}"));
        }
        let clean_exclude: Vec<String> = exclude_outbound
            .iter()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .map(encode_query_component)
            .collect();
        if !clean_exclude.is_empty() {
            path.push_str("&exclude_outbound=");
            path.push_str(&clean_exclude.join(","));
        }
        path
    }

    pub async fn get_core_flight_filtered(
        &self,
        only_failed: bool,
        outbound: Option<&str>,
        limit: usize,
    ) -> anyhow::Result<Value> {
        self.get_core_flight_query(only_failed, outbound, None, None, None, None, limit)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn get_core_flight_query(
        &self,
        only_failed: bool,
        outbound: Option<&str>,
        inbound: Option<&str>,
        host: Option<&str>,
        auth_user: Option<&str>,
        since_ms: Option<u64>,
        limit: usize,
    ) -> anyhow::Result<Value> {
        self.get_core_flight_query_with_options(
            only_failed,
            outbound,
            inbound,
            host,
            auth_user,
            since_ms,
            limit,
            None,
            &[],
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn get_core_flight_query_with_options(
        &self,
        only_failed: bool,
        outbound: Option<&str>,
        inbound: Option<&str>,
        host: Option<&str>,
        auth_user: Option<&str>,
        since_ms: Option<u64>,
        limit: usize,
        include_blocked: Option<bool>,
        exclude_outbound: &[&str],
    ) -> anyhow::Result<Value> {
        let path = Self::build_core_flight_query_path(
            only_failed,
            outbound,
            inbound,
            host,
            auth_user,
            since_ms,
            limit,
            include_blocked,
            exclude_outbound,
        );
        self.clash_request("GET", &path, None).await
    }

    pub async fn flush_core_dns(&self, scope: &str) -> anyhow::Result<Value> {
        let body = json!({ "scope": scope }).to_string();
        self.clash_request("POST", "/tachyon/dns/flush", Some(&body))
            .await
    }

    pub async fn reset_core_outbound(
        &self,
        tag: &str,
        close_sessions: bool,
        stalled_only_ms: Option<u64>,
    ) -> anyhow::Result<Value> {
        let mut obj = json!({
            "tag": tag,
            "close_sessions": close_sessions,
        });
        if let Some(ms) = stalled_only_ms
            && let Some(map) = obj.as_object_mut()
        {
            map.set_val("stalled_only_ms", json!(ms));
        }
        self.clash_request("POST", "/tachyon/outbound/reset", Some(&obj.to_string()))
            .await
    }

    pub async fn kick_core_filtered(
        &self,
        inbound: Option<&str>,
        user: Option<&str>,
        outbound: Option<&str>,
        only_stalled_ms: Option<u64>,
    ) -> anyhow::Result<Value> {
        let mut obj = serde_json::Map::new();
        if let Some(v) = inbound.filter(|s| !s.is_empty()) {
            obj.set_val("inbound", json!(v));
        }
        if let Some(v) = user.filter(|s| !s.is_empty()) {
            obj.set_val("user", json!(v));
        }
        if let Some(v) = outbound.filter(|s| !s.is_empty()) {
            obj.set_val("outbound", json!(v));
        }
        if let Some(ms) = only_stalled_ms {
            obj.set_val("only_stalled_ms", json!(ms));
        }
        self.clash_request(
            "POST",
            "/tachyon/kick",
            Some(&Value::Object(obj).to_string()),
        )
        .await
    }

    /// Dry-run hot-reload feasibility (`POST /tachyon/reload-plan`).
    pub async fn plan_core_reload(&self, body: &str) -> anyhow::Result<Value> {
        self.clash_request("POST", "/tachyon/reload-plan", Some(body))
            .await
    }

    /// Preview whether applying the current store will be `noop`, `in_place` (zero-downtime), or `restart_required`.
    #[inline(never)]
    pub async fn preview_reload_plan_for_store(
        &self,
        store: &crate::store::RouterStoreData,
    ) -> Value {
        struct TempDirGuard(std::path::PathBuf);
        impl Drop for TempDirGuard {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        static PREVIEW_SEQ: PortableAtomicU64 = PortableAtomicU64::new(0);
        let seq = PREVIEW_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let preview_rulesets_dir = std::env::temp_dir().join(format!(
            "tachyon-reload-plan-rulesets-{}-{seq}",
            std::process::id()
        ));
        let _preview_guard = TempDirGuard(preview_rulesets_dir.clone());
        let mut preview_store = store.clone();
        preview_store.settings.rulesets_dir = preview_rulesets_dir.to_string_lossy().into_owned();
        let wan6 = crate::store::probe_wan6_runtime_state();
        boxed_fut(|| self.resolve_uncached_sources_via_core(&mut preview_store)).await;
        let store = &preview_store;
        let (mut cfg_val, _) =
            boxed_fut(|| self.compile_or_safe_minimal_with_wan6(store, Some(wan6.wan6_available)))
                .await;
        let target_path = Self::effective_core_config_path_for(&self.state, &store.settings);
        let body = if crate::store::is_yaml_store_path(&target_path) {
            let v1 = match crate::yaml_codec::compile_legacy_ir_to_tachyon_v1_with_overlay(
                &cfg_val,
                &store.settings.core_overlay_path,
            ) {
                Ok(v) => v,
                Err(e) => {
                    eprintln!("[tachyon] overlay apply skipped in reload-plan: {e:#}");
                    crate::yaml_codec::migrate_legacy_json_to_tachyon_v1(&cfg_val)
                }
            };
            json!({
                "path": target_path.to_string_lossy(),
                "payload": crate::yaml_codec::to_yaml_string(&v1),
            })
            .to_string()
        } else {
            if let Err(e) = crate::yaml_codec::apply_overlay_file_to_value(
                &mut cfg_val,
                &store.settings.core_overlay_path,
            ) {
                eprintln!("[tachyon] overlay apply skipped in reload-plan: {e:#}");
            }
            json!({
                "path": target_path.to_string_lossy(),
                "config": cfg_val,
            })
            .to_string()
        };
        let (mut core_running, mut current_digest) = {
            let live = self.state.live.read().await;
            (live.core_running, live.applied_config_digest.clone())
        };
        let static_plan = crate::transaction::analyze_config_plan(store);
        let mut probed_config_state = false;
        if !core_running {
            probed_config_state = true;
            if let Ok(cs) = boxed_fut(|| self.get_core_config_state()).await {
                let ready = cs
                    .get("ready")
                    .or_else(|| cs.pointer("/config_state/ready"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let live_digest = cs
                    .get("digest")
                    .or_else(|| cs.pointer("/config_state/digest"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                if ready || !live_digest.is_empty() {
                    core_running = true;
                }
                if current_digest.is_empty() && !live_digest.is_empty() {
                    current_digest = live_digest.to_string();
                }
            }
        }
        if let Ok(mut plan) = boxed_fut(|| self.plan_core_reload(&body)).await {
            let mode = plan
                .get("mode")
                .and_then(Value::as_str)
                .unwrap_or("in_place")
                .to_string();
            let in_place = plan
                .get("in_place")
                .and_then(Value::as_bool)
                .unwrap_or_else(|| mode != "restart_required");
            if let Some(obj) = plan.as_object_mut() {
                obj.set_bool("ok", true);
                obj.set_bool("core_running", true);
                obj.insert(
                    "zero_downtime".into(),
                    json!(in_place || mode == "noop" || mode == "in_place"),
                );
                if !current_digest.is_empty()
                    && obj
                        .get("current_digest")
                        .and_then(Value::as_str)
                        .is_none_or(|s| s.trim().is_empty())
                {
                    obj.set_val("current_digest", json!(current_digest));
                }
                obj.set_val("static_plan", json!(static_plan));
            }
            return plan;
        }
        if core_running
            && current_digest.is_empty()
            && !probed_config_state
            && let Ok(cs) = boxed_fut(|| self.get_core_config_state()).await
        {
            let live_digest = cs
                .get("digest")
                .or_else(|| cs.pointer("/config_state/digest"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if !live_digest.is_empty() {
                current_digest = live_digest.to_string();
            }
        }
        let candidate_digest = crate::watchdog::compute_config_digest(&cfg_val);
        let changed = current_digest.is_empty() || current_digest != candidate_digest;
        json!({
            "ok": true,
            "core_running": core_running,
            "mode": if !core_running { "stopped" } else if !changed { "noop" } else { "in_place" },
            "in_place": core_running,
            "zero_downtime": core_running && !changed,
            "changed": changed,
            "current_digest": current_digest,
            "candidate_digest": candidate_digest,
            "reasons": [],
            "changed_sections": [],
            "static_plan": static_plan,
        })
    }

    /// Query active Clash mode and full `mode-list` (including custom slugs) via `GET /configs`.
    pub async fn get_clash_mode_info(&self) -> Value {
        let (stored_mode, mut configured_modes) = {
            let d = self.state.data.read().await;
            let mut modes: Vec<String> = vec![
                "rule".to_string(),
                "global".to_string(),
                "direct".to_string(),
            ];
            let push_m = |list: &mut Vec<String>, s: &str| {
                let t = s.trim();
                if !t.is_empty() && !list.iter().any(|x| x.eq_ignore_ascii_case(t)) {
                    list.push(t.to_string());
                }
            };
            push_m(&mut modes, &d.settings.clash_mode);
            for sec in &d.sections {
                for m in &sec.clash_modes {
                    push_m(&mut modes, m);
                }
            }
            for cond in &d.conditions {
                for m in &cond.clash_modes {
                    push_m(&mut modes, m);
                }
            }
            (
                if d.settings.clash_mode.trim().is_empty() {
                    "rule".to_string()
                } else {
                    d.settings.clash_mode.trim().to_string()
                },
                modes,
            )
        };
        if let Ok(cfg) = self.clash_request("GET", "/configs", None).await {
            let live_mode = cfg
                .get("mode")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .unwrap_or_else(|| stored_mode.clone());
            if let Some(arr) = cfg.get("mode-list").and_then(Value::as_array) {
                for v in arr {
                    if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty())
                        && !configured_modes.iter().any(|x| x.eq_ignore_ascii_case(s))
                    {
                        configured_modes.push(s.to_string());
                    }
                }
            }
            return json!({
                "ok": true,
                "mode": live_mode,
                "mode_list": configured_modes,
                "live": true,
            });
        }
        json!({
            "ok": true,
            "mode": stored_mode,
            "mode_list": configured_modes,
            "live": false,
        })
    }

    /// Instantly switch `clash_mode` via `PATCH /configs` without restarting or regenerating config.
    pub async fn set_clash_mode(&self, mode: &str) -> anyhow::Result<Value> {
        let slug = mode.trim();
        if slug.is_empty() {
            anyhow::bail!("clash mode cannot be empty");
        }
        let core_running = { self.state.live.read().await.core_running };
        if core_running {
            let payload = json!({ "mode": slug }).to_string();
            self.clash_request("PATCH", "/configs", Some(&payload))
                .await?;
        }
        {
            let mut d = self.state.data.write().await;
            d.settings.clash_mode = slug.to_string();
        }
        let _ = self.state.save().await;
        let cur = self.state.data.read().await.clone();
        crate::ubus_bridge::sync_from_store_to_json_and_cache(&cur);
        Ok(json!({
            "ok": true,
            "mode": slug,
            "live": core_running,
        }))
    }

    /// Fetch raw Prometheus metrics text from `tachyon-core` (`GET /metrics`).
    pub async fn get_core_metrics(&self) -> anyhow::Result<String> {
        self.clash_request_raw("GET", "/metrics", None).await
    }

    /// Fetch an outbound share URI directly from `tachyon-core` (`GET /proxies/{name}/link`).
    pub async fn get_proxy_link(&self, tag: &str) -> anyhow::Result<Value> {
        let clean = tag.trim();
        if clean.is_empty() {
            anyhow::bail!("proxy tag is required");
        }
        let encoded = crate::store::url_encode_component(clean);
        self.clash_request("GET", &format!("/proxies/{encoded}/link"), None)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build_probe_tls_args(
        target: &str,
        ip: Option<&str>,
        sni: Option<&str>,
        port: Option<u16>,
        fingerprint: Option<&str>,
        http_get: Option<&str>,
        routing_mark: Option<&str>,
        timeout_ms: Option<u64>,
    ) -> Vec<String> {
        let mut args = vec!["probe-tls".to_string(), target.trim().to_string()];
        if let Some(v) = ip.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("--ip".into());
            args.push(v.into());
        }
        if let Some(v) = sni.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("--sni".into());
            args.push(v.into());
        }
        if let Some(p) = port.filter(|&p| p > 0) {
            args.push("--port".into());
            args.push(p.to_string());
        }
        if let Some(v) = fingerprint.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("--fingerprint".into());
            args.push(v.into());
        }
        if let Some(v) = http_get.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("--http-get".into());
            args.push(v.into());
        }
        if let Some(v) = routing_mark.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("--routing-mark".into());
            args.push(v.into());
        }
        if let Some(ms) = timeout_ms.filter(|&m| m > 0) {
            args.push("--timeout-ms".into());
            args.push(ms.to_string());
        }
        args.push("--format".into());
        args.push("json".into());
        args
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build_subscription_benchmark_args(
        source_or_url: &str,
        probe_url: Option<&str>,
        rounds: Option<u32>,
        timeout_ms: Option<u64>,
        concurrency: Option<u32>,
        download_url: Option<&str>,
        download_bytes: Option<u64>,
        top: Option<u32>,
    ) -> Vec<String> {
        let mut args = vec!["subscription".to_string(), "benchmark".to_string()];
        let target = source_or_url.trim();
        if !target.is_empty() {
            args.push(target.to_string());
        }
        if let Some(v) = probe_url.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("--url".into());
            args.push(v.into());
        }
        if let Some(n) = rounds.filter(|&n| n > 0) {
            args.push("--rounds".into());
            args.push(n.to_string());
        }
        if let Some(ms) = timeout_ms.filter(|&ms| ms > 0) {
            args.push("--timeout".into());
            args.push(ms.to_string());
        }
        if let Some(c) = concurrency.filter(|&c| c > 0) {
            args.push("--concurrency".into());
            args.push(c.to_string());
        }
        if let Some(dl) = download_url.map(str::trim).filter(|s| !s.is_empty()) {
            args.push("--download-url".into());
            args.push(dl.into());
        }
        if let Some(bytes) = download_bytes.filter(|&b| b > 0) {
            args.push("--download-bytes".into());
            args.push(bytes.to_string());
        }
        if let Some(t) = top.filter(|&t| t > 0) {
            args.push("--top".into());
            args.push(t.to_string());
        }
        args.push("--format".into());
        args.push("json".into());
        args
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn probe_tls_cli_json(
        &self,
        target: &str,
        ip: Option<&str>,
        sni: Option<&str>,
        port: Option<u16>,
        fingerprint: Option<&str>,
        http_get: Option<&str>,
        routing_mark: Option<&str>,
        timeout_ms: Option<u64>,
    ) -> anyhow::Result<Value> {
        let clean_target = target.trim();
        if clean_target.is_empty() {
            anyhow::bail!("probe-tls target host is required");
        }
        let bin = self.resolve_bin_path().await;
        if !Path::new(&bin).exists() {
            anyhow::bail!("tachyon-core binary not found at '{bin}'");
        }
        let args = Self::build_probe_tls_args(
            clean_target,
            ip,
            sni,
            port,
            fingerprint,
            http_get,
            routing_mark,
            timeout_ms,
        );
        let mut cmd = Command::new(&bin);
        cmd.args(&args);
        let budget = Duration::from_millis(
            timeout_ms
                .unwrap_or(5000)
                .saturating_add(6000)
                .clamp(5000, 30_000),
        );
        let out = Self::run_command_output_with_timeout(&mut cmd, budget).await?;
        let stdout_str = String::from_utf8_lossy(&out.stdout);
        if let Ok(parsed) = serde_json::from_str::<Value>(stdout_str.trim()) {
            return Ok(parsed);
        }
        let stderr_str = String::from_utf8_lossy(&out.stderr);
        let code = out
            .status
            .code()
            .map_or_else(|| "signal".to_string(), |c| c.to_string());
        anyhow::bail!("probe-tls failed (exit={code}): {}", stderr_str.trim())
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn benchmark_subscription_cli_json(
        &self,
        source_or_url: &str,
        probe_url: Option<&str>,
        rounds: Option<u32>,
        timeout_ms: Option<u64>,
        concurrency: Option<u32>,
        download_url: Option<&str>,
        download_bytes: Option<u64>,
        top: Option<u32>,
    ) -> anyhow::Result<Value> {
        let bin = self.resolve_bin_path().await;
        if !Path::new(&bin).exists() {
            anyhow::bail!("tachyon-core binary not found at '{bin}'");
        }
        let clean = source_or_url.trim();
        let mut stdin_payload: Option<String> = None;
        let mut cli_target = clean.to_string();

        if !clean.is_empty() && !clean.contains("://") && !Path::new(clean).exists() {
            let d = self.state.data.read().await;
            if let Some(src) = d.outbound_sources.iter().find(|s| s.id == clean) {
                let mut links = Vec::new();
                for l in &src.proxy_links {
                    if !l.trim().is_empty() {
                        links.push(l.trim().to_string());
                    }
                }
                for node in &src.cached_nodes {
                    if !node.raw_uri.trim().is_empty() {
                        links.push(node.raw_uri.trim().to_string());
                    }
                }
                if !links.is_empty() {
                    cli_target = "-".to_string();
                    stdin_payload = Some(links.join("\n"));
                } else if !src.cached_nodes.is_empty() {
                    let obs: Vec<Value> = src
                        .cached_nodes
                        .iter()
                        .filter(|n| n.outbound_json.is_object())
                        .map(|n| n.outbound_json.clone())
                        .collect();
                    if !obs.is_empty() {
                        cli_target = "-".to_string();
                        stdin_payload = Some(json!({ "outbounds": obs }).to_string());
                    }
                }
                if stdin_payload.is_none()
                    && let Some(u) = src.subscription_urls.iter().find(|u| !u.trim().is_empty())
                {
                    cli_target = u.trim().to_string();
                } else if stdin_payload.is_none() && !src.outbound_jsons.is_empty() {
                    let arr: Vec<Value> = src
                        .outbound_jsons
                        .iter()
                        .filter_map(|raw| serde_json::from_str::<Value>(raw).ok())
                        .collect();
                    if !arr.is_empty() {
                        cli_target = "-".to_string();
                        stdin_payload = Some(json!({ "outbounds": arr }).to_string());
                    }
                }
            }
        }
        if cli_target.is_empty() {
            anyhow::bail!("subscription source, URL, or file path is required");
        }

        let args = Self::build_subscription_benchmark_args(
            &cli_target,
            probe_url,
            rounds,
            timeout_ms,
            concurrency,
            download_url,
            download_bytes,
            top,
        );
        let mut cmd = Command::new(&bin);
        cmd.args(&args);
        let budget = Duration::from_secs(90);
        let out = Self::run_command_stdin_output_with_timeout(
            &mut cmd,
            stdin_payload.as_deref().map(str::as_bytes),
            budget,
        )
        .await?;
        let stdout_str = String::from_utf8_lossy(&out.stdout);
        if let Ok(mut parsed) = serde_json::from_str::<Value>(stdout_str.trim()) {
            if let Some(obj) = parsed.as_object_mut() {
                obj.entry("ok".to_string()).or_insert_with(|| json!(true));
            }
            return Ok(parsed);
        }
        let stderr_str = String::from_utf8_lossy(&out.stderr);
        let code = out
            .status
            .code()
            .map_or_else(|| "signal".to_string(), |c| c.to_string());
        anyhow::bail!(
            "subscription benchmark failed (exit={code}): {}",
            stderr_str.trim()
        )
    }

    pub async fn set_core_log_level(
        &self,
        level: &str,
        ttl_sec: Option<u64>,
    ) -> anyhow::Result<Value> {
        let mut obj = json!({ "log-level": crate::store::normalize_core_log_level(level) });
        if let Some(ttl) = ttl_sec
            && let Some(map) = obj.as_object_mut()
        {
            map.set_val("ttl_sec", json!(ttl));
        }
        self.clash_request("PATCH", "/configs", Some(&obj.to_string()))
            .await
    }

    /// Trigger Wake-on-LAN via `tachyon-core` (`POST /tachyon/wol`) or direct UDP magic packet broadcast.
    pub async fn send_wake_on_lan(&self, mac: &str, interface: &str) -> anyhow::Result<()> {
        let payload = json!({
            "mac": mac,
            "interface": interface
        })
        .to_string();
        if self
            .clash_request("POST", "/tachyon/wol", Some(&payload))
            .await
            .is_ok()
        {
            return Ok(());
        }
        send_magic_packet_udp(mac).await
    }

    // URLTest / Fallback groups in tachyon-core manage outbound selection internally and reject PUT /proxies/{name}.
    pub async fn probe_nodes_rtt_list(&self, tags: &[String]) -> HashMap<String, u32> {
        let mut seen = HashSet::new();
        let mut unique_tags = Vec::with_capacity(tags.len());
        for t in tags {
            let trimmed = t.trim();
            if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
                unique_tags.push(trimmed.to_string());
            }
        }
        let mut results = HashMap::new();
        if unique_tags.is_empty() {
            return results;
        }
        let latency_url = {
            let d = self.state.data.read().await;
            d.settings.latency_test_url.clone()
        };
        let encoded_url = crate::store::url_encode_component(&latency_url);
        let mut fallback_tags = Vec::new();
        let mut core_unreachable = false;
        for chunk in unique_tags.chunks(64) {
            let batch_body = json!({
                "names": chunk,
                "url": latency_url,
                "timeout": 3500
            })
            .to_string();
            match self
                .clash_request("POST", "/tachyon/delay-batch", Some(&batch_body))
                .await
            {
                Ok(resp) => {
                    if let Some(obj) = resp.get("results").and_then(Value::as_object) {
                        for (tag, val) in obj {
                            if let Some(ms) = val.get("delay").and_then(Value::as_u64)
                                && ms > 0
                            {
                                results.insert(tag.clone(), ms as u32);
                            }
                        }
                    } else {
                        fallback_tags.extend(chunk.iter().cloned());
                    }
                }
                Err(e) => {
                    let msg = e.to_string().to_ascii_lowercase();
                    if msg.contains("refused")
                        || msg.contains("timed out")
                        || msg.contains("connect")
                    {
                        core_unreachable = true;
                        break;
                    }
                    fallback_tags.extend(chunk.iter().cloned());
                }
            }
        }

        if !core_unreachable && !fallback_tags.is_empty() {
            for tag in fallback_tags {
                let path = format!(
                    "/proxies/{}/delay?url={encoded_url}&timeout=3500",
                    crate::store::url_encode_component(&tag)
                );
                if let Ok(resp) = self.clash_request("GET", &path, None).await
                    && let Some(ms) = resp.get("delay").and_then(Value::as_u64)
                    && ms > 0
                {
                    results.insert(tag, ms as u32);
                }
            }
        }

        {
            let mut live = self.state.live.write().await;
            for tag in &unique_tags {
                if let Some(&ms) = results.get(tag) {
                    if live.node_latencies_ms.contains_key(tag)
                        || live.node_latencies_ms.len() < MAX_NODE_LATENCIES
                    {
                        live.node_latencies_ms.insert(tag.clone(), ms);
                    }
                } else {
                    live.node_latencies_ms.remove(tag);
                }
            }
        }

        results
    }

    pub(crate) fn should_probe_clash_proxy_entry(tag: &str, kind: &str, has_all: bool) -> bool {
        if has_all {
            return false;
        }
        let kind_lc = kind.trim().to_ascii_lowercase();
        if kind_lc == "direct" {
            return tag == "direct";
        }
        if matches!(
            kind_lc.as_str(),
            "selector"
                | "urltest"
                | "fallback"
                | "loadbalance"
                | "load-balance"
                | "priority"
                | "reject"
                | "block"
                | "compatible"
                | "pass"
                | "dns"
        ) {
            return false;
        }
        tag != "lo-direct-out" && tag != "lan-direct-out" && !tag.starts_with("iface-")
    }

    /// Run parallel RTT latency checks across all configured proxy nodes,
    /// delegating strictly to `tachyon-core` (`/tachyon/delay-batch` / `/proxies/:name/delay`).
    pub async fn probe_all_nodes_rtt(&self) -> HashMap<String, u32> {
        let mut names = {
            let d = self.state.data.read().await;
            let mut list = Vec::new();
            for src in &d.outbound_sources {
                for n in &src.cached_nodes {
                    list.push(n.tag.clone());
                }
                for (tag, out_val, visible) in config_gen::build_source_outbounds(src) {
                    if visible && out_val.get("type").and_then(Value::as_str) != Some("urltest") {
                        list.push(tag);
                    }
                }
            }
            list
        };
        if let Ok(px) = self.clash_request("GET", "/proxies", None).await
            && let Some(map) = px.get("proxies").and_then(Value::as_object)
        {
            for (tag, info) in map {
                let kind = info.get("type").and_then(Value::as_str).unwrap_or("");
                if Self::should_probe_clash_proxy_entry(tag, kind, info.get("all").is_some()) {
                    names.push(tag.clone());
                }
            }
        }
        self.probe_nodes_rtt_list(&names).await
    }

    /// Probe RTT for a single node via `tachyon-core` `GET /proxies/:name/delay`.
    #[allow(dead_code)]
    pub async fn probe_single_node_rtt(&self, tag: &str) -> u32 {
        self.probe_single_node_rtt_with_timeout(tag, 3500).await
    }

    /// Probe RTT for a single node with an explicit timeout in milliseconds.
    pub async fn probe_single_node_rtt_with_timeout(&self, tag: &str, timeout_ms: u64) -> u32 {
        let clamped_timeout = timeout_ms.clamp(500, 15_000);
        let latency_url = {
            let d = self.state.data.read().await;
            d.settings.latency_test_url.clone()
        };
        let encoded = crate::store::url_encode_component(tag);
        let encoded_url = crate::store::url_encode_component(&latency_url);
        let path = format!("/proxies/{encoded}/delay?url={encoded_url}&timeout={clamped_timeout}");
        if let Ok(resp) = self.clash_request("GET", &path, None).await
            && let Some(ms) = resp.get("delay").and_then(Value::as_u64)
            && ms > 0
        {
            let ms_u32 = ms as u32;
            self.state
                .live
                .write()
                .await
                .node_latencies_ms
                .insert(tag.to_string(), ms_u32);
            return ms_u32;
        }
        self.state.live.write().await.node_latencies_ms.remove(tag);
        0
    }

    /// Pure end-to-end delay probe via `tachyon-core` `GET /proxies/:name/delay` with NO raw TCP fallback.
    /// Used by Layer-2 Priority restore confirmation so broken-tunnel nodes whose TCP port accepts connections
    /// never trigger premature failover restoration.
    #[cfg(feature = "monitoring-full")]
    pub async fn probe_single_node_e2e_delay(&self, tag: &str) -> u32 {
        self.probe_single_node_e2e_delay_with_url(tag, None).await
    }

    #[cfg(feature = "monitoring-full")]
    pub async fn probe_single_node_e2e_delay_with_url(
        &self,
        tag: &str,
        url_override: Option<&str>,
    ) -> u32 {
        let latency_url = match url_override.map(str::trim).filter(|s| !s.is_empty()) {
            Some(url) => url.to_string(),
            None => {
                let d = self.state.data.read().await;
                d.settings.latency_test_url.clone()
            }
        };
        let encoded = crate::store::url_encode_component(tag);
        let encoded_url = crate::store::url_encode_component(&latency_url);
        let path = format!("/proxies/{encoded}/delay?url={encoded_url}&timeout=3500");
        if let Ok(resp) = self.clash_request("GET", &path, None).await
            && let Some(ms) = resp.get("delay").and_then(Value::as_u64)
            && ms > 0
        {
            let ms_u32 = ms as u32;
            let mut live = self.state.live.write().await;
            if live.node_latencies_ms.len() < 1024 || live.node_latencies_ms.contains_key(tag) {
                live.node_latencies_ms.insert(tag.to_string(), ms_u32);
            }
            return ms_u32;
        }
        self.state.live.write().await.node_latencies_ms.remove(tag);
        0
    }

    /// Evaluate whether a Clash `/proxies/{tag}/delay` response indicates at least one responsive outbound.
    pub(crate) fn is_delay_probe_response_ok(resp: &Value) -> bool {
        resp.get("delay")
            .and_then(Value::as_u64)
            .is_some_and(|ms| ms > 0)
    }

    /// Probe an outbound or balancer group via `GET /proxies/{tag}/delay` against each configured URL.
    /// Returns `true` as soon as any URL responds with a positive delay.
    pub async fn probe_outbound_fail_policy(
        &self,
        tag: &str,
        urls: &[String],
        timeout_ms: u32,
        expected_status: &str,
    ) -> bool {
        let clamped_timeout = timeout_ms.clamp(500, 30_000);
        let encoded_tag = crate::store::url_encode_component(tag);
        let expected_trimmed = expected_status.trim();
        let expected_suffix = if expected_trimmed.is_empty() {
            String::new()
        } else {
            format!(
                "&expected={}",
                crate::store::url_encode_component(expected_trimmed)
            )
        };
        for raw_url in urls {
            let trimmed = raw_url.trim();
            if trimmed.is_empty() {
                continue;
            }
            let encoded_url = crate::store::url_encode_component(trimmed);
            let path = format!(
                "/proxies/{encoded_tag}/delay?url={encoded_url}&timeout={clamped_timeout}{expected_suffix}"
            );
            if let Ok(resp) = self.clash_request("GET", &path, None).await
                && Self::is_delay_probe_response_ok(&resp)
            {
                return true;
            }
        }
        false
    }

    /// Probe exit IP of a specific outbound node via `tachyon-core` `GET /proxies/:name/exit`.
    pub async fn probe_node_exit_ip(&self, tag: &str) -> Value {
        let encoded = crate::store::url_encode_component(tag);
        self.clash_request(
            "GET",
            &format!("/proxies/{encoded}/exit?timeout=6000"),
            None,
        )
        .await
        .unwrap_or_else(|e| json!({"ok": false, "error": e.to_string()}))
    }

    pub(crate) fn normalize_core_subscription_outbounds(
        outbounds: &[Value],
        primary_tags: &HashSet<String>,
    ) -> Vec<ParsedProxyNode> {
        let mut raw_nodes = config_gen::normalize_singbox_json_outbounds(outbounds);
        let urltest_members: HashSet<String> = raw_nodes
            .iter()
            .filter(|n| {
                n.protocol == "urltest"
                    || n.outbound_json.get("type").and_then(Value::as_str) == Some("urltest")
            })
            .filter_map(|n| n.outbound_json.get("outbounds").and_then(Value::as_array))
            .flatten()
            .filter_map(Value::as_str)
            .map(String::from)
            .collect();
        let has_hierarchy = !primary_tags.is_empty()
            && raw_nodes
                .iter()
                .any(|n| n.protocol == "urltest" || n.outbound_json.get("detour").is_some());
        if has_hierarchy {
            for node in &mut raw_nodes {
                if node.protocol != "urltest" && node.raw_uri == "json:standalone" {
                    if !primary_tags.contains(&node.tag) {
                        node.raw_uri = "json:hidden|".to_string();
                    } else if urltest_members.contains(&node.tag) {
                        node.raw_uri = "json:exposed".to_string();
                    }
                }
            }
        }
        raw_nodes
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn append_deduped_subscription_nodes<I>(
        incoming: I,
        out: &mut Vec<ParsedProxyNode>,
        seen_node_keys: &mut HashSet<String>,
        seen_hidden_keys: &mut HashSet<(String, String)>,
        taken_tags: &mut HashSet<String>,
    ) where
        I: IntoIterator<Item = ParsedProxyNode>,
    {
        let _ = Self::append_deduped_subscription_nodes_with_stats(
            incoming,
            out,
            seen_node_keys,
            seen_hidden_keys,
            taken_tags,
        );
    }

    pub(crate) fn append_deduped_subscription_nodes_with_stats<I>(
        incoming: I,
        out: &mut Vec<ParsedProxyNode>,
        seen_node_keys: &mut HashSet<String>,
        seen_hidden_keys: &mut HashSet<(String, String)>,
        taken_tags: &mut HashSet<String>,
    ) -> usize
    where
        I: IntoIterator<Item = ParsedProxyNode>,
    {
        let mut skipped_duplicates = 0usize;
        for mut n in incoming {
            let dkey = config_gen::outbound_dedup_key_pub(&n);
            let is_hidden = n.raw_uri.starts_with("json:hidden");
            let keep = if dkey.is_empty() {
                true
            } else if is_hidden {
                // Keep hidden urltest/detour dependency nodes in their own dedup namespace so
                // internal group members (e.g. `bal-1-*`) never evict standalone profiles with the
                // same endpoint, and standalone profiles never break urltest tag references.
                seen_hidden_keys.insert((n.tag.clone(), dkey))
            } else {
                seen_node_keys.insert(dkey)
            };
            if keep {
                config_gen::assign_unique_node_tag(&mut n, taken_tags);
                out.push(n);
            } else {
                skipped_duplicates += 1;
            }
        }
        skipped_duplicates
    }

    pub(super) async fn try_core_subscription_cli(
        &self,
        args: &[String],
        stdin_bytes: Option<&[u8]>,
        timeout: Duration,
    ) -> Result<
        (
            Vec<ParsedProxyNode>,
            usize,
            crate::store::OutboundSource,
            String,
        ),
        String,
    > {
        let core_bin = self.resolve_bin_path().await;
        if core_bin.trim().is_empty() || !Path::new(core_bin.trim()).is_file() {
            return Err("Бинарник tachyon-core не найден".to_string());
        }
        let mut cmd = Command::new(core_bin.trim());
        cmd.args(args);
        let out = Self::run_command_stdin_output_with_timeout(&mut cmd, stdin_bytes, timeout)
            .await
            .map_err(|e| format!("Ошибка запуска tachyon-core: {e}"))?;
        if !out.status.success() || out.stdout.is_empty() {
            let err_tail = String::from_utf8_lossy(&out.stderr)
                .lines()
                .rev()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("Ошибка обработки подписки в tachyon-core")
                .to_string();
            return Err(err_tail);
        }
        let parsed_json: Value = serde_json::from_slice(&out.stdout)
            .map_err(|e| format!("Некорректный JSON от tachyon-core: {e}"))?;
        let outbounds = parsed_json
            .get("outbounds")
            .and_then(Value::as_array)
            .ok_or_else(|| "Ответ tachyon-core не содержит outbounds".to_string())?;
        let primary_tags: HashSet<String> = parsed_json
            .get("primary_tags")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();
        let raw_nodes = Self::normalize_core_subscription_outbounds(outbounds, &primary_tags);
        let mut meta_src = crate::store::OutboundSource::default();
        if let Some(ui) = parsed_json.get("user_info").and_then(Value::as_object) {
            if let Some(u) = ui.get("Upload").and_then(Value::as_u64) {
                meta_src.sub_upload_bytes = u;
            }
            if let Some(d) = ui.get("Download").and_then(Value::as_u64) {
                meta_src.sub_download_bytes = d;
            }
            if let Some(t) = ui.get("Total").and_then(Value::as_u64) {
                meta_src.sub_total_bytes = t;
            }
            if let Some(e) = ui.get("Expire").and_then(Value::as_i64)
                && e > 0
            {
                meta_src.sub_expire_unix = e;
            }
        }
        if let Some(md) = parsed_json.get("metadata").and_then(Value::as_object) {
            if let Some(t) = md.get("profile_title").and_then(Value::as_str)
                && !t.trim().is_empty()
            {
                meta_src.sub_title = crate::store::decode_sub_header_value(t.trim());
            }
            if let Some(s) = md.get("support_url").and_then(Value::as_str)
                && !s.trim().is_empty()
            {
                meta_src.sub_support_url = s.trim().to_string();
            }
            if let Some(w) = md.get("web_page_url").and_then(Value::as_str)
                && !w.trim().is_empty()
            {
                meta_src.sub_web_page_url = w.trim().to_string();
            }
            if let Some(a) = md.get("announce").and_then(Value::as_str)
                && !a.trim().is_empty()
            {
                meta_src.sub_announce = crate::store::decode_sub_header_value(a.trim());
            }
            if let Some(h) = md.get("update_interval_hours").and_then(Value::as_u64)
                && h >= 1
            {
                meta_src.subscription_update_interval = format!("{}h", h.min(24 * 30));
            }
        }
        let ua_used = parsed_json
            .get("user_agent")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();

        let mut kept = Vec::new();
        let mut stubs = parsed_json
            .get("skipped")
            .and_then(Value::as_u64)
            .unwrap_or_else(|| {
                parsed_json
                    .get("dropped_stubs")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
                    + parsed_json
                        .get("dropped_invalid")
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                    + parsed_json
                        .get("unparsed_lines")
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
            }) as usize;
        let mut taken_tags = HashSet::new();
        for mut node in raw_nodes {
            let srv = node.server.trim().to_string();
            let bare = srv
                .trim_start_matches('[')
                .trim_end_matches(']')
                .trim_end_matches('.')
                .to_ascii_lowercase();
            let keep = config_gen::is_usable_sub_node(&node);
            if !keep {
                if bare == "invalid"
                    || bare.ends_with(".invalid")
                    || matches!(bare.as_str(), "0.0.0.0" | "::" | "0:0:0:0:0:0:0:0")
                    || node.server_port == 1
                {
                    stubs += 1;
                }
                continue;
            }
            config_gen::assign_unique_node_tag(&mut node, &mut taken_tags);
            kept.push(node);
        }
        (!kept.is_empty())
            .then_some((kept, stubs, meta_src, ua_used))
            .ok_or_else(|| "Ответ подписки не содержит поддерживаемых узлов".to_string())
    }

    pub(super) async fn try_core_subscription_parse(
        &self,
        raw_bytes: &[u8],
        headers_part: &str,
        hwid: Option<&str>,
        source_url: Option<&str>,
    ) -> Result<(Vec<ParsedProxyNode>, usize, crate::store::OutboundSource), String> {
        let core_bin = self.resolve_bin_path().await;
        if core_bin.trim().is_empty() || !Path::new(core_bin.trim()).is_file() {
            return Err("Бинарник tachyon-core не найден".to_string());
        }
        let encrypt_tag = extract_http_header_value(headers_part, "encrypt-tag");
        let payload_bytes: Vec<u8> = if encrypt_tag.is_some() {
            let mut dec_args = vec![
                "subscription".to_string(),
                "decrypt".to_string(),
                "-".to_string(),
            ];
            if let Some(u) = source_url.map(str::trim).filter(|s| !s.is_empty()) {
                dec_args.push(format!("--url={u}"));
            }
            if let Some(et) = encrypt_tag.as_deref() {
                dec_args.push(format!("--encrypt-tag={et}"));
            }
            if let Some(hw) = hwid.map(str::trim).filter(|s| !s.is_empty()) {
                dec_args.push(format!("--hwid={hw}"));
            }
            let mut dec_cmd = Command::new(core_bin.trim());
            dec_cmd.args(&dec_args);
            match Self::run_command_stdin_output_with_timeout(
                &mut dec_cmd,
                Some(raw_bytes),
                Duration::from_secs(12),
            )
            .await
            {
                Ok(out) if out.status.success() && !out.stdout.is_empty() => out.stdout,
                _ => raw_bytes.to_vec(),
            }
        } else {
            raw_bytes.to_vec()
        };

        let normalized_utf8 = decode_text_lossy_with_bom(&payload_bytes);
        let mut parse_args = vec![
            "subscription".to_string(),
            "parse".to_string(),
            "-".to_string(),
            "--format=full".to_string(),
        ];
        if let Some(hw) = hwid.map(str::trim).filter(|s| !s.is_empty()) {
            parse_args.push(format!("--hwid={hw}"));
        }
        for line in headers_part.lines() {
            if let Some((k, v)) = line.split_once(':') {
                let kt = k.trim();
                let vt = v.trim();
                if kt.to_ascii_lowercase().starts_with("x-") && !vt.is_empty() {
                    parse_args.push("-H".to_string());
                    parse_args.push(format!("{kt}: {vt}"));
                }
            }
        }
        let (nodes, stubs, meta, _) = self
            .try_core_subscription_cli(
                &parse_args,
                Some(normalized_utf8.as_bytes()),
                Duration::from_secs(15),
            )
            .await?;
        Ok((nodes, stubs, meta))
    }

    #[cfg(test)]
    pub(crate) fn find_test_core_bin() -> Option<String> {
        if let Ok(env_bin) = std::env::var("TACHYON_CORE_BIN")
            && !env_bin.trim().is_empty()
            && Path::new(env_bin.trim()).is_file()
        {
            return Some(env_bin.trim().to_string());
        }
        for cand in [
            r"G:\tachyon-suite\tachyon-core\target\debug\tachyon-core.exe",
            "/usr/bin/tachyon-core",
            "/usr/local/bin/tachyon-core",
        ] {
            if Path::new(cand).is_file() {
                return Some(cand.to_string());
            }
        }
        None
    }

    pub async fn parse_subscription_payload_via_core(
        &self,
        raw: &str,
    ) -> Result<Vec<ParsedProxyNode>, String> {
        self.try_core_subscription_parse(raw.as_bytes(), "", None, None)
            .await
            .map(|(nodes, _, _)| nodes)
    }

    pub(crate) fn dedup_proxy_link_nodes_in_place(src: &mut crate::store::OutboundSource) -> usize {
        if src.source_type != "proxy_links" || src.cached_nodes.len() <= 1 {
            return 0;
        }
        let mut seen_keys: HashSet<String> = HashSet::new();
        let before = src.cached_nodes.len();
        src.cached_nodes.retain(|node| {
            let key = config_gen::outbound_dedup_key_pub(node);
            if key.is_empty() {
                true
            } else {
                seen_keys.insert(key)
            }
        });
        before.saturating_sub(src.cached_nodes.len())
    }

    pub(crate) fn should_overwrite_proxy_link_raw_uri(raw_uri: &str) -> bool {
        let trimmed = raw_uri.trim();
        trimmed.is_empty() || trimmed == "json:standalone" || !trimmed.starts_with("json:")
    }

    pub(crate) fn merge_parsed_proxy_link_nodes(
        src: &mut crate::store::OutboundSource,
        trimmed_link: &str,
        nodes: Vec<ParsedProxyNode>,
        taken_tags: &mut HashSet<String>,
        seen_raw_uris: &mut HashSet<String>,
        seen_dedup_keys: &mut std::collections::HashMap<String, usize>,
    ) {
        for mut node in nodes {
            if Self::should_overwrite_proxy_link_raw_uri(&node.raw_uri) {
                node.raw_uri = trimmed_link.to_string();
            }
            let dedup_key = config_gen::outbound_dedup_key_pub(&node);
            if !dedup_key.is_empty()
                && let Some(&existing_idx) = seen_dedup_keys.get(&dedup_key)
            {
                if let Some(existing) = src.cached_nodes.get_mut(existing_idx)
                    && Self::should_overwrite_proxy_link_raw_uri(&existing.raw_uri)
                {
                    existing.raw_uri = trimmed_link.to_string();
                }
                continue;
            }
            config_gen::assign_unique_node_tag(&mut node, taken_tags);
            let idx = src.cached_nodes.len();
            if !dedup_key.is_empty() {
                seen_dedup_keys.insert(dedup_key, idx);
            }
            src.cached_nodes.push(node);
        }
        seen_raw_uris.insert(trimmed_link.to_string());
    }

    pub(crate) async fn resolve_source_via_core(&self, src: &mut crate::store::OutboundSource) {
        if src.source_type == "proxy_links" {
            let active_links: HashSet<&str> = src
                .proxy_links
                .iter()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .collect();
            src.cached_nodes.retain(|n| {
                let uri = n.raw_uri.trim();
                uri.is_empty() || uri.starts_with("json:") || active_links.contains(uri)
            });
        }
        Self::dedup_proxy_link_nodes_in_place(src);
        let mut taken_tags: HashSet<String> =
            src.cached_nodes.iter().map(|n| n.tag.clone()).collect();
        let mut seen_raw_uris: HashSet<String> = src
            .cached_nodes
            .iter()
            .map(|n| n.raw_uri.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let mut seen_dedup_keys: std::collections::HashMap<String, usize> = src
            .cached_nodes
            .iter()
            .enumerate()
            .filter_map(|(idx, n)| {
                let k = config_gen::outbound_dedup_key_pub(n);
                (!k.is_empty()).then_some((k, idx))
            })
            .collect();

        if !src.proxy_links.is_empty() && src.source_type != "fptn" {
            let links = src.proxy_links.clone();
            for link in &links {
                let trimmed = link.trim();
                if trimmed.is_empty() || seen_raw_uris.contains(trimmed) {
                    continue;
                }
                if let Ok(nodes) = self.parse_subscription_payload_via_core(trimmed).await {
                    Self::merge_parsed_proxy_link_nodes(
                        src,
                        trimmed,
                        nodes,
                        &mut taken_tags,
                        &mut seen_raw_uris,
                        &mut seen_dedup_keys,
                    );
                }
            }
        }

        if src.source_type == "amnezia_config" && src.cached_nodes.is_empty() {
            let mut raw_blocks = src.amnezia_configs.clone();
            if !src.amnezia_conf_text.trim().is_empty() {
                raw_blocks.push(src.amnezia_conf_text.clone());
            }
            let mut texts: Vec<String> = Vec::new();
            for block in raw_blocks {
                let bt = block.trim();
                if bt.is_empty() {
                    continue;
                }
                let lower = bt.to_ascii_lowercase();
                if bt.starts_with('{') || lower.contains("[interface]") || lower.contains("[peer]")
                {
                    texts.push(bt.to_string());
                    continue;
                }
                if bt.starts_with("vpn://") {
                    let mut current = String::new();
                    for line in bt.lines() {
                        let lt = line.trim();
                        if lt.is_empty() {
                            continue;
                        }
                        if lt.starts_with("vpn://")
                            || lt.starts_with("awg://")
                            || lt.starts_with("wg://")
                            || lt.starts_with("phobos://")
                        {
                            if !current.is_empty() {
                                texts.push(config_gen::compact_vpn_uri(&current));
                                current.clear();
                            }
                            current.push_str(lt);
                        } else if current.starts_with("vpn://") {
                            current.push_str(lt);
                        } else {
                            texts.push(lt.to_string());
                        }
                    }
                    if !current.is_empty() {
                        texts.push(config_gen::compact_vpn_uri(&current));
                    }
                } else {
                    texts.push(bt.to_string());
                }
            }
            for (idx, conf_text) in texts.iter().enumerate() {
                let trimmed = conf_text.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(nodes) = self.parse_subscription_payload_via_core(trimmed).await {
                    let def_prefix = if idx == 0 {
                        format!("awgconf-{}", src.id)
                    } else {
                        format!("awgconf-{}-{idx}", src.id)
                    };
                    for mut node in nodes {
                        let dup = node.outbound_json.get("type").and_then(Value::as_str)
                            == Some("wireguard")
                            && {
                                let server = node
                                    .outbound_json
                                    .get("server")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .trim()
                                    .to_ascii_lowercase();
                                let port = node
                                    .outbound_json
                                    .get("server_port")
                                    .and_then(Value::as_u64)
                                    .unwrap_or(0);
                                let priv_key = node
                                    .outbound_json
                                    .get("private_key")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .trim();
                                let peer_pub = node
                                    .outbound_json
                                    .get("peer_public_key")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .trim();
                                !server.is_empty()
                                    && !priv_key.is_empty()
                                    && src.cached_nodes.iter().any(|existing| {
                                        existing.outbound_json.get("type").and_then(Value::as_str)
                                            == Some("wireguard")
                                            && existing
                                                .outbound_json
                                                .get("server")
                                                .and_then(Value::as_str)
                                                .unwrap_or("")
                                                .trim()
                                                .to_ascii_lowercase()
                                                == server
                                            && existing
                                                .outbound_json
                                                .get("server_port")
                                                .and_then(Value::as_u64)
                                                .unwrap_or(0)
                                                == port
                                            && existing
                                                .outbound_json
                                                .get("private_key")
                                                .and_then(Value::as_str)
                                                .unwrap_or("")
                                                .trim()
                                                == priv_key
                                            && existing
                                                .outbound_json
                                                .get("peer_public_key")
                                                .and_then(Value::as_str)
                                                .unwrap_or("")
                                                .trim()
                                                == peer_pub
                                    })
                            };
                        if dup {
                            continue;
                        }
                        if node.tag.trim().is_empty() || node.tag.starts_with("wg-") {
                            node.tag = def_prefix.clone();
                            if let Some(obj) = node.outbound_json.as_object_mut() {
                                obj.insert("tag".to_string(), json!(node.tag));
                            }
                        }
                        if !node.raw_uri.starts_with("json:") {
                            node.raw_uri = format!("awgconf:{}", src.id);
                        }
                        config_gen::assign_unique_node_tag(&mut node, &mut taken_tags);
                        src.cached_nodes.push(node);
                    }
                }
            }
        }

        if src.source_type == "openvpn"
            && src.cached_nodes.is_empty()
            && !src.openvpn_config.trim().is_empty()
            && let Ok(nodes) = self
                .parse_subscription_payload_via_core(src.openvpn_config.trim())
                .await
        {
            for mut node in nodes {
                if !node.raw_uri.starts_with("json:") {
                    node.raw_uri = format!("ovpn:{}", src.id);
                }
                config_gen::assign_unique_node_tag(&mut node, &mut taken_tags);
                src.cached_nodes.push(node);
            }
        }

        if src.source_type == "fptn" && src.cached_nodes.is_empty() {
            let mut raw_tokens: Vec<String> = Vec::new();
            if !src.fptn_access_token.trim().is_empty() {
                raw_tokens.push(src.fptn_access_token.trim().to_string());
            }
            for link in &src.proxy_links {
                let lt = link.trim();
                let lower = lt.to_ascii_lowercase();
                if lower.starts_with("fptn:")
                    || lower.starts_with("fptn://")
                    || lower.starts_with("fptn//")
                    || lower.starts_with("fptnb:")
                    || lower.starts_with("fptnb://")
                    || lower.starts_with("fptnb//")
                {
                    raw_tokens.push(lt.to_string());
                }
            }
            for raw_tok in raw_tokens {
                let tok = config_gen::normalize_fptn_token_input(&raw_tok)
                    .unwrap_or_else(|| raw_tok.clone());
                if let Ok(nodes) = self.parse_subscription_payload_via_core(&tok).await {
                    for mut node in nodes {
                        if !node.raw_uri.starts_with("json:") {
                            node.raw_uri = raw_tok.clone();
                        }
                        if !node.tag.starts_with("fptn-") {
                            node.tag = format!("fptn-{}/{}", src.id, node.tag);
                            if let Some(obj) = node.outbound_json.as_object_mut() {
                                obj.insert("tag".to_string(), json!(node.tag));
                            }
                        }
                        config_gen::assign_unique_node_tag(&mut node, &mut taken_tags);
                        src.cached_nodes.push(node);
                    }
                }
            }
        }

        if matches!(src.source_type.as_str(), "wdtt" | "csqtt")
            && src.cached_nodes.is_empty()
            && src.csqtt_server.trim().is_empty()
            && src.server.trim().is_empty()
            && !src.csqtt_uri.trim().is_empty()
            && let Ok(nodes) = self
                .parse_subscription_payload_via_core(src.csqtt_uri.trim())
                .await
        {
            let uri_str = src.csqtt_uri.trim();
            for mut node in nodes {
                if !node.raw_uri.starts_with("json:") {
                    node.raw_uri = uri_str.to_string();
                }
                config_gen::assign_unique_node_tag(&mut node, &mut taken_tags);
                src.cached_nodes.push(node);
            }
        }
    }

    /// Populate uncached raw inputs across enabled `OutboundSource`s and legacy
    /// `RoutingSection` fields strictly via `tachyon-core subscription parse`.
    /// Never writes to disk.
    pub async fn resolve_uncached_sources_via_core(
        &self,
        store: &mut crate::store::RouterStoreData,
    ) {
        for src in &mut store.outbound_sources {
            if !src.enabled {
                continue;
            }
            self.resolve_source_via_core(src).await;
        }

        let mut transient_sources: Vec<(usize, crate::store::OutboundSource)> = Vec::new();
        for (sec_idx, sec) in store.sections.iter().enumerate() {
            if !sec.enabled || !sec.outbound_source_refs.is_empty() {
                continue;
            }
            if sec.connection_type == "fptn" && !sec.fptn_access_token.trim().is_empty() {
                let tok = config_gen::normalize_fptn_token_input(&sec.fptn_access_token)
                    .unwrap_or_else(|| sec.fptn_access_token.trim().to_string());
                if let Ok(mut nodes) = self.parse_subscription_payload_via_core(&tok).await
                    && !nodes.is_empty()
                {
                    let mut taken_tags = HashSet::new();
                    let base = format!("fptn-sec-{}", sec.id);
                    let total = nodes.len();
                    for (i, node) in nodes.iter_mut().enumerate() {
                        node.tag = if total == 1 && i == 0 {
                            base.clone()
                        } else {
                            format!("{base}/{}", node.tag)
                        };
                        if let Some(obj) = node.outbound_json.as_object_mut() {
                            obj.insert("tag".to_string(), json!(node.tag));
                        }
                        config_gen::assign_unique_node_tag(node, &mut taken_tags);
                    }
                    transient_sources.push((
                        sec_idx,
                        crate::store::OutboundSource {
                            id: format!("legacy-fptn-sec-{}", sec.id),
                            enabled: true,
                            source_type: "fptn".to_string(),
                            fptn_sni: sec.fptn_sni.clone(),
                            fptn_bypass_method: sec.fptn_bypass_method.clone(),
                            fptn_preferred_server: sec.fptn_preferred_server.clone(),
                            cached_nodes: nodes,
                            ..Default::default()
                        },
                    ));
                }
            } else if matches!(sec.connection_type.as_str(), "wdtt" | "csqtt")
                && sec.csqtt_server.trim().is_empty()
            {
                let uri = if !sec.csqtt_uri.trim().is_empty() {
                    sec.csqtt_uri.trim()
                } else {
                    sec.warp_flow_uri.trim()
                };
                if !uri.is_empty()
                    && let Ok(mut nodes) = self.parse_subscription_payload_via_core(uri).await
                    && let Some(mut first) = nodes.drain(..).next()
                {
                    let sec_tag = format!("wdtt-sec-{}", sec.id);
                    first.tag = sec_tag.clone();
                    first.raw_uri = uri.to_string();
                    if let Some(obj) = first.outbound_json.as_object_mut() {
                        obj.insert("tag".to_string(), json!(sec_tag));
                    }
                    let eff_workers = if sec.csqtt_workers > 0 {
                        sec.csqtt_workers
                    } else {
                        sec.wdtt_workers
                    };
                    let eff_mtu = if sec.csqtt_mtu > 0 {
                        sec.csqtt_mtu
                    } else {
                        sec.wdtt_mtu
                    };
                    let eff_did = if !sec.csqtt_device_id.trim().is_empty() {
                        sec.csqtt_device_id.clone()
                    } else {
                        sec.warp_flow_device_id.clone()
                    };
                    transient_sources.push((
                        sec_idx,
                        crate::store::OutboundSource {
                            id: format!("legacy-wdtt-sec-{}", sec.id),
                            enabled: true,
                            source_type: "wdtt".to_string(),
                            csqtt_workers: eff_workers,
                            csqtt_mtu: eff_mtu,
                            csqtt_device_id: eff_did,
                            csqtt_obfs: sec.csqtt_obfs.clone(),
                            csqtt_hashes: sec.csqtt_hashes.clone(),
                            csqtt_vk_auth_mode: sec.csqtt_vk_auth_mode.clone(),
                            csqtt_vk_cookie: sec.csqtt_vk_cookie.clone(),
                            csqtt_vk_client_ids: sec.csqtt_vk_client_ids.clone(),
                            csqtt_turn_server: sec.csqtt_turn_server.clone(),
                            csqtt_turn_urls: sec.csqtt_turn_urls.clone(),
                            csqtt_turn_username: sec.csqtt_turn_username.clone(),
                            csqtt_turn_password: sec.csqtt_turn_password.clone(),
                            csqtt_turn_transport: sec.csqtt_turn_transport.clone(),
                            cached_nodes: vec![first],
                            ..Default::default()
                        },
                    ));
                }
            }
        }
        for (sec_idx, tsrc) in transient_sources {
            let tid = tsrc.id.clone();
            store.outbound_sources.push(tsrc);
            store.sections[sec_idx].outbound_source_refs.push(tid);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn try_core_subscription_fetch(
        &self,
        url: &str,
        ua_opt: Option<&str>,
        send_hwid: bool,
        custom_hwid: Option<&str>,
        insecure: bool,
        proxy_url: Option<&str>,
        extra_headers: &[(String, String)],
    ) -> Result<
        (
            Vec<ParsedProxyNode>,
            usize,
            crate::store::OutboundSource,
            String,
        ),
        String,
    > {
        let mut args = vec![
            "subscription".to_string(),
            "fetch".to_string(),
            url.to_string(),
            "--format=full".to_string(),
        ];
        if let Some(ua) = ua_opt.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(format!("--ua={ua}"));
        }
        if !send_hwid {
            args.push("--no-hwid".to_string());
        } else if let Some(hw) = custom_hwid.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(format!("--hwid={hw}"));
        }
        if insecure {
            args.push("-k".to_string());
        }
        if let Some(px) = proxy_url.map(str::trim).filter(|s| !s.is_empty()) {
            args.push(format!("--proxy={px}"));
        }
        for (k, v) in extra_headers {
            args.push("-H".to_string());
            args.push(format!("{k}: {v}"));
        }
        self.try_core_subscription_cli(&args, None, Duration::from_secs(125))
            .await
    }

    /// Refresh a single subscription `OutboundSource` (or all sources in a `RoutingSection`, or all if `source_id` is empty).
    /// Metadata is parsed directly from HTTP `Subscription-Userinfo` headers.
    pub async fn refresh_subscription_source(&self, source_id: &str) -> anyhow::Result<usize> {
        boxed_fut(|| self.refresh_subscription_source_with_stats(source_id))
            .await
            .map(|stats| stats.updated_sources)
    }

    pub async fn refresh_auto_update_subscriptions(&self) -> anyhow::Result<usize> {
        let _sub_guard = self.sub_refresh_lock.lock().await;
        boxed_fut(|| self.refresh_subscription_source_locked_with_stats_filtered("", true))
            .await
            .map(|stats| stats.updated_sources)
    }

    pub async fn refresh_subscription_source_with_stats(
        &self,
        source_id: &str,
    ) -> anyhow::Result<SubscriptionRefreshStats> {
        let _sub_guard = self.sub_refresh_lock.lock().await;
        boxed_fut(|| self.refresh_subscription_source_locked_with_stats_filtered(source_id, false))
            .await
    }

    /// Body of [`Self::refresh_subscription_source`] for callers that already
    /// hold `sub_refresh_lock` and re-checked due-ness under it.
    pub(super) async fn refresh_subscription_source_locked(
        &self,
        source_id: &str,
    ) -> anyhow::Result<usize> {
        self.refresh_subscription_source_locked_with_stats_filtered(source_id, false)
            .await
            .map(|stats| stats.updated_sources)
    }

    pub(super) async fn refresh_subscription_source_locked_with_stats_filtered(
        &self,
        source_id: &str,
        only_auto_update: bool,
    ) -> anyhow::Result<SubscriptionRefreshStats> {
        let (snapshot, eff_core_cfg) = {
            let store = self.state.data.read().await;
            (
                build_subscription_refresh_snapshot_filtered(&store, source_id, only_auto_update),
                Self::effective_core_config_path_for(&self.state, &store.settings),
            )
        };
        let now = unix_now_secs();

        // Only the section proxy ports and subscription inputs needed by this refresh
        // are copied; unrelated routing/configuration collections stay in the store.
        let sec_proxy_ports = &snapshot.section_proxy_ports;
        let eff_core_cfg_str = eff_core_cfg.to_string_lossy();
        let lists_mixed_port =
            read_inbound_port_from_config(&eff_core_cfg_str, "download-lists-mixed-in");
        let service_mixed_port = read_service_mixed_port_from_config(&eff_core_cfg_str);
        let global_sub_proxy = if snapshot.download_lists_via_proxy {
            lists_mixed_port
                .or_else(|| {
                    sec_proxy_ports
                        .get(&snapshot.download_lists_via_proxy_section)
                        .copied()
                })
                .or(service_mixed_port)
        } else {
            None
        };

        let mut fetched_results: Vec<SubFetchResult> = Vec::new();
        for orig_src in &snapshot.sources {
            let mut src = Box::new(orig_src.as_ref().clone());

            let (explicit_proxy_opt, auto_fallback_proxy_opt) =
                match resolve_subscription_proxy_policy(
                    &src,
                    sec_proxy_ports,
                    global_sub_proxy,
                    service_mixed_port,
                ) {
                    Ok(pair) => pair,
                    Err(err_msg) => {
                        let mut final_src = Box::new(src.as_ref().clone());
                        final_src.sub_last_error = err_msg.clone();
                        fetched_results.push(SubFetchResult {
                            id: final_src.id.clone(),
                            nodes: Vec::new(),
                            skipped_count: 0,
                            parse_issues: 0,
                            failed_entries: 1,
                            last_fetch_err: Some(err_msg),
                            updated_src: final_src,
                        });
                        continue;
                    }
                };

            if src.source_type == "amnezia_premium" {
                let mut final_src = Box::new(src.as_ref().clone());
                let mut nodes = Vec::new();
                let mut last_fetch_err = None;
                let mut failed_entries = 0usize;
                match boxed_fut(|| {
                    crate::amnezia_premium::sync_amnezia_premium_source(
                        self,
                        &mut final_src,
                        explicit_proxy_opt.as_deref(),
                        auto_fallback_proxy_opt.as_deref(),
                    )
                })
                .await
                {
                    Ok(_) => {
                        nodes = std::mem::take(&mut final_src.cached_nodes);
                    }
                    Err(err) => {
                        failed_entries = 1;
                        last_fetch_err = Some(format!("{err:#}"));
                    }
                }
                fetched_results.push(SubFetchResult {
                    id: final_src.id.clone(),
                    nodes,
                    skipped_count: 0,
                    parse_issues: 0,
                    failed_entries,
                    last_fetch_err,
                    updated_src: final_src,
                });
                continue;
            }

            let custom_headers = Self::build_core_subscription_custom_headers(&src);
            let entries: Vec<String> = src
                .subscription_urls
                .iter()
                .map(|raw_u| Self::strip_sub_entry_label(raw_u).to_string())
                .filter(|u| !u.is_empty())
                .collect();
            let (send_hwid, src_hwid_val) = Self::resolve_subscription_hwid_args(&src);
            let allow_insecure_tls = src.subscription_insecure;
            let ua_opt = Self::resolve_subscription_user_agent(&src);

            let mut final_src = Box::new(src.as_ref().clone());
            let mut fresh_meta = crate::store::OutboundSource::default();
            let mut had_successful_entry = false;
            let mut nodes: Vec<ParsedProxyNode> = Vec::new();
            let mut seen_node_keys: HashSet<String> = HashSet::new();
            let mut seen_hidden_keys: HashSet<(String, String)> = HashSet::new();
            let mut taken_tags: HashSet<String> = HashSet::new();
            let mut skipped_count = 0usize;
            let mut last_fetch_err: Option<String> = None;
            let mut parse_issues = 0usize;
            let mut failed_entries = 0usize;

            if !src.merged_subscription_ids.is_empty() && entries.is_empty() {
                let mut seen_ids = HashSet::from([src.id.clone()]);
                for dep_id in &src.merged_subscription_ids {
                    let mut stack = vec![dep_id.as_str()];
                    while let Some(cur_id) = stack.pop() {
                        if !seen_ids.insert(cur_id.to_string()) {
                            continue;
                        }
                        if let Some(dep_src) = snapshot.merged_sources.get(cur_id) {
                            for child in &dep_src.merged_subscription_ids {
                                stack.push(child.as_str());
                            }
                            skipped_count += Self::append_deduped_subscription_nodes_with_stats(
                                dep_src.cached_nodes.iter().cloned(),
                                &mut nodes,
                                &mut seen_node_keys,
                                &mut seen_hidden_keys,
                                &mut taken_tags,
                            );
                        }
                    }
                }
            }

            for entry in &entries {
                if Self::is_remote_or_wrapper_sub_entry(entry) {
                    let mut res = boxed_fut(|| {
                        self.try_core_subscription_fetch(
                            entry,
                            ua_opt.as_deref(),
                            send_hwid,
                            src_hwid_val.as_deref(),
                            allow_insecure_tls,
                            explicit_proxy_opt.as_deref(),
                            &custom_headers,
                        )
                    })
                    .await;
                    if let Err(ref first_err) = res
                        && explicit_proxy_opt.is_none()
                        && let Some(fb_px) = auto_fallback_proxy_opt.as_deref()
                        && !is_terminal_subscription_fetch_error(first_err)
                    {
                        let retry_res = boxed_fut(|| {
                            self.try_core_subscription_fetch(
                                entry,
                                ua_opt.as_deref(),
                                send_hwid,
                                src_hwid_val.as_deref(),
                                allow_insecure_tls,
                                Some(fb_px),
                                &custom_headers,
                            )
                        })
                        .await;
                        if retry_res.is_ok() {
                            res = retry_res;
                        }
                    }
                    match res {
                        Ok((core_nodes, stubs, core_meta, ua_used)) => {
                            parse_issues = parse_issues.saturating_add(stubs);
                            had_successful_entry = true;
                            merge_sub_source_metadata(&mut fresh_meta, &core_meta);
                            if src.auto_user_agent {
                                if !ua_used.is_empty() && ua_used != "inline" {
                                    final_src.sub_preferred_user_agent = ua_used;
                                } else if let Some(ref explicit) = ua_opt {
                                    final_src.sub_preferred_user_agent = explicit.clone();
                                }
                            } else {
                                final_src.sub_preferred_user_agent.clear();
                            }
                            skipped_count += stubs;
                            skipped_count += Self::append_deduped_subscription_nodes_with_stats(
                                core_nodes,
                                &mut nodes,
                                &mut seen_node_keys,
                                &mut seen_hidden_keys,
                                &mut taken_tags,
                            );
                        }
                        Err(err_str) => {
                            failed_entries += 1;
                            if last_fetch_err.is_none() {
                                last_fetch_err = Some(format!("{entry}: {err_str}"));
                            }
                        }
                    }
                } else {
                    let payload = Self::subscription_entry_payload(entry);
                    match boxed_fut(|| {
                        self.try_core_subscription_parse(
                            payload.as_bytes(),
                            "",
                            src_hwid_val.as_deref(),
                            None,
                        )
                    })
                    .await
                    {
                        Ok((core_nodes, stubs, core_meta)) => {
                            parse_issues = parse_issues.saturating_add(stubs);
                            had_successful_entry = true;
                            merge_sub_source_metadata(&mut fresh_meta, &core_meta);
                            skipped_count += stubs;
                            skipped_count += Self::append_deduped_subscription_nodes_with_stats(
                                core_nodes,
                                &mut nodes,
                                &mut seen_node_keys,
                                &mut seen_hidden_keys,
                                &mut taken_tags,
                            );
                        }
                        Err(err_str) => {
                            failed_entries += 1;
                            if last_fetch_err.is_none() {
                                last_fetch_err = Some(format!("{entry}: {err_str}"));
                            }
                        }
                    }
                }
            }

            if !nodes.is_empty() {
                if failed_entries == 0 && parse_issues == 0 {
                    last_fetch_err = None;
                }
                if had_successful_entry {
                    apply_refreshed_sub_metadata(&mut final_src, &fresh_meta, true);
                }
            }
            src = final_src;
            fetched_results.push(SubFetchResult {
                id: src.id.clone(),
                nodes,
                skipped_count,
                parse_issues,
                failed_entries,
                last_fetch_err,
                updated_src: src,
            });
        }

        const MAX_STALE_RETRIES: usize = 3;
        let finish_ts = unix_now_secs().max(now);
        let mut applied_source_ids: Vec<String> = Vec::new();
        let mut updated_sources = 0usize;
        let mut total_accepted = 0usize;
        let mut total_skipped = 0usize;
        let mut core_reload_needed = false;
        let mut committed = false;

        // Fast path: check read-only whether any source needs disk persistence before cloning `RouterStoreData`.
        let needs_persist_initial = {
            let guard = self.state.data.read().await;
            sub_results_need_persist(&guard, &snapshot, &fetched_results)
        };
        if !needs_persist_initial {
            let mut d = self.state.data.write().await;
            if !sub_results_need_persist(&d, &snapshot, &fetched_results) {
                let outcome =
                    apply_fetched_sub_results(&mut d, &snapshot, &fetched_results, finish_ts);
                updated_sources = outcome.updated_sources;
                total_accepted = outcome.accepted_nodes;
                total_skipped = outcome.skipped_nodes;
                applied_source_ids = outcome.applied_source_ids;
                self.state.bump_generation();
                crate::ubus_bridge::sync_from_store_to_json_and_cache(&d);
                committed = true;
            }
        }

        if !committed {
            for attempt in 0..MAX_STALE_RETRIES {
                let (expected_generation, expected_fingerprint, mut candidate) = {
                    let guard = self.state.data.read().await;
                    if !sub_results_need_persist(&guard, &snapshot, &fetched_results) {
                        drop(guard);
                        let mut d = self.state.data.write().await;
                        if !sub_results_need_persist(&d, &snapshot, &fetched_results) {
                            let outcome = apply_fetched_sub_results(
                                &mut d,
                                &snapshot,
                                &fetched_results,
                                finish_ts,
                            );
                            updated_sources = outcome.updated_sources;
                            total_accepted = outcome.accepted_nodes;
                            total_skipped = outcome.skipped_nodes;
                            applied_source_ids = outcome.applied_source_ids;
                            self.state.bump_generation();
                            crate::ubus_bridge::sync_from_store_to_json_and_cache(&d);
                            committed = true;
                            break;
                        }
                        continue;
                    }
                    (
                        self.state.store_generation(),
                        transaction::compute_store_fingerprint(&guard),
                        Box::new(guard.clone()),
                    )
                };
                let outcome = apply_fetched_sub_results(
                    &mut candidate,
                    &snapshot,
                    &fetched_results,
                    finish_ts,
                );
                updated_sources = outcome.updated_sources;
                total_accepted = outcome.accepted_nodes;
                total_skipped = outcome.skipped_nodes;
                core_reload_needed = outcome.core_reload_needed;
                applied_source_ids = outcome.applied_source_ids;

                let precondition = transaction::CommitPrecondition {
                    expected_generation,
                    expected_fingerprint,
                };
                match boxed_fut(|| {
                    transaction::commit_transaction_boxed_checked(
                        &self.state,
                        candidate,
                        "subscription",
                        precondition,
                    )
                })
                .await
                {
                    Ok(_) => {
                        let current = self.state.data.read().await;
                        crate::ubus_bridge::sync_from_store_to_json_and_cache(&current);
                        committed = true;
                        break;
                    }
                    Err(e)
                        if e.downcast_ref::<transaction::StaleTransactionError>()
                            .is_some() =>
                    {
                        if attempt + 1 < MAX_STALE_RETRIES {
                            continue;
                        }
                        self.state.live.write().await.push_event(
                            "warn",
                            "subscription",
                            "Subscription commit skipped after concurrent config updates (concurrent edits preserved)",
                        );
                        return Ok(SubscriptionRefreshStats::default());
                    }
                    Err(e) => {
                        self.state.live.write().await.push_event(
                            "warn",
                            "subscription",
                            &format!(
                                "Subscription state commit skipped (in-memory timestamp kept): {e:#}"
                            ),
                        );
                        return Err(e);
                    }
                }
            }
        }

        if committed
            && core_reload_needed
            && !self.is_manually_stopped()
            && let Err(err) = boxed_fut(|| self.apply_or_reload()).await
        {
            eprintln!("[tachyon] subscription refresh apply_or_reload failed: {err:#}");
            self.state.live.write().await.push_event(
                "warn",
                "subscription",
                &format!("Перезагрузка ядра после обновления подписки не выполнена: {err:#}"),
            );
        }

        // A discarded response must not delay the next refresh of the edited source.
        if committed && !applied_source_ids.is_empty() {
            let mut attempts = self.sub_last_attempt.lock().await;
            for id in applied_source_ids {
                attempts.insert(id, finish_ts);
            }
        }
        Ok(SubscriptionRefreshStats {
            updated_sources,
            accepted: total_accepted,
            skipped: total_skipped,
        })
    }

    pub async fn refresh_all_subscriptions(&self) -> anyhow::Result<usize> {
        self.refresh_subscription_source("").await
    }

    pub(crate) fn resolve_source_proxy_urls(
        store: &crate::store::RouterStoreData,
        eff_core_cfg: &Path,
        src: &crate::store::OutboundSource,
    ) -> (Option<String>, Option<String>) {
        let eff_core_cfg_str = eff_core_cfg.to_string_lossy();
        let lists_mixed_port =
            read_inbound_port_from_config(&eff_core_cfg_str, "download-lists-mixed-in");
        let service_mixed_port = read_service_mixed_port_from_config(&eff_core_cfg_str);
        let section_proxy_ports: HashMap<String, u16> = store
            .sections
            .iter()
            .filter(|section| {
                section.enabled && section.mixed_proxy_enabled && section.mixed_proxy_port > 0
            })
            .map(|section| (section.id.clone(), section.mixed_proxy_port))
            .collect();
        let global_sub_proxy = if store.settings.download_lists_via_proxy {
            lists_mixed_port
                .or_else(|| {
                    section_proxy_ports
                        .get(&store.settings.download_lists_via_proxy_section)
                        .copied()
                })
                .or(service_mixed_port)
        } else {
            None
        };
        let explicit_proxy_opt = if src.download_via_proxy_enabled {
            section_proxy_ports
                .get(&src.download_via_proxy_section)
                .copied()
                .or(global_sub_proxy)
                .or(service_mixed_port)
        } else {
            global_sub_proxy
        }
        .map(|p| format!("http://127.0.0.1:{p}"));
        let auto_fallback_proxy_opt = if explicit_proxy_opt.is_none() {
            service_mixed_port
                .or_else(|| section_proxy_ports.values().copied().min())
                .map(|p| format!("http://127.0.0.1:{p}"))
        } else {
            None
        };
        (explicit_proxy_opt, auto_fallback_proxy_opt)
    }

    pub async fn sync_amnezia_premium_source_by_id(
        &self,
        source_id: &str,
    ) -> anyhow::Result<crate::amnezia_premium::AmneziaPremiumSyncReport> {
        let _guard = self.sub_refresh_lock.lock().await;
        let (orig_src, explicit_proxy_opt, auto_fallback_proxy_opt) = {
            let d = self.state.data.read().await;
            let eff_core_cfg = Self::effective_core_config_path_for(&self.state, &d.settings);
            let src = d
                .outbound_sources
                .iter()
                .find(|s| s.id == source_id)
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("Source '{source_id}' not found"))?;
            if src.source_type != "amnezia_premium" {
                anyhow::bail!("Source '{source_id}' is not an amnezia_premium source");
            }
            let (ep, fp) = Self::resolve_source_proxy_urls(&d, &eff_core_cfg, &src);
            (src, ep, fp)
        };

        let mut working = orig_src.clone();
        let sync_res = crate::amnezia_premium::sync_amnezia_premium_source(
            self,
            &mut working,
            explicit_proxy_opt.as_deref(),
            auto_fallback_proxy_opt.as_deref(),
        )
        .await;

        let now = unix_now_secs();
        let mut core_reload_needed = false;
        let mut persist_needed = false;

        let mut candidate = {
            let d = self.state.data.read().await;
            d.clone()
        };
        if let Some(slot) = candidate
            .outbound_sources
            .iter_mut()
            .find(|s| s.id == source_id && s.source_type == "amnezia_premium")
        {
            if slot.amnezia_device_uuid != working.amnezia_device_uuid
                || slot.amnezia_wg_privkey != working.amnezia_wg_privkey
                || slot.amnezia_xray_uuid != working.amnezia_xray_uuid
            {
                slot.amnezia_device_uuid = working.amnezia_device_uuid.clone();
                slot.amnezia_wg_privkey = working.amnezia_wg_privkey.clone();
                slot.amnezia_xray_uuid = working.amnezia_xray_uuid.clone();
                persist_needed = true;
            }
            if amnezia_meta_material_changed(
                slot.amnezia_premium_meta.as_deref(),
                working.amnezia_premium_meta.as_deref(),
            ) {
                slot.amnezia_premium_meta = working.amnezia_premium_meta.clone();
                persist_needed = true;
            } else if working.amnezia_premium_meta.is_some() {
                slot.amnezia_premium_meta = working.amnezia_premium_meta.clone();
            }
            match &sync_res {
                Ok(_) => {
                    let nodes_changed =
                        !nodes_materially_equal(&slot.cached_nodes, &working.cached_nodes);
                    if nodes_changed {
                        slot.cached_nodes = working.cached_nodes.clone();
                        core_reload_needed = true;
                        persist_needed = true;
                    }
                    if slot.sub_expire_unix != working.sub_expire_unix
                        || slot.sub_title != working.sub_title
                        || !slot.sub_last_error.is_empty()
                    {
                        slot.sub_expire_unix = working.sub_expire_unix;
                        slot.sub_title = working.sub_title.clone();
                        slot.sub_last_error.clear();
                        persist_needed = true;
                    }
                    slot.last_updated_unix = working.last_updated_unix.max(now);
                    slot.sub_guard_status.clear();
                    slot.sub_guard_reason.clear();
                    slot.sub_impacted_sections.clear();
                }
                Err(err) => {
                    let msg = format!("{err:#}");
                    if slot.sub_last_error != msg {
                        slot.sub_last_error = msg;
                        persist_needed = true;
                    }
                    if working.sub_expire_unix > 0
                        && slot.sub_expire_unix != working.sub_expire_unix
                    {
                        slot.sub_expire_unix = working.sub_expire_unix;
                        persist_needed = true;
                    }
                }
            }
        }
        if persist_needed {
            transaction::commit_transaction(&self.state, candidate).await?;
            let cur = self.state.data.read().await;
            crate::ubus_bridge::sync_from_store_to_json_and_cache(&cur);
        } else {
            let mut d = self.state.data.write().await;
            if let Some(slot) = d
                .outbound_sources
                .iter_mut()
                .find(|s| s.id == source_id && s.source_type == "amnezia_premium")
            {
                slot.last_updated_unix = working.last_updated_unix.max(now);
                slot.amnezia_premium_meta = working.amnezia_premium_meta.clone();
            }
            self.state.bump_generation();
            crate::ubus_bridge::sync_from_store_to_json_and_cache(&d);
        }
        self.sub_last_attempt
            .lock()
            .await
            .insert(source_id.to_string(), now);

        if core_reload_needed && !self.is_manually_stopped() {
            let _ = boxed_fut(|| self.apply_or_reload()).await;
        }

        sync_res
    }

    pub async fn revoke_amnezia_premium_source(
        &self,
        src: &crate::store::OutboundSource,
    ) -> anyhow::Result<Value> {
        let (explicit_proxy_opt, auto_fallback_proxy_opt) = {
            let d = self.state.data.read().await;
            let eff_core_cfg = Self::effective_core_config_path_for(&self.state, &d.settings);
            Self::resolve_source_proxy_urls(&d, &eff_core_cfg, src)
        };
        crate::amnezia_premium::revoke_amnezia_premium_config(
            self,
            src,
            explicit_proxy_opt.as_deref(),
            auto_fallback_proxy_opt.as_deref(),
        )
        .await
    }

    pub async fn refresh_due_subscriptions(&self, target: Option<&str>) -> anyhow::Result<usize> {
        let candidate = self.state.data.read().await;
        let mut last_attempts = self.sub_last_attempt.lock().await;
        if !last_attempts.is_empty() {
            let active_ids: HashSet<&str> = candidate
                .outbound_sources
                .iter()
                .filter(|src| src.source_type == "subscription")
                .map(|src| src.id.as_str())
                .collect();
            // Disabled subscriptions retain their retry timing. Deleted or converted
            // sources no longer need entries in the in-memory attempt map.
            last_attempts.retain(|id, _| active_ids.contains(id.as_str()));
        }
        let target_ids = target
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
            .and_then(|t| resolve_subscription_target_ids(&candidate, t));
        let now = unix_now_secs();
        let mut due_ids: Vec<String> = Vec::new();
        for src in &candidate.outbound_sources {
            if let Some(ref ids) = target_ids
                && !ids.contains(&src.id)
            {
                continue;
            }
            let last_attempt = last_attempts.get(&src.id).copied().unwrap_or(0);
            if subscription_source_is_due(src, last_attempt, now) {
                due_ids.push(src.id.clone());
            }
        }
        drop(last_attempts);
        drop(candidate);

        let mut total_updated = 0usize;
        for id in due_ids {
            let _guard = self.sub_refresh_lock.lock().await;
            // A previous tick may have refreshed this source while this tick
            // waited for the lock; only the first one should go to the network.
            let last_attempt = self
                .sub_last_attempt
                .lock()
                .await
                .get(&id)
                .copied()
                .unwrap_or(0);
            let still_due = {
                let d = self.state.data.read().await;
                d.outbound_sources
                    .iter()
                    .find(|s| s.id == id)
                    .is_some_and(|src| {
                        subscription_source_is_due(src, last_attempt, unix_now_secs())
                    })
            };
            if !still_due {
                continue;
            }
            if let Ok(cnt) = boxed_fut(|| self.refresh_subscription_source_locked(&id)).await {
                total_updated += cnt;
            }
        }
        Ok(total_updated)
    }
}
