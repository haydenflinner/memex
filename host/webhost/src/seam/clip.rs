use super::*;
use literate_seal::keycard;
use serde_json::json;

#[derive(Deserialize)]
struct Clip {
    shelf: String,
    page: String,
    source: String,
    highlights: Vec<Highlight>,
    metadata: serde_json::Value,
}

#[derive(Serialize, Deserialize)]
struct Highlight {
    quote: String,
    selector: String,
}

// r[impl capture.clip]
pub(super) async fn receive(state: &HostState, request: &Request, ip: &str) -> Response {
    let fail = |status, msg: &str| admin_json(status, json!({"error":msg}));
    let Some(secret) = &state.admin_secret else {
        return fail(StatusCode::NOT_FOUND, "Capture is off");
    };
    if let Ok(Err(_)) =
        rate_limit::attempt(&format!("clip:{ip}"), Limit::per(120, 60_i64.seconds())).await
    {
        return fail(StatusCode::TOO_MANY_REQUESTS, "Wait a minute");
    }
    let token = request
        .header("authorization")
        .and_then(|h| h.strip_prefix("Bearer ").map(str::to_owned))
        .unwrap_or_default();
    let Ok(key) = keycard::verify(&token, secret, &state.admin_revoked, unix_ms() as u64) else {
        return fail(StatusCode::UNAUTHORIZED, "Check the Keycard");
    };
    if let Some(target) = request.path().strip_prefix("/api/clip/") {
        if request.method().as_str() != "GET" {
            return fail(StatusCode::METHOD_NOT_ALLOWED, "Use GET");
        }
        let Some((shelf, hash)) = target.rsplit_once('/') else {
            return fail(StatusCode::NOT_FOUND, "Unknown clip");
        };
        if !valid_shelf(shelf) || hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            return fail(StatusCode::NOT_FOUND, "Unknown clip");
        }
        if !key.guards().is_empty() || !keycard::allows(&key, "read", target) {
            return fail(StatusCode::FORBIDDEN, "Read required for this clip");
        }
        return match tokio::fs::read_to_string(state.clip_root.join(format!("{target}.memex")))
            .await
        {
            Ok(page) => Response::new(page)
                .with_header("content-type", "text/plain; charset=utf-8")
                .with_header("cache-control", "no-store")
                .with_header("x-content-type-options", "nosniff"),
            Err(_) => fail(StatusCode::NOT_FOUND, "Unknown clip"),
        };
    }
    if request.method().as_str() != "POST" {
        return fail(StatusCode::METHOD_NOT_ALLOWED, "Use POST");
    }
    let bytes: &[u8] = request.content().map(|b| b.as_ref()).unwrap_or_default();
    if bytes.len() > 2_097_152 {
        return fail(StatusCode::PAYLOAD_TOO_LARGE, "Clip exceeds 2 MiB");
    }
    let Ok(c) = serde_json::from_slice::<Clip>(bytes) else {
        return fail(StatusCode::BAD_REQUEST, "Invalid clip");
    };
    if c.page.trim().is_empty() || !valid_shelf(&c.shelf) {
        return fail(StatusCode::BAD_REQUEST, "Check the page and shelf name");
    }
    let provenance =
        json!({"source": c.source, "metadata": c.metadata, "highlights": c.highlights});
    let page = format!(
        "{}\n\n== Capture record\n\n```text\n{}\n```\n",
        c.page, provenance
    );
    let hash = blake3::hash(page.as_bytes()).to_hex().to_string();
    let target = format!("{}/{hash}", c.shelf);
    if !key.guards().is_empty() || !keycard::allows(&key, "append", &target) {
        return fail(StatusCode::FORBIDDEN, "Append required for this shelf");
    }
    let dir = state.clip_root.join(c.shelf);
    let name = format!("{hash}.memex");
    let saved = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        use std::io::Write;
        std::fs::create_dir_all(&dir)?;
        let mut file = tempfile::NamedTempFile::new_in(&dir)?;
        file.write_all(page.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist_noclobber(dir.join(name))
            .map_err(|e| e.error)?;
        Ok(())
    })
    .await;
    match saved {
        Ok(Ok(())) => admin_json(
            StatusCode::CREATED,
            json!({"hash":hash, "url":format!("/api/clip/{target}")}),
        ),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            fail(StatusCode::CONFLICT, "Already clipped")
        }
        _ => fail(
            StatusCode::INTERNAL_SERVER_ERROR,
            "Could not store the clip",
        ),
    }
}

fn valid_shelf(shelf: &str) -> bool {
    shelf.len() <= 200
        && shelf.split('/').all(|s| {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        })
}
