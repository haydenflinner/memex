//! Safe static-file responder for ejected root marketing sites (`vannevar/dist`, `site/dist`).
//!
//! Supports Astro clean-URL layouts (`/forms` → `forms/index.html` or `forms.html`),
//! custom `404.html` responses, and Cloudflare-style `_headers` rules (CSP,
//! `Cache-Control`, `X-Robots-Tag`, `Content-Type` overrides).

use std::path::{Component, Path, PathBuf};

/// One resolved static file ready to answer a `GET` or `HEAD` request.
#[derive(Debug, Clone)]
pub struct StaticFile {
    pub bytes: Vec<u8>,
    pub content_type: String,
    pub extra_headers: Vec<(String, String)>,
}

/// Resolve `request_path` inside `root` with strict path containment.
pub fn resolve_asset(root: &Path, request_path: &str) -> Option<StaticFile> {
    if request_path.contains('\0') {
        return None;
    }
    let trimmed = request_path.trim_start_matches('/');
    // Never serve `_headers` itself as a public asset.
    if trimmed == "_headers" {
        return None;
    }
    let mut rel = PathBuf::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(part) => rel.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }

    let canon_root = std::fs::canonicalize(root).ok()?;
    let candidates = asset_candidates(&canon_root, &rel);
    for candidate in candidates {
        let Ok(canon) = std::fs::canonicalize(&candidate) else {
            continue;
        };
        if !canon.starts_with(&canon_root) || !canon.is_file() {
            continue;
        }
        let bytes = std::fs::read(&canon).ok()?;
        let mut content_type = content_type_for(&canon).to_owned();
        let mut extra_headers = Vec::new();
        for (k, v) in matching_headers(&canon_root, request_path) {
            if k.eq_ignore_ascii_case("content-type") {
                content_type = v;
            } else {
                extra_headers.push((k, v));
            }
        }
        return Some(StaticFile {
            bytes,
            content_type,
            extra_headers,
        });
    }
    None
}

/// Resolve `404.html` from `root`, if present, for missing non-API paths.
pub fn resolve_not_found(root: &Path) -> Option<StaticFile> {
    let canon_root = std::fs::canonicalize(root).ok()?;
    let canon = std::fs::canonicalize(canon_root.join("404.html")).ok()?;
    if !canon.starts_with(&canon_root) || !canon.is_file() {
        return None;
    }
    let bytes = std::fs::read(&canon).ok()?;
    let extra_headers = matching_headers(&canon_root, "/404.html")
        .into_iter()
        .filter(|(k, _)| !k.eq_ignore_ascii_case("content-type"))
        .collect();
    Some(StaticFile {
        bytes,
        content_type: "text/html; charset=utf-8".to_owned(),
        extra_headers,
    })
}

fn matching_headers(canon_root: &Path, request_path: &str) -> Vec<(String, String)> {
    let Ok(raw) = std::fs::read_to_string(canon_root.join("_headers")) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut current_pattern: Option<String> = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indented = line.starts_with(' ') || line.starts_with('\t');
        if !indented {
            // Host-qualified rules (e.g. `https://staging.vannevar.tech/*`) only match that host;
            // path rules starting with `/` match local/origin-neutral requests.
            current_pattern = if trimmed.starts_with('/') {
                Some(trimmed.to_owned())
            } else {
                None
            };
            continue;
        }
        let Some(pat) = &current_pattern else {
            continue;
        };
        if !pattern_matches(pat, request_path) {
            continue;
        }
        if let Some((name, val)) = trimmed.split_once(':') {
            let name = name.trim();
            let val = val.trim();
            if !name.is_empty() && !val.is_empty() {
                out.push((name.to_owned(), val.to_owned()));
            }
        }
    }
    out
}

fn pattern_matches(pattern: &str, path: &str) -> bool {
    if let Some(prefix) = pattern.strip_suffix('*') {
        path.starts_with(prefix)
    } else {
        path == pattern
    }
}

fn asset_candidates(root: &Path, rel: &Path) -> Vec<PathBuf> {
    if rel.as_os_str().is_empty() {
        return vec![root.join("index.html")];
    }
    let direct = root.join(rel);
    let mut out = vec![direct.clone()];
    if rel.extension().is_none() {
        out.push(direct.join("index.html"));
        let mut with_html = direct.as_os_str().to_os_string();
        with_html.push(".html");
        out.push(PathBuf::from(with_html));
    }
    out
}

pub fn content_type_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js" | "mjs") => "application/javascript; charset=utf-8",
        Some("json" | "webmanifest") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("avif") => "image/avif",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("vtt") => "text/vtt; charset=utf-8",
        Some("txt") => "text/plain; charset=utf-8",
        Some("xml") => "application/xml; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("pdf") => "application/pdf",
        _ => "application/octet-stream",
    }
}
