//! Zero-dependency loopback static asset server for bundled `dist-lit` web assets.
//!
//! Serves `<app-bundle>/Contents/Resources/web/` on `127.0.0.1:0` with strict
//! path-traversal rejection, proper MIME & `.wasm.br` headers, COOP/COEP
//! isolation headers, offline-first `/library.json` sanitization, and SPA
//! fallback to `index.html`.

use serde_json::Value;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

const MAX_REQUEST_BYTES: usize = 16 * 1024;
const STREAM_TIMEOUT: Duration = Duration::from_secs(5);

/// Resolved web app launch target for `Memex.app`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LaunchTarget {
    /// Explicitly specified via `--url` or `MEMEX_URL` / `MEMEX_MAC_URL` / `NINA_QUICK_MEMEX_URL`.
    Explicit(String),
    /// Bundled offline-first `Contents/Resources/web/` directory containing `index.html`.
    LocalBundle(PathBuf),
    /// Hosted editor fallback (`https://app.vannevar.tech/`).
    Hosted(String),
}

/// Locate `<app-bundle>/Contents/Resources/web` relative to an executable in
/// `<app-bundle>/Contents/MacOS/<exe>`.
pub fn bundled_web_dir(exe_path: &Path) -> Option<PathBuf> {
    let macos_dir = exe_path.parent()?;
    if !macos_dir.ends_with("Contents/MacOS") {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    let web_dir = contents_dir.join("Resources").join("web");
    if web_dir.join("index.html").is_file() {
        Some(web_dir)
    } else {
        None
    }
}

/// Resolve the launch target in priority order:
/// 1. Explicit `--url` CLI argument
/// 2. `MEMEX_URL` (or legacy `MEMEX_MAC_URL` / `NINA_QUICK_MEMEX_URL`) env var
/// 3. `<app-bundle>/Contents/Resources/web/index.html` if present
/// 4. `https://app.vannevar.tech/` fallback
pub fn resolve_launch_target(
    cli_url: Option<&str>,
    env: impl Fn(&str) -> Option<String>,
    exe_path: Option<&Path>,
) -> LaunchTarget {
    if let Some(url) = cli_url.map(str::trim).filter(|s| !s.is_empty()) {
        return LaunchTarget::Explicit(url.to_string());
    }
    for key in ["MEMEX_URL", "MEMEX_MAC_URL", "NINA_QUICK_MEMEX_URL"] {
        if let Some(url) = env(key).map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
            return LaunchTarget::Explicit(url);
        }
    }
    if let Some(dir) = exe_path.and_then(bundled_web_dir) {
        return LaunchTarget::LocalBundle(dir);
    }
    LaunchTarget::Hosted(crate::HOSTED.to_string())
}

/// Content-Type for bundled Memex static assets.
pub fn mime_type(path: &Path) -> &'static str {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if name.ends_with(".wasm.br") {
        return "application/wasm";
    }
    if name.ends_with(".wasm.gz") {
        // Served raw (no Content-Encoding) so `wasmload.lina` sniffs `1f 8b`
        // and streams through `DecompressionStream("gzip")`.
        return "application/octet-stream";
    }
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "application/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("wasm") => "application/wasm",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("ico") => "image/x-icon",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("ttf") => "font/ttf",
        Some("json" | "webmanifest") => "application/json; charset=utf-8",
        Some("memex" | "lina" | "txt" | "dlen") => "text/plain; charset=utf-8",
        Some("loro") => "application/octet-stream",
        _ => "application/octet-stream",
    }
}

/// Optional `Content-Encoding` header for pre-compressed assets.
pub fn content_encoding(path: &Path) -> Option<&'static str> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if name.ends_with(".wasm.br") {
        Some("br")
    } else {
        None
    }
}

