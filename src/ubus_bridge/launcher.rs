use super::*;

pub(super) fn write_file_if_changed(path: &Path, content: &str) -> std::io::Result<bool> {
    if let Ok(existing) = std::fs::read_to_string(path)
        && existing == content
    {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, content.as_bytes())?;
    Ok(true)
}

pub(super) fn render_luci_launcher_js(
    port: u16,
    web_base_path: &str,
    custom_url: &str,
    auto_open: bool,
) -> String {
    let norm_path = {
        let trimmed = web_base_path.trim();
        if trimmed.is_empty() || trimmed == "/" {
            "/".to_string()
        } else if trimmed.starts_with('/') {
            trimmed.to_string()
        } else {
            format!("/{trimmed}")
        }
    };
    let port_json = port.to_string();
    let path_json = serde_json::to_string(&norm_path).unwrap_or_else(|_| "\"/\"".to_string());
    let norm_custom_url = crate::store::normalize_luci_launcher_url(custom_url);
    let custom_url_json =
        serde_json::to_string(&norm_custom_url).unwrap_or_else(|_| "\"\"".to_string());
    let auto_open_json = if auto_open { "true" } else { "false" };

    format!(
        r#"// Managed by Tachyon (settings: luci_launcher_url, luci_launcher_auto_open)
'use strict';
'require view';

return view.extend({{
	load: function() {{
		return Promise.resolve();
	}},

	render: function() {{
		var port = {port_json};
		var basePath = {path_json};
		var customUrl = {custom_url_json};
		var autoOpen = {auto_open_json};
		var rawHost = window.location.hostname || '192.168.1.1';
		var host = rawHost.indexOf(':') !== -1 && rawHost.charAt(0) !== '['
			? '[' + rawHost + ']'
			: rawHost;
		var targetUrl = customUrl ? customUrl : ('http://' + host + ':' + port + basePath);
		var isRu = (document.documentElement.lang || navigator.language || '')
			.toLowerCase()
			.indexOf('ru') === 0;

		var popupOpened = false;
		if (autoOpen) {{
			try {{
				var win = window.open(targetUrl, '_blank', 'noopener,noreferrer');
				if (win) {{
					popupOpened = true;
				}}
			}} catch (e) {{}}
		}}

		var titleText = 'Tachyon';
		var descText = popupOpened
			? (isRu
				? 'Веб-панель Tachyon открыта в новой вкладке браузера.'
				: 'Tachyon web panel has been opened in a new browser tab.')
			: (isRu
				? 'Нажмите кнопку ниже, чтобы открыть веб-панель управления Tachyon.'
				: 'Click the button below to open the Tachyon control panel.');
		var openNewTabLabel = isRu ? 'Открыть в новой вкладке' : 'Open in new tab';
		var openHereLabel = isRu ? 'Открыть в этой вкладке' : 'Open in current tab';

		return E('div', {{
			'class': 'cbi-map',
			'style': 'max-width: 640px; margin: 28px auto; padding: 24px 28px; border-radius: 12px; background: rgba(24, 24, 28, 0.92); border: 1px solid rgba(255, 255, 255, 0.10); color: #f4f4f6; box-shadow: 0 12px 32px rgba(0, 0, 0, 0.28);'
		}}, [
			E('div', {{ 'style': 'display: flex; align-items: center; gap: 12px; margin-bottom: 12px;' }}, [
				E('div', {{
					'style': 'width: 36px; height: 36px; border-radius: 9px; display: flex; align-items: center; justify-content: center; background: rgba(255, 255, 255, 0.07); border: 1px solid rgba(255, 255, 255, 0.12); font-weight: 700; font-size: 16px; color: #e4e4e7;'
				}}, 'T'),
				E('div', {{}}, [
					E('h2', {{ 'style': 'margin: 0; font-size: 18px; line-height: 1.3; font-weight: 600; color: #fafafa;' }}, titleText),
					E('div', {{ 'style': 'font-size: 12px; color: #a1a1aa; font-variant-numeric: tabular-nums;' }}, targetUrl)
				])
			]),
			E('p', {{ 'style': 'margin: 0 0 20px 0; font-size: 14px; line-height: 1.5; color: #d4d4d8;' }}, descText),
			E('div', {{ 'style': 'display: flex; flex-wrap: wrap; gap: 10px;' }}, [
				E('a', {{
					'class': 'cbi-button cbi-button-apply',
					'href': targetUrl,
					'target': '_blank',
					'rel': 'noopener noreferrer',
					'style': 'text-decoration: none; display: inline-flex; align-items: center; padding: 8px 16px; border-radius: 8px; font-weight: 500;'
				}}, openNewTabLabel),
				E('a', {{
					'class': 'cbi-button',
					'href': targetUrl,
					'style': 'text-decoration: none; display: inline-flex; align-items: center; padding: 8px 16px; border-radius: 8px;'
				}}, openHereLabel)
			])
		]);
	}},

	handleSaveApply: null,
	handleSave: null,
	handleReset: null
}});
"#
    )
}

