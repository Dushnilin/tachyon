//! Static asset resolver for the standalone web UI (`/*`).
//!
//! Serves pre-compressed `.gz` assets when the client advertises `gzip` in
//! `Accept-Encoding`, with strict path-traversal rejection and SPA fallback
//! to `index.html`.

use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedUiAsset {
    pub path: PathBuf,
    pub content_type: &'static str,
    pub size: u64,
    pub etag: String,
    pub is_gzip: bool,
    pub needs_decompress: bool,
    pub is_immutable: bool,
}

fn candidate_ui_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(env_dir) = std::env::var_os("TACHYON_UI_DIR")
        && !env_dir.is_empty()
    {
        roots.push(PathBuf::from(env_dir));
    }
    let p = crate::platform::paths();
    roots.push(p.share_dir.join("ui"));
    roots.push(p.share_dir.join("www/ui"));
    roots.push(PathBuf::from("/usr/share/tachyon/ui"));
    roots.push(PathBuf::from("ui/dist"));
    roots
}

fn sanitize_rel_path(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim().trim_start_matches('/');
    if trimmed.is_empty() {
        return Some(PathBuf::new());
    }
    if trimmed.contains('\0') || trimmed.contains('\\') || trimmed.contains(':') {
        return None;
    }
    let mut clean = PathBuf::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_str()?;
                if s.is_empty() || s == "." || s == ".." {
                    return None;
                }
                clean.push(s);
            }
            Component::CurDir => continue,
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    Some(clean)
}

fn has_static_extension(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some(
            "html"
                | "js"
                | "mjs"
                | "css"
                | "svg"
                | "json"
                | "woff2"
                | "woff"
                | "png"
                | "jpg"
                | "jpeg"
                | "webp"
                | "ico"
                | "txt"
                | "map"
        )
    )
}

pub fn content_type_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml; charset=utf-8",
        Some("json" | "map") => "application/json; charset=utf-8",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn build_resolved_asset(
    path: PathBuf,
    content_type: &'static str,
    etag_prefix: &str,
    is_gzip: bool,
    needs_decompress: bool,
    is_immutable: bool,
) -> Option<ResolvedUiAsset> {
    if !path.is_file() {
        return None;
    }
    let meta = std::fs::metadata(&path).ok()?;
    let size = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Some(ResolvedUiAsset {
        path,
        content_type,
        size,
        etag: format!("\"{etag_prefix}-{size}-{mtime}\""),
        is_gzip,
        needs_decompress,
        is_immutable,
    })
}

fn stat_asset_in_root(
    root: &Path,
    rel: &Path,
    accept_gzip: bool,
    is_immutable: bool,
) -> Option<ResolvedUiAsset> {
    let target = root.join(rel);
    if !target.starts_with(root) {
        return None;
    }
    let content_type = content_type_for_path(&target);
    let mut gz_os = target.as_os_str().to_os_string();
    gz_os.push(".gz");
    let gz_path = PathBuf::from(gz_os);

    if accept_gzip
        && let Some(asset) = build_resolved_asset(
            gz_path.clone(),
            content_type,
            "ui-gz",
            true,
            false,
            is_immutable,
        )
    {
        return Some(asset);
    }
    if let Some(asset) =
        build_resolved_asset(target, content_type, "ui", false, false, is_immutable)
    {
        return Some(asset);
    }
    if !accept_gzip
        && let Some(asset) =
            build_resolved_asset(gz_path, content_type, "ui-plain", false, true, is_immutable)
    {
        return Some(asset);
    }
    None
}

pub fn resolve_ui_asset_in_roots(
    roots: &[PathBuf],
    raw_rel: &str,
    accept_gzip: bool,
) -> Option<ResolvedUiAsset> {
    let clean_rel = sanitize_rel_path(raw_rel)?;
    let is_assets_prefix = clean_rel
        .components()
        .next()
        .and_then(|c| c.as_os_str().to_str())
        == Some("assets");
    let want_index = clean_rel.as_os_str().is_empty()
        || (!is_assets_prefix && !has_static_extension(&clean_rel));
    let target_rel = if want_index {
        PathBuf::from("index.html")
    } else {
        clean_rel
    };
    let is_immutable = is_assets_prefix && !want_index;

    for root in roots {
        if let Some(asset) = stat_asset_in_root(root, &target_rel, accept_gzip, is_immutable) {
            return Some(asset);
        }
    }
    None
}

pub fn resolve_ui_asset(raw_rel: &str, accept_gzip: bool) -> Option<ResolvedUiAsset> {
    let roots = candidate_ui_roots();
    resolve_ui_asset_in_roots(&roots, raw_rel, accept_gzip)
}