fn percent_decode_path(raw: &str) -> Result<String, ()> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                if i + 2 >= bytes.len() {
                    return Err(());
                }
                let hi = (bytes[i + 1] as char).to_digit(16).ok_or(())?;
                let lo = (bytes[i + 2] as char).to_digit(16).ok_or(())?;
                let val = ((hi << 4) | lo) as u8;
                if val == 0 {
                    return Err(());
                }
                out.push(val);
                i += 3;
            }
            0 => return Err(()),
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| ())
}

#[derive(Debug, PartialEq, Eq)]
pub enum ResolvedAsset {
    File(PathBuf),
    SpaIndex(PathBuf),
    Forbidden,
    NotFound,
}

fn looks_like_static_asset(rel: &str) -> bool {
    let trimmed = rel.trim_start_matches('/');
    for prefix in [
        "assets/",
        "fonts/",
        "vendor/",
        "models/",
        "typst-packages/",
        "e2e-fixtures/",
    ] {
        if trimmed.starts_with(prefix) {
            return true;
        }
    }
    let last = trimmed.rsplit('/').next().unwrap_or("");
    last.contains('.')
}

/// Resolve an HTTP request target against `canonical_root`, rejecting any
/// path-traversal attempt (`..`, backslashes, NULs, or symlinks escaping root).
pub fn resolve_request_path(canonical_root: &Path, raw_target: &str) -> ResolvedAsset {
    let path_only = raw_target.split(['?', '#']).next().unwrap_or("/");
    let Ok(decoded) = percent_decode_path(path_only) else {
        return ResolvedAsset::Forbidden;
    };
    if decoded.contains('\\') || decoded.contains('\0') {
        return ResolvedAsset::Forbidden;
    }

    let mut rel = PathBuf::new();
    let mut segs: Vec<&str> = Vec::new();
    for seg in decoded.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        if seg == ".." {
            return ResolvedAsset::Forbidden;
        }
        segs.push(seg);
    }
    // `vite build --mode lit` defaults to `LIT_BASE=/lit/` so `index.html` and
    // JS fetch `/lit/assets/*`, `/lit/library.json`, `/lit/manifest.webmanifest`, etc.
    // Strip the leading `lit` mount prefix when the bundle root is mounted at `/`.
    let effective_segs: &[&str] =
        if segs.first().copied() == Some("lit") && !canonical_root.join("lit").exists() {
            &segs[1..]
        } else {
            &segs[..]
        };
    for seg in effective_segs {
        rel.push(seg);
    }

    if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return ResolvedAsset::Forbidden;
    }

    let index_path = canonical_root.join("index.html");
    if rel.as_os_str().is_empty() {
        return if index_path.is_file() {
            ResolvedAsset::File(index_path)
        } else {
            ResolvedAsset::NotFound
        };
    }

    let candidate = canonical_root.join(&rel);
    if let Ok(canon) = fs::canonicalize(&candidate) {
        if !canon.starts_with(canonical_root) {
            return ResolvedAsset::Forbidden;
        }
        if canon.is_file() {
            return ResolvedAsset::File(canon);
        }
        if canon.is_dir() {
            let dir_index = canon.join("index.html");
            if let Ok(canon_idx) = fs::canonicalize(&dir_index) {
                if canon_idx.starts_with(canonical_root) && canon_idx.is_file() {
                    return ResolvedAsset::File(canon_idx);
                }
            }
        }
    } else if candidate.symlink_metadata().is_ok() {
        // Broken symlink or unreadable target: never fall back to index.html.
        return ResolvedAsset::Forbidden;
    }

    if looks_like_static_asset(&rel.to_string_lossy()) {
        ResolvedAsset::NotFound
    } else if index_path.is_file() {
        ResolvedAsset::SpaIndex(index_path)
    } else {
        ResolvedAsset::NotFound
    }
}

/// Sanitize bundled `library.json` for offline-first desktop boot: preserve
/// `owner` and `relay` (so explicit `#t=...` share links keep working online)
/// while stripping `library`, `home`, and `ticket` so cold boot stays on the
/// user's own local desk without waiting on a remote keeper catalog.
pub fn offline_library_json(raw: &[u8]) -> Vec<u8> {
    let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(raw) else {
        return b"{}".to_vec();
    };
    let mut out = serde_json::Map::new();
    for key in ["owner", "relay", "atproto"] {
        if let Some(val) = map.get(key) {
            out.insert(key.to_string(), val.clone());
        }
    }
    serde_json::to_vec(&Value::Object(out)).unwrap_or_else(|_| b"{}".to_vec())
}

