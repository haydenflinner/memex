//! A frame runs one page turn. Only the generated dispatcher selects Lina functions.
use super::{unix_ms, HostState};
use axum::{
    body::{to_bytes, Body},
    extract::{Path, State},
    http::{Request, StatusCode},
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
};
use futures_util::{stream, StreamExt};
use literate_seal::keycard;
use serde_json::{json, Value};

const LIMIT: usize = 1 << 20;
const MAX_FRAMES: i64 = 65536;

pub(super) fn mount(router: Router, state: HostState) -> Router {
    // A vox method checks its bearer before charging for the first frame.
    let router = match &state.payments {
        Some(gate) => gate.clone().layer(router),
        None => router,
    };
    router.route("/_vox/{method}", post(call).with_state(state))
}

fn error(status: StatusCode, code: &str) -> Response {
    (status, Json(json!({"error": code}))).into_response()
}

fn invalid() -> Response {
    error(StatusCode::BAD_REQUEST, "invalid_frame")
}

// r[impl vox.keycard]
async fn call(
    State(state): State<HostState>,
    Path(name): Path<String>,
    req: Request<Body>,
) -> Response {
    let Some(secret) = &state.admin_secret else {
        return error(StatusCode::NOT_FOUND, "disabled");
    };
    let token = req
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or_default();
    let Ok(card) = keycard::verify(token, secret, &state.admin_revoked, unix_ms() as u64) else {
        return error(StatusCode::UNAUTHORIZED, "unauthorized");
    };
    if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        || !card.guards().is_empty()
        || !keycard::allows(&card, "edit", &format!("vox/{name}"))
    {
        return error(StatusCode::FORBIDDEN, "forbidden");
    }
    let engine = state.engine;
    let Ok(mode) = engine.vox(name.clone(), None).await else {
        return error(StatusCode::NOT_FOUND, "unknown_method");
    };
    if !matches!(mode.as_str(), "tx" | "rx" | "unary") {
        return error(StatusCode::NOT_FOUND, "unknown_method");
    }
    if let Some(gate) = state.payments {
        return gate.run(req, move |req| frames(engine, name, mode, req)).await;
    }
    frames(engine, name, mode, req).await
}

async fn frames(engine: crate::PageEngine, name: String, mode: String, req: Request<Body>) -> Response {
    // r[impl vox.frames]
    if mode == "tx" {
        let mut chunks = req.into_body().into_data_stream();
        let mut line = Vec::new();
        let mut prior = String::from("null");
        let mut index = 0;
        while let Some(chunk) = chunks.next().await {
            let Ok(chunk) = chunk else { return invalid() };
            for &byte in &chunk {
                if byte != b'\n' {
                    if line.len() >= LIMIT {
                        return invalid();
                    }
                    line.push(byte);
                    continue;
                }
                let Ok(body) = String::from_utf8(std::mem::take(&mut line)) else {
                    return invalid();
                };
                if index >= MAX_FRAMES || body.trim() == "null" {
                    return invalid();
                }
                let Ok(reply) = engine.vox(name.clone(), Some((body, prior, index))).await else {
                    return invalid();
                };
                let Ok(result) = serde_json::from_str::<Value>(&reply) else {
                    return invalid();
                };
                let Some(next) = result.get("Ok") else {
                    return Json(result).into_response();
                };
                prior = next.to_string();
                index += 1;
            }
        }
        if !line.is_empty() {
            return invalid();
        }
        return answer(engine.vox(name, Some(("null".into(), prior, index))).await);
    }
    if mode != "rx" && mode != "unary" {
        return error(StatusCode::NOT_FOUND, "unknown_method");
    }
    let Ok(bytes) = to_bytes(req.into_body(), LIMIT).await else {
        return invalid();
    };
    let Ok(body) = String::from_utf8(bytes.to_vec()) else {
        return invalid();
    };
    if mode == "unary" {
        return answer(engine.vox(name, Some((body, "null".into(), 0))).await);
    }
    let frames = stream::unfold(
        (engine, name, body, 0),
        |(engine, name, body, index)| async move {
            if index < 0 {
                return None;
            }
            let result = if index == MAX_FRAMES {
                json!({"error":"frame_limit"})
            } else {
                engine
                    .vox(name.clone(), Some((body.clone(), "null".into(), index)))
                    .await
                    .ok()
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok())
                    .unwrap_or_else(|| json!({"error":"invalid_frame"}))
            };
            let more = result.get("Ok").is_some_and(|v| !v.is_null());
            Some((
                Ok::<_, std::convert::Infallible>(format!("{result}\n")),
                (engine, name, body, if more { index + 1 } else { -1 }),
            ))
        },
    );
    (
        [("content-type", "application/x-ndjson")],
        Body::from_stream(frames),
    )
        .into_response()
}

fn answer(reply: Result<String, String>) -> Response {
    match reply
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
    {
        Some(result) => Json(result).into_response(),
        None => invalid(),
    }
}
