//! `literate --serve [port]`. The local OCR companion for the web host.
//!
//! The browser cannot run HunyuanOCR, so the web app POSTs raw ink here:
//! `POST /recognize {"strokes":[[[x,y,t],…],…]}` → `{"text":"…"}`.
//! `GET /health` lets the web UI show whether a companion is running.
//! Std-only HTTP/1.1, localhost-bound, one connection at a time. OCR
//! serializes on the GPU anyway. Because it is one at a time, every
//! read has a timeout and every size a cap (audit C-6): a stalled or
//! oversized request can't wedge the companion or balloon its memory.

use std::process::ExitCode;

/// Default companion port. Picked to be unlikely to collide.
pub const PORT: u16 = 7347;
/// Largest `/recognize` body accepted. Checked against Content-Length
/// before anything is allocated. A dense page of ink is well under it.
#[cfg_attr(not(feature = "vlm"), allow(dead_code))]
const MAX_BODY: usize = 8 << 20;
/// Request line + headers, total.
#[cfg_attr(not(feature = "vlm"), allow(dead_code))]
const MAX_HEAD: u64 = 16 * 1024;
/// A client that stops sending (or reading) for this long is dropped.
#[cfg_attr(not(feature = "vlm"), allow(dead_code))]
const IO_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
/// The app's own sites, exactly, no wildcard subdomains (any
/// `*.nina.family` page someone can host would otherwise pass).
const SITE_ORIGINS: &[&str] = &[
    "https://nina.family",
    "https://movsoft.io",
    "https://staging.movsoft.io",
];

pub fn run(port: u16) -> ExitCode {
    #[cfg(feature = "vlm")]
    {
        serve(port)
    }
    #[cfg(not(feature = "vlm"))]
    {
        let _ = port;
        eprintln!("literate --serve needs the default `vlm` feature");
        ExitCode::from(2)
    }
}

#[cfg(feature = "vlm")]
fn serve(port: u16) -> ExitCode {
    use std::net::TcpListener;

    let listener = match TcpListener::bind(("127.0.0.1", port)) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("serve: cannot bind 127.0.0.1:{port}: {e}");
            return ExitCode::from(1);
        }
    };
    eprintln!(
        "literate --serve on http://127.0.0.1:{port}  POST /recognize {{\"strokes\":[[[x,y,t],…],…]}}"
    );
    // The model loads on the first /recognize, like the GUI worker,
    // the server itself starts instantly.
    let mut model = None;
    for conn in listener.incoming() {
        match conn {
            Ok(stream) => handle(stream, &mut model),
            Err(e) => eprintln!("serve: {e}"),
        }
    }
    ExitCode::SUCCESS
}

#[cfg(feature = "vlm")]
fn handle(mut stream: std::net::TcpStream, model: &mut Option<oar_ocr_vl::HunyuanOcr>) {
    let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let (head, body, origin) = match read_request(&mut stream) {
        Ok(r) => r,
        Err((status, e)) => {
            respond(&mut stream, status, &json_error(&e));
            return;
        }
    };
    let mut parts = head.split_whitespace();
    let (method, path) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    // Any web page you visit can POST to localhost (a text/plain POST
    // needs no CORS preflight), so CORS headers alone don't stop a
    // drive-by site from running inference on your GPU. Refuse browser
    // requests from origins other than the app's own.
    if !origin_allowed(origin.as_deref()) {
        respond(&mut stream, 403, "{\"error\":\"origin not allowed\"}");
        return;
    }
    match (method, path) {
        ("OPTIONS", _) => respond_options(&mut stream),
        ("GET", "/health") => respond(&mut stream, 200, "{\"ok\":true}"),
        ("POST", "/recognize") => {
            let out = recognize(&body, model);
            match out {
                Ok(text) => respond(&mut stream, 200, &json_text(&text)),
                Err(e) => respond(&mut stream, 422, &json_text(&format!("error: {e}"))),
            }
        }
        _ => respond(&mut stream, 404, "{\"error\":\"not found\"}"),
    }
}