/// Running loopback static asset server bound to `127.0.0.1:<port>`.
pub struct StaticServer {
    addr: SocketAddr,
    root: PathBuf,
    stop: Arc<AtomicBool>,
}

impl StaticServer {
    pub fn start(root: &Path) -> io::Result<Self> {
        let canonical_root = fs::canonicalize(root)?;
        if !canonical_root.join("index.html").is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "bundled web root missing index.html: {}",
                    canonical_root.display()
                ),
            ));
        }
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));

        let accept_root = Arc::new(canonical_root.clone());
        let accept_stop = Arc::clone(&stop);
        thread::Builder::new()
            .name("memex-static-http".into())
            .spawn(move || {
                for incoming in listener.incoming() {
                    if accept_stop.load(Ordering::Acquire) {
                        break;
                    }
                    let Ok(stream) = incoming else {
                        continue;
                    };
                    let root = Arc::clone(&accept_root);
                    let _ = thread::Builder::new()
                        .name("memex-static-req".into())
                        .spawn(move || {
                            let _ = handle_connection(stream, &root);
                        });
                }
            })?;

        Ok(Self {
            addr,
            root: canonical_root,
            stop,
        })
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}/", self.addr.port())
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
}

impl Drop for StaticServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.addr);
    }
}

fn parse_range(header: &str, total: u64) -> Option<(u64, u64)> {
    let spec = header.trim().strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (start_s, end_s) = first.split_once('-')?;
    if total == 0 {
        return None;
    }
    if start_s.is_empty() {
        let suffix: u64 = end_s.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        return Some((start, total - 1));
    }
    let start: u64 = start_s.parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if end_s.is_empty() {
        total - 1
    } else {
        end_s.parse::<u64>().ok()?.min(total - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

fn write_error(stream: &mut TcpStream, status: &str, body: &str, head_only: bool) -> io::Result<()> {
    let bytes = body.as_bytes();
    let header = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Cross-Origin-Opener-Policy: same-origin\r\n\
         Cross-Origin-Embedder-Policy: credentialless\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Connection: close\r\n\
         \r\n",
        bytes.len()
    );
    stream.write_all(header.as_bytes())?;
    if !head_only {
        stream.write_all(bytes)?;
    }
    stream.flush()
}

fn handle_connection(mut stream: TcpStream, canonical_root: &Path) -> io::Result<()> {
    let _ = stream.set_read_timeout(Some(STREAM_TIMEOUT));
    let _ = stream.set_write_timeout(Some(STREAM_TIMEOUT));

    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    let n = reader.read_line(&mut request_line)?;
    if n == 0 || request_line.len() > MAX_REQUEST_BYTES {
        return Ok(());
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");
    let head_only = match method {
        "GET" => false,
        "HEAD" => true,
        _ => return write_error(&mut stream, "405 Method Not Allowed", "Method Not Allowed\n", false),
    };

    let mut range_header: Option<String> = None;
    let mut total_hdr = n;
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line)?;
        total_hdr += read;
        if read == 0 || line == "\r\n" || line == "\n" || total_hdr > MAX_REQUEST_BYTES {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("range") {
                range_header = Some(v.trim().to_string());
            }
        }
    }

    let path_only = target.split(['?', '#']).next().unwrap_or("/");
    let resolved = resolve_request_path(canonical_root, target);
    let file_path = match resolved {
        ResolvedAsset::File(p) | ResolvedAsset::SpaIndex(p) => p,
        ResolvedAsset::Forbidden => {
            return write_error(&mut stream, "403 Forbidden", "Forbidden\n", head_only);
        }
        ResolvedAsset::NotFound => {
            return write_error(&mut stream, "404 Not Found", "Not Found\n", head_only);
        }
    };

    // Offline-first sanitization of `/library.json` (and `/lit/library.json`).
    if path_only == "/library.json" || path_only == "/lit/library.json" {
        let raw = fs::read(&file_path)?;
        let sanitized = offline_library_json(&raw);
        let header = format!(
            "HTTP/1.1 200 OK\r\n\
             Content-Type: application/json; charset=utf-8\r\n\
             Content-Length: {}\r\n\
             Cache-Control: no-store\r\n\
             Cross-Origin-Opener-Policy: same-origin\r\n\
             Cross-Origin-Embedder-Policy: credentialless\r\n\
             X-Content-Type-Options: nosniff\r\n\
             Connection: close\r\n\
             \r\n",
            sanitized.len()
        );
        stream.write_all(header.as_bytes())?;
        if !head_only {
            stream.write_all(&sanitized)?;
        }
        return stream.flush();
    }

    let mut file = File::open(&file_path)?;
    let total_len = file.metadata()?.len();
    let mime = mime_type(&file_path);
    let encoding = content_encoding(&file_path);
    let decoded_len = if encoding == Some("br") {
        let dlen_path = PathBuf::from(format!("{}.dlen", file_path.display()));
        fs::read_to_string(dlen_path)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
    } else {
        None
    };

    let cache_control = if path_only.starts_with("/assets/") || path_only.starts_with("/lit/assets/") {
        "public, max-age=3600"
    } else {
        "no-cache"
    };

    let (status_line, start, len, content_range) =
        if let Some(ref rh) = range_header {
            if let Some((s, e)) = parse_range(rh, total_len) {
                (
                    "206 Partial Content",
                    s,
                    e - s + 1,
                    Some(format!("bytes {s}-{e}/{total_len}")),
                )
            } else {
                ("200 OK", 0, total_len, None)
            }
        } else {
            ("200 OK", 0, total_len, None)
        };

    let mut headers = format!(
        "HTTP/1.1 {status_line}\r\n\
         Content-Type: {mime}\r\n\
         Content-Length: {len}\r\n\
         Accept-Ranges: bytes\r\n\
         Cache-Control: {cache_control}\r\n\
         Cross-Origin-Opener-Policy: same-origin\r\n\
         Cross-Origin-Embedder-Policy: credentialless\r\n\
         X-Content-Type-Options: nosniff\r\n"
    );
    if let Some(enc) = encoding {
        headers.push_str(&format!("Content-Encoding: {enc}\r\n"));
    }
    if let Some(dlen) = decoded_len {
        headers.push_str(&format!("X-Decoded-Length: {dlen}\r\n"));
    }
    if let Some(cr) = content_range {
        headers.push_str(&format!("Content-Range: {cr}\r\n"));
    }
    headers.push_str("Connection: close\r\n\r\n");

    stream.write_all(headers.as_bytes())?;
    if !head_only && len > 0 {
        if start > 0 {
            file.seek(SeekFrom::Start(start))?;
        }
        let mut limited = file.take(len);
        io::copy(&mut limited, &mut stream)?;
    }
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "memex-static-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn http_get(port: u16, path: &str) -> (String, Vec<u8>) {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        let req = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
        stream.write_all(req.as_bytes()).unwrap();
        let mut resp = Vec::new();
        stream.read_to_end(&mut resp).unwrap();
        let split = resp
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("HTTP header separator");
        let head = String::from_utf8_lossy(&resp[..split]).into_owned();
        let body = resp[split + 4..].to_vec();
        (head, body)
    }

    #[test]
    fn mime_types_cover_web_wasm_fonts_and_memex_sources() {
        assert_eq!(mime_type(Path::new("index.html")), "text/html; charset=utf-8");
        assert_eq!(mime_type(Path::new("app.js")), "application/javascript; charset=utf-8");
        assert_eq!(mime_type(Path::new("mod.mjs")), "application/javascript; charset=utf-8");
        assert_eq!(mime_type(Path::new("style.css")), "text/css; charset=utf-8");
        assert_eq!(mime_type(Path::new("core.wasm")), "application/wasm");
        assert_eq!(mime_type(Path::new("core.wasm.br")), "application/wasm");
        assert_eq!(content_encoding(Path::new("core.wasm.br")), Some("br"));
        assert_eq!(mime_type(Path::new("core.wasm.gz")), "application/octet-stream");
        assert_eq!(content_encoding(Path::new("core.wasm.gz")), None);
        assert_eq!(mime_type(Path::new("icon.svg")), "image/svg+xml");
        assert_eq!(mime_type(Path::new("shot.png")), "image/png");
        assert_eq!(mime_type(Path::new("font.woff2")), "font/woff2");
        assert_eq!(mime_type(Path::new("data.json")), "application/json; charset=utf-8");
        assert_eq!(mime_type(Path::new("page.memex")), "text/plain; charset=utf-8");
        assert_eq!(mime_type(Path::new("kit.lina")), "text/plain; charset=utf-8");
    }

    #[test]
    fn path_traversal_and_symlink_escape_are_rejected() {
        let root = temp_dir("trav");
        let secret = temp_dir("secret");
        fs::write(root.join("index.html"), "<html>ok</html>").unwrap();
        fs::write(secret.join("secret.txt"), "top-secret").unwrap();
        let canon = fs::canonicalize(&root).unwrap();

        assert_eq!(resolve_request_path(&canon, "/../secret.txt"), ResolvedAsset::Forbidden);
        assert_eq!(resolve_request_path(&canon, "/assets/%2e%2e/%2e%2e/etc/passwd"), ResolvedAsset::Forbidden);
        assert_eq!(resolve_request_path(&canon, "/foo\\bar"), ResolvedAsset::Forbidden);
        assert_eq!(resolve_request_path(&canon, "/index.html%00.png"), ResolvedAsset::Forbidden);
        assert_eq!(resolve_request_path(&canon, "/assets/missing.js"), ResolvedAsset::NotFound);
        assert!(matches!(
            resolve_request_path(&canon, "/~nina/parts/daily-note"),
            ResolvedAsset::SpaIndex(_)
        ));

        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(secret.join("secret.txt"), root.join("escape.txt")).unwrap();
            assert_eq!(resolve_request_path(&canon, "/escape.txt"), ResolvedAsset::Forbidden);
        }

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&secret);
    }

    #[test]
    fn static_server_serves_assets_coop_coep_wasm_br_spa_and_sanitized_library_json() {
        let root = temp_dir("serve");
        fs::create_dir_all(root.join("assets")).unwrap();
        fs::write(root.join("index.html"), "<!doctype html><h1>Memex</h1>").unwrap();
        fs::write(root.join("assets/mod.wasm.br"), b"BROTLIBYTES").unwrap();
        fs::write(root.join("assets/mod.wasm.br.dlen"), "12345\n").unwrap();
        fs::write(
            root.join("library.json"),
            r#"{"library":"deadbeef","home":"welcome","owner":"nina","relay":"https://nina.family/?token=abc","ticket":"nk123"}"#,
        )
        .unwrap();

        let srv = StaticServer::start(&root).unwrap();
        assert!(srv.url().starts_with("http://127.0.0.1:"));

        let (head, body) = http_get(srv.port(), "/");
        assert!(head.starts_with("HTTP/1.1 200 OK"));
        assert!(head.contains("Content-Type: text/html; charset=utf-8"));
        assert!(head.contains("Cross-Origin-Opener-Policy: same-origin"));
        assert!(head.contains("Cross-Origin-Embedder-Policy: credentialless"));
        assert_eq!(body, b"<!doctype html><h1>Memex</h1>");

        let (head_wasm, body_wasm) = http_get(srv.port(), "/assets/mod.wasm.br");
        assert!(head_wasm.starts_with("HTTP/1.1 200 OK"));
        assert!(head_wasm.contains("Content-Type: application/wasm"));
        assert!(head_wasm.contains("Content-Encoding: br"));
        assert!(head_wasm.contains("X-Decoded-Length: 12345"));
        assert_eq!(body_wasm, b"BROTLIBYTES");

        let (head_spa, body_spa) = http_get(srv.port(), "/~nina/parts/daily-note");
        assert!(head_spa.starts_with("HTTP/1.1 200 OK"));
        assert_eq!(body_spa, b"<!doctype html><h1>Memex</h1>");

        let (head_trav, _) = http_get(srv.port(), "/%2e%2e/etc/passwd");
        assert!(head_trav.starts_with("HTTP/1.1 403 Forbidden"));

        let (head_miss, _) = http_get(srv.port(), "/assets/nope.wasm.br");
        assert!(head_miss.starts_with("HTTP/1.1 404 Not Found"));

        let (head_lib, body_lib) = http_get(srv.port(), "/library.json");
        assert!(head_lib.starts_with("HTTP/1.1 200 OK"));
        let lib: Value = serde_json::from_slice(&body_lib).unwrap();
        assert_eq!(lib["owner"], "nina");
        assert_eq!(lib["relay"], "https://nina.family/?token=abc");
        assert!(lib.get("library").is_none());
        assert!(lib.get("ticket").is_none());
        assert!(lib.get("home").is_none());

        // Also verify `/lit/` base prefix (default `vite build --mode lit` mount).
        let (head_lit_wasm, body_lit_wasm) = http_get(srv.port(), "/lit/assets/mod.wasm.br");
        assert!(head_lit_wasm.starts_with("HTTP/1.1 200 OK"));
        assert!(head_lit_wasm.contains("Content-Type: application/wasm"));
        assert!(head_lit_wasm.contains("Content-Encoding: br"));
        assert_eq!(body_lit_wasm, b"BROTLIBYTES");

        let (head_lit_lib, body_lit_lib) = http_get(srv.port(), "/lit/library.json");
        assert!(head_lit_lib.starts_with("HTTP/1.1 200 OK"));
        let lit_lib: Value = serde_json::from_slice(&body_lit_lib).unwrap();
        assert_eq!(lit_lib["owner"], "nina");
        assert!(lit_lib.get("library").is_none());

        let (head_lit_trav, _) = http_get(srv.port(), "/lit/%2e%2e/etc/passwd");
        assert!(head_lit_trav.starts_with("HTTP/1.1 403 Forbidden"));

        drop(srv);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn url_resolution_prefers_cli_then_env_then_local_bundle_then_hosted() {
        let bundle = temp_dir("bundle");
        let macos = bundle.join("Memex.app/Contents/MacOS");
        let web = bundle.join("Memex.app/Contents/Resources/web");
        fs::create_dir_all(&macos).unwrap();
        fs::create_dir_all(&web).unwrap();
        fs::write(web.join("index.html"), "<html></html>").unwrap();
        let exe = macos.join("memex-mac");

        let no_env = |_: &str| -> Option<String> { None };
        let with_env = |k: &str| -> Option<String> {
            (k == "MEMEX_URL").then(|| "http://127.0.0.1:4173/".to_string())
        };

        assert_eq!(
            resolve_launch_target(Some("http://127.0.0.1:9999/"), with_env, Some(&exe)),
            LaunchTarget::Explicit("http://127.0.0.1:9999/".into())
        );
        assert_eq!(
            resolve_launch_target(None, with_env, Some(&exe)),
            LaunchTarget::Explicit("http://127.0.0.1:4173/".into())
        );
        assert_eq!(
            resolve_launch_target(None, no_env, Some(&exe)),
            LaunchTarget::LocalBundle(web.clone())
        );

        fs::remove_file(web.join("index.html")).unwrap();
        assert_eq!(
            resolve_launch_target(None, no_env, Some(&exe)),
            LaunchTarget::Hosted(crate::HOSTED.into())
        );

        let _ = fs::remove_dir_all(&bundle);
    }
}