/// Registers a lightweight `Services -> Tachyon` (`Службы -> Tachyon`) launcher entry in OpenWrt LuCI
/// if LuCI is installed on the router. Writes files only when content actually changes to prevent flash wear.
pub async fn ensure_luci_launcher_installed_in(
    root: &Path,
    port: u16,
    web_base_path: &str,
    custom_url: &str,
    auto_open: bool,
) -> bool {
    let menu_dir = root.join("usr/share/luci/menu.d");
    let acl_dir = root.join("usr/share/rpcd/acl.d");
    if !menu_dir.is_dir() || !acl_dir.is_dir() {
        return false;
    }

    let menu_json = r#"{
	"admin/services/tachyon": {
		"title": "Tachyon",
		"order": 42,
		"action": {
			"type": "view",
			"path": "tachyon/launcher"
		},
		"depends": {
			"acl": [ "luci-app-tachyon-launcher" ]
		}
	}
}
"#;

    let acl_json = r#"{
	"luci-app-tachyon-launcher": {
		"description": "Grant access to Tachyon web panel launcher in LuCI",
		"read": {
			"ubus": {
				"system": [ "board" ]
			}
		}
	}
}
"#;

    let launcher_js = render_luci_launcher_js(port, web_base_path, custom_url, auto_open);

    let menu_path = menu_dir.join("tachyon-launcher.json");
    let acl_path = acl_dir.join("tachyon-launcher.json");
    let view_path = root.join("www/luci-static/resources/view/tachyon/launcher.js");

    let mut changed = false;
    if let Ok(true) = write_file_if_changed(&menu_path, menu_json) {
        changed = true;
    }
    if let Ok(true) = write_file_if_changed(&acl_path, acl_json) {
        changed = true;
    }
    let preserve_custom_js = std::fs::read_to_string(&view_path)
        .map(|raw| raw.contains("// tachyon:no-overwrite"))
        .unwrap_or(false);
    if !preserve_custom_js && let Ok(true) = write_file_if_changed(&view_path, &launcher_js) {
        changed = true;
    }
    changed
}

pub async fn sync_router_luci_launcher(
    port: u16,
    web_base_path: &str,
    custom_url: &str,
    auto_open: bool,
) {
    if !cfg!(target_os = "linux") || crate::platform::is_entware() {
        return;
    }
    let changed = ensure_luci_launcher_installed_in(
        Path::new("/"),
        port,
        web_base_path,
        custom_url,
        auto_open,
    )
    .await;
    if changed {
        if let Ok(entries) = std::fs::read_dir("/tmp") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let name_str = name.to_string_lossy();
                if name_str == "luci-indexcache" || name_str.starts_with("luci-indexcache.") {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        let _ = std::fs::remove_dir_all("/tmp/luci-modulecache");
        let _ = Command::new("/etc/init.d/rpcd")
            .arg("reload")
            .output()
            .await;
    }
}