/// Browser origins that may use the companion: none (curl, the native
/// app), local dev servers on any port, and the app's own sites
/// exactly (`SITE_ORIGINS`).
#[cfg_attr(not(feature = "vlm"), allow(dead_code))]
fn origin_allowed(origin: Option<&str>) -> bool {
    let Some(o) = origin else { return true };
    if SITE_ORIGINS.contains(&o) {
        return true;
    }
    let Some(rest) = o
        .strip_prefix("http://")
        .or_else(|| o.strip_prefix("https://"))
    else {
        return false;
    };
    // An origin is scheme://host[:port], nothing after it.
    let (host, port) = match rest.strip_prefix("[::1]") {
        Some(p) => ("[::1]", p),
        None => match rest.split_once(':') {
            Some((h, p)) => (h, &rest[h.len()..][..1 + p.len()]),
            None => (rest, ""),
        },
    };
    let port_ok = port.is_empty()
        || port.strip_prefix(':').is_some_and(|p| {
            !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit())
        });
    matches!(host, "localhost" | "127.0.0.1" | "[::1]") && port_ok
}

/// Read the request line plus headers (at most `MAX_HEAD` bytes), then
/// exactly Content-Length bytes of body. Refused with 413 before any
/// allocation when it is over `MAX_BODY`. Returns `(request_line,
/// body, origin header)` or `(status, message)`.
#[cfg(feature = "vlm")]
fn read_request(
    stream: &mut std::net::TcpStream,
) -> Result<(String, Vec<u8>, Option<String>), (u16, String)> {
    use std::io::{BufRead, BufReader, Read};

    let bad = |e: String| (400u16, e);
    let mut reader = BufReader::new(
        stream
            .try_clone()
            .map_err(|e| bad(format!("clone stream: {e}")))?,
    );
    // The header phase reads through a `take`: one endless header
    // line can't grow a String without bound.
    let mut head = (&mut reader).take(MAX_HEAD);
    let mut request_line = String::new();
    head.read_line(&mut request_line)
        .map_err(|e| bad(format!("read: {e}")))?;
    let request_line = request_line.trim_end().to_string();
    let mut len = 0usize;
    let mut origin = None;
    loop {
        let mut line = String::new();
        let n = head
            .read_line(&mut line)
            .map_err(|e| bad(format!("read: {e}")))?;
        if n == 0 || !line.ends_with('\n') {
            return Err((431, "headers too large or cut short".into()));
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                len = v
                    .trim()
                    .parse()
                    .map_err(|_| bad("bad content-length".into()))?;
            } else if k.trim().eq_ignore_ascii_case("origin") {
                origin = Some(v.trim().to_string());
            }
        }
    }
    if len > MAX_BODY {
        return Err((413, "body too large".into()));
    }
    let mut body = vec![0u8; len];
    reader
        .read_exact(&mut body)
        .map_err(|e| bad(format!("body: {e}")))?;
    Ok((request_line, body, origin))
}

#[cfg(feature = "vlm")]
fn respond_options(stream: &mut std::net::TcpStream) {
    use std::io::Write;
    let _ = stream.write_all(
        b"HTTP/1.1 204 No Content\r\n\
          Access-Control-Allow-Origin: *\r\n\
          Access-Control-Allow-Methods: POST, GET, OPTIONS\r\n\
          Access-Control-Allow-Headers: content-type\r\n\
          Content-Length: 0\r\n\r\n",
    );
}