#[cfg(test)]
pub fn resolve_ui_asset_with_override(
    override_dir: Option<&Path>,
    raw_rel: &str,
    accept_gzip: bool,
) -> Option<ResolvedUiAsset> {
    if let Some(dir) = override_dir {
        return resolve_ui_asset_in_roots(&[dir.to_path_buf()], raw_rel, accept_gzip);
    }
    resolve_ui_asset(raw_rel, accept_gzip)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tachyon_ui_static_{label}_{}_{}",
            std::process::id(),
            crate::crypto_gen::generate_hex(4)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).expect("create assets dir");
        dir
    }

    #[test]
    fn test_resolve_ui_asset_prefers_gzip_when_accepted_and_falls_back_otherwise() {
        let dir = make_temp_dir("gzip");
        let js_path = dir.join("assets/app-1234.js");
        let gz_path = dir.join("assets/app-1234.js.gz");
        std::fs::write(&js_path, b"console.log('hello');").expect("write js");
        std::fs::write(&gz_path, b"\x1f\x8b\x08\x00").expect("write gz");

        let with_gz =
            resolve_ui_asset_in_roots(std::slice::from_ref(&dir), "assets/app-1234.js", true)
                .expect("asset with gz");
        assert!(with_gz.is_gzip);
        assert!(!with_gz.needs_decompress);
        assert!(with_gz.is_immutable);
        assert_eq!(
            with_gz.content_type,
            "application/javascript; charset=utf-8"
        );
        assert!(with_gz.etag.starts_with("\"ui-gz-"));
        assert_eq!(with_gz.path, gz_path);

        let without_gz =
            resolve_ui_asset_in_roots(std::slice::from_ref(&dir), "assets/app-1234.js", false)
                .expect("asset without gz");
        assert!(!without_gz.is_gzip);
        assert!(!without_gz.needs_decompress);
        assert!(without_gz.is_immutable);
        assert!(without_gz.etag.starts_with("\"ui-"));
        assert_eq!(without_gz.path, js_path);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_resolve_ui_asset_rejects_path_traversal() {
        let dir = make_temp_dir("traversal");
        std::fs::write(dir.join("index.html"), b"<!doctype html>").expect("write index");
        for bad in [
            "../secret.txt",
            "assets/../../etc/passwd",
            "..\\windows\\system32",
            "a\0b.js",
            "C:/windows/win.ini",
        ] {
            assert!(
                resolve_ui_asset_in_roots(std::slice::from_ref(&dir), bad, true).is_none(),
                "path traversal must be rejected: {bad:?}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_resolve_ui_asset_gz_only_sets_needs_decompress_for_non_gzip_client() {
        let dir = make_temp_dir("gz_only");
        let gz_path = dir.join("assets/app-1234.js.gz");
        std::fs::write(&gz_path, b"\x1f\x8b\x08\x00").expect("write gz");

        let with_gz =
            resolve_ui_asset_in_roots(std::slice::from_ref(&dir), "assets/app-1234.js", true)
                .expect("asset with gz");
        assert!(with_gz.is_gzip);
        assert!(!with_gz.needs_decompress);
        assert!(with_gz.is_immutable);
        assert_eq!(
            with_gz.content_type,
            "application/javascript; charset=utf-8"
        );
        assert!(with_gz.etag.starts_with("\"ui-gz-"));
        assert_eq!(with_gz.path, gz_path);

        let without_gz =
            resolve_ui_asset_in_roots(std::slice::from_ref(&dir), "assets/app-1234.js", false)
                .expect("gz-only asset should still resolve for non-gzip client");
        assert!(!without_gz.is_gzip);
        assert!(without_gz.needs_decompress);
        assert!(without_gz.is_immutable);
        assert_eq!(
            without_gz.content_type,
            "application/javascript; charset=utf-8"
        );
        assert!(without_gz.etag.starts_with("\"ui-plain-"));
        assert_ne!(without_gz.etag, with_gz.etag);
        assert_eq!(without_gz.path, gz_path);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_resolve_ui_asset_spa_index_and_mime_types() {
        let dir = make_temp_dir("spa");
        std::fs::write(dir.join("index.html"), b"<!doctype html>").expect("write index");
        std::fs::write(dir.join("assets/style.css"), b"body{}").expect("write css");
        std::fs::write(dir.join("logo.svg"), b"<svg/>").expect("write svg");

        for route in ["", "/", "dashboard", "settings/network", "outbounds"] {
            let asset = resolve_ui_asset_in_roots(std::slice::from_ref(&dir), route, false)
                .expect("spa index");
            assert_eq!(asset.content_type, "text/html; charset=utf-8");
            assert!(!asset.is_immutable);
            assert!(asset.path.ends_with("index.html"));
        }

        let css = resolve_ui_asset_in_roots(std::slice::from_ref(&dir), "assets/style.css", false)
            .expect("css");
        assert_eq!(css.content_type, "text/css; charset=utf-8");
        assert!(css.is_immutable);

        let svg =
            resolve_ui_asset_in_roots(std::slice::from_ref(&dir), "logo.svg", false).expect("svg");
        assert_eq!(svg.content_type, "image/svg+xml; charset=utf-8");
        assert!(!svg.is_immutable);

        assert!(
            resolve_ui_asset_in_roots(std::slice::from_ref(&dir), "assets/missing.js", false)
                .is_none()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