#[cfg(feature = "vlm")]
fn respond(stream: &mut std::net::TcpStream, status: u16, body: &str) {
    use std::io::Write;
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        413 => "Payload Too Large",
        422 => "Unprocessable Content",
        431 => "Request Header Fields Too Large",
        _ => "Error",
    };
    let _ = stream.write_all(
        format!(
            "HTTP/1.1 {status} {reason}\r\n\
             Content-Type: application/json\r\n\
             Access-Control-Allow-Origin: *\r\n\
             Content-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    );
}

#[cfg(feature = "vlm")]
fn json_text(text: &str) -> String {
    serde_json::json!({ "text": text }).to_string()
}

#[cfg(feature = "vlm")]
fn json_error(e: &str) -> String {
    serde_json::json!({ "error": e }).to_string()
}

/// `{"strokes":[[[x,y,t],…],…]}` → recognized text. Strokes arrive in
/// page coordinates already (the web side applies layer offsets).
#[cfg(feature = "vlm")]
fn recognize(body: &[u8], model: &mut Option<oar_ocr_vl::HunyuanOcr>) -> Result<String, String> {
    #[derive(serde::Deserialize)]
    struct Req {
        strokes: Vec<Vec<[f32; 3]>>,
    }
    let req: Req = serde_json::from_slice(body).map_err(|e| format!("json: {e}"))?;
    let mut ink = hwr_ink::ink::Ink::new();
    for stroke in &req.strokes {
        for [x, y, t] in stroke {
            ink.push(*x, *y, *t);
        }
        ink.pen_up();
    }
    let Some(image) = crate::ocr::rasterize(&ink) else {
        return Err("no ink".into());
    };
    if model.is_none() {
        eprintln!("serve: loading HunyuanOCR…");
        let (m, label) = crate::ocr::load_model()?;
        eprintln!("serve: {label}");
        *model = Some(m);
    }
    let model = model.as_ref().unwrap();
    let prompt = crate::ocr::prompt();
    let out = model
        .generate_with_step(
            &[image],
            &[prompt.as_str()],
            crate::ocr::max_new_tokens(),
            || {},
        )
        .map_err(|e| e.to_string())?;
    match out.into_iter().next() {
        Some(Ok(text)) => Ok(text.trim().to_string()),
        Some(Err(e)) => Err(e.to_string()),
        None => Err("HunyuanOCR returned nothing".into()),
    }
}

#[cfg(test)]
mod origin_tests {
    use super::origin_allowed;

    #[test]
    fn only_the_apps_origins_pass() {
        assert!(origin_allowed(None));
        for ok in [
            "http://localhost:5173",
            "http://localhost",
            "http://127.0.0.1:4173",
            "http://[::1]:8080",
            "https://nina.family",
            "https://movsoft.io",
            "https://staging.movsoft.io",
        ] {
            assert!(origin_allowed(Some(ok)), "{ok}");
        }
        for bad in [
            "https://evil.example",
            "https://nina.family.evil.example",
            "https://evilnina.family",
            "https://anything.nina.family",
            "https://pages.movsoft.io",
            "http://nina.family",
            "https://nina.family:8443",
            "http://localhost.evil.example",
            "http://localhost:80/x",
            "http://localhost:",
            "null",
        ] {
            assert!(!origin_allowed(Some(bad)), "{bad}");
        }
    }
}

#[cfg(all(test, feature = "vlm"))]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    /// Drive one `handle` against a real loopback request and return the
    /// raw response. Model paths are not exercised, these tests only
    /// cover the HTTP shell.
    fn round_trip(request: &'static [u8]) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let client = std::thread::spawn(move || {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            s.write_all(request).unwrap();
            let mut buf = String::new();
            s.read_to_string(&mut buf).unwrap();
            buf
        });
        let (stream, _) = listener.accept().unwrap();
        handle(stream, &mut None);
        client.join().unwrap()
    }

    #[test]
    fn health_answers_ok() {
        let res = round_trip(b"GET /health HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(res.starts_with("HTTP/1.1 200"), "{res}");
        assert!(res.contains("Access-Control-Allow-Origin: *"), "{res}");
        assert!(res.ends_with("{\"ok\":true}"), "{res}");
    }

    #[test]
    fn foreign_origins_are_refused() {
        let res = round_trip(b"GET /health HTTP/1.1\r\nOrigin: https://evil.example\r\n\r\n");
        assert!(res.starts_with("HTTP/1.1 403"), "{res}");
        let res = round_trip(b"GET /health HTTP/1.1\r\nOrigin: http://localhost:5173\r\n\r\n");
        assert!(res.starts_with("HTTP/1.1 200"), "{res}");
    }

    #[test]
    fn oversize_body_refused_before_reading() {
        // Declares 1 GiB and sends nothing: refused from the header.
        let res = round_trip(b"POST /recognize HTTP/1.1\r\nContent-Length: 1073741824\r\n\r\n");
        assert!(res.starts_with("HTTP/1.1 413"), "{res}");
    }

    #[test]
    fn unknown_path_is_404() {
        let res = round_trip(b"GET /nope HTTP/1.1\r\n\r\n");
        assert!(res.starts_with("HTTP/1.1 404"), "{res}");
    }

    #[test]
    fn options_preflight_allows_cors_post() {
        let res = round_trip(b"OPTIONS /recognize HTTP/1.1\r\n\r\n");
        assert!(res.starts_with("HTTP/1.1 204"), "{res}");
        assert!(res.contains("Access-Control-Allow-Methods"), "{res}");
    }
}
