use crate::{ops, request_outbox, webhook};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_SECURITY_POLICY, CONTENT_TYPE};
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use ring::hmac;
use serde_json::json;
use std::convert::Infallible;
use std::os::fd::FromRawFd;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::net::UnixListener;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

const DEFAULT_REQUEST_BYTES: usize = 64 * 1024;
const MAX_REQUEST_BYTES: usize = 2 * 1024 * 1024;
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
const MAX_CONNECTIONS: usize = 8;
const IO_TIMEOUT: Duration = Duration::from_secs(5);
const EVAL_TIMEOUT: Duration = Duration::from_secs(3);
const RETELL_SIGNATURE_WINDOW_MS: u128 = 300_000;
const REQUEST_TYPE: &str = "
struct WebhookHeader { name: str, value: str }
struct WebhookRequest { method: str, path: str, headers: [WebhookHeader], body: str }
struct WebhookResponse { status: int, body: str }
struct WebhookNote { to: str, text: str }
";

struct Handler {
    source: String,
    auth: Auth,
    retell_key: Option<hmac::Key>,
    outbox: Option<Arc<request_outbox::Outbox>>,
    request_bytes: usize,
}

// r[impl society.webhook.request-body-limit]
fn request_body_limit(config: Option<&str>) -> Result<usize, &'static str> {
    match config {
        None => Ok(DEFAULT_REQUEST_BYTES),
        Some(raw) => raw
            .parse::<usize>()
            .ok()
            .filter(|n| (1..=MAX_REQUEST_BYTES).contains(n))
            .ok_or("NINA_REQUEST_WEBHOOK_MAX_BODY_BYTES must be between 1 and 2097152"),
    }
}

enum Auth {
    Public,
    Bearer(blake3::Hash),
    Path(blake3::Hash),
}

pub(crate) struct Server {
    listener: UnixListener,
    handler: Arc<Handler>,
    worker: (Arc<request_outbox::Outbox>, ops::Ops, String),
}

impl Server {
    pub(crate) fn load(
        path: &str,
        state: &Path,
        ops: ops::Ops,
        person: Option<&str>,
        gate: webhook::SendGate,
    ) -> Result<Self, &'static str> {
        let person = webhook::configured_person(person)?;
        let request_bytes = match std::env::var("NINA_REQUEST_WEBHOOK_MAX_BODY_BYTES") {
            Ok(raw) => request_body_limit(Some(&raw))?,
            Err(std::env::VarError::NotPresent) => request_body_limit(None)?,
            Err(_) => return Err("invalid NINA_REQUEST_WEBHOOK_MAX_BODY_BYTES"),
        };
        let source = std::fs::read_to_string(path).map_err(|_| "cannot read request handler")?;
        let secret = || {
            webhook::credential("request-secret")
                .filter(|value| value.len() >= 24 && value.bytes().all(|b| b.is_ascii_graphic()))
                .ok_or("supply a request-secret credential of at least 24 ASCII characters")
        };
        let auth = match std::env::var("NINA_REQUEST_WEBHOOK_AUTH").as_deref() {
            Ok("public") => Auth::Public,
            Ok("bearer") => Auth::Bearer(blake3::hash(secret()?.as_bytes())),
            Ok("path") => {
                let value = secret()?;
                if !value
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
                {
                    return Err("path webhook secrets must use only URL-safe letters, digits, hyphens and underscores");
                }
                Auth::Path(blake3::hash(value.as_bytes()))
            }
            _ => return Err("set NINA_REQUEST_WEBHOOK_AUTH to bearer, path or public"),
        };
        let retell_key = match std::env::var("NINA_REQUEST_WEBHOOK_RETELL_SIGNATURE") {
            Ok(mode) if mode == "required" => Some(hmac::Key::new(
                hmac::HMAC_SHA256,
                webhook::credential("retell-api-key")
                    .filter(|value| !value.is_empty())
                    .ok_or("supply the retell-api-key credential")?
                    .as_bytes(),
            )),
            Err(std::env::VarError::NotPresent) => None,
            _ => {
                return Err(
                    "set NINA_REQUEST_WEBHOOK_RETELL_SIGNATURE to required or leave it unset",
                )
            }
        };
        let pid = std::process::id().to_string();
        if std::env::var("LISTEN_PID").as_deref() != Ok(pid.as_str())
            || std::env::var("LISTEN_FDS").as_deref() != Ok("1")
        {
            return Err("the request handler needs one socket from systemd");
        }
        // systemd passes ownership of descriptors starting at 3 to ExecStart.
        let listener = unsafe { std::os::unix::net::UnixListener::from_raw_fd(3) };
        listener
            .set_nonblocking(true)
            .map_err(|_| "cannot set socket mode")?;
        let listener =
            UnixListener::from_std(listener).map_err(|_| "cannot adopt webhook socket")?;
        let state_dir = state
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let outbox = Arc::new(request_outbox::Outbox::load(state_dir, gate)?);
        Ok(Self {
            listener,
            handler: Arc::new(Handler {
                source,
                auth,
                retell_key,
                outbox: Some(outbox.clone()),
                request_bytes,
            }),
            worker: (outbox, ops, person),
        })
    }

    // r[impl society.webhook.request-limits]
    pub(crate) async fn run(self) -> std::io::Result<()> {
        let (outbox, ops, person) = self.worker;
        tokio::spawn(outbox.run(ops, person));
        let connections = Arc::new(Semaphore::new(MAX_CONNECTIONS));
        loop {
            let permit = connections
                .clone()
                .acquire_owned()
                .await
                .expect("semaphore is open");
            let (stream, _) = self.listener.accept().await?;
            let handler = self.handler.clone();
            let permit = Arc::new(permit);
            tokio::spawn(async move {
                let service = hyper::service::service_fn(|request| {
                    let handler = handler.clone();
                    let permit = permit.clone();
                    async move { Ok::<_, Infallible>(handler.respond(request, permit).await) }
                });
                let conn = hyper::server::conn::http1::Builder::new()
                    .timer(TokioTimer::new())
                    .header_read_timeout(IO_TIMEOUT)
                    .keep_alive(false)
                    .serve_connection(TokioIo::new(stream), service);
                let _ = tokio::time::timeout(IO_TIMEOUT + EVAL_TIMEOUT, conn).await;
            });
        }
    }
}

impl Handler {
    // r[impl society.webhook.request-auth]
    fn authorized_path<'a>(&self, headers: &hyper::HeaderMap, path: &'a str) -> Option<&'a str> {
        match &self.auth {
            Auth::Public => Some(path),
            Auth::Bearer(token) => headers
                .get(AUTHORIZATION)
                .and_then(|value| value.to_str().ok()?.split_once(' '))
                .filter(|(scheme, value)| {
                    scheme.eq_ignore_ascii_case("bearer")
                        && blake3::hash(value.trim_start_matches(' ').as_bytes()) == *token
                })
                .map(|_| path),
            Auth::Path(token) => {
                let rest = path.strip_prefix('/')?;
                let value = rest.split('/').next()?;
                let forwarded = rest.get(value.len()..).filter(|suffix| !suffix.is_empty());
                (blake3::hash(value.as_bytes()) == *token).then_some(forwarded.unwrap_or("/"))
            }
        }
    }

    // r[impl society.webhook.request]
    // r[impl society.webhook.request-limits]
    // r[impl society.webhook.request-body-limit]
    async fn respond<B>(
        self: Arc<Self>,
        request: Request<B>,
        permit: Arc<OwnedSemaphorePermit>,
    ) -> Response<Full<Bytes>>
    where
        B: hyper::body::Body<Data = Bytes>,
        B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
    {
        let (parts, body) = request.into_parts();
        let Some(path) = self.authorized_path(&parts.headers, parts.uri.path()) else {
            return response(StatusCode::UNAUTHORIZED, "Unauthorized");
        };
        let Ok(Ok(body)) =
            tokio::time::timeout(IO_TIMEOUT, Limited::new(body, self.request_bytes).collect())
                .await
        else {
            return response(StatusCode::PAYLOAD_TOO_LARGE, "Cannot read request body");
        };
        let body = body.to_bytes();
        if let Some(key) = &self.retell_key {
            let valid = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .ok()
                .is_some_and(|now| verify_retell(key, &parts.headers, &body, now.as_millis()));
            if !valid {
                return response(StatusCode::UNAUTHORIZED, "Unauthorized");
            }
        }
        let Ok(body) = std::str::from_utf8(&body) else {
            return response(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Expected a UTF-8 body");
        };
        let call = request_call(parts.method.as_str(), path, &parts.headers, body);
        let handler = self.clone();
        let result = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            evaluate(&handler.source, &call)
        });
        match tokio::time::timeout(EVAL_TIMEOUT, result).await {
            Ok(Ok(Some(result))) => self.commit(result).await,
            Ok(_) => response(StatusCode::INTERNAL_SERVER_ERROR, "Request handler failed"),
            Err(_) => response(StatusCode::GATEWAY_TIMEOUT, "Request handler timed out"),
        }
    }

    // r[impl society.webhook.request-outbox]
    async fn commit(&self, result: Evaluated) -> Response<Full<Bytes>> {
        if !result.notes.is_empty() || !result.posts.is_empty() {
            let Some(outbox) = self.outbox.clone() else {
                return response(StatusCode::SERVICE_UNAVAILABLE, "Outbox unavailable");
            };
            let queued =
                tokio::task::spawn_blocking(move || outbox.enqueue(result.notes, result.posts))
                    .await;
            match queued {
                Ok(Ok(())) => (),
                Ok(Err(StatusCode::INTERNAL_SERVER_ERROR)) => {
                    return response(StatusCode::INTERNAL_SERVER_ERROR, "Invalid webhook effects");
                }
                _ => return response(StatusCode::SERVICE_UNAVAILABLE, "Outbox unavailable"),
            }
        }
        response(result.status, result.body)
    }
}

fn verify_retell(key: &hmac::Key, headers: &hyper::HeaderMap, body: &[u8], now_ms: u128) -> bool {
    let mut signatures = headers.get_all("x-retell-signature").iter();
    let Some((timestamp, digest)) = signatures
        .next()
        .and_then(|value| value.to_str().ok()?.strip_prefix("v=")?.split_once(",d="))
    else {
        return false;
    };
    if signatures.next().is_some() || !timestamp.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let Ok(at) = timestamp.parse::<u128>() else {
        return false;
    };
    if now_ms.abs_diff(at) > RETELL_SIGNATURE_WINDOW_MS || digest.len() != 64 {
        return false;
    }
    let Ok(digest) = data_encoding::HEXLOWER_PERMISSIVE.decode(digest.as_bytes()) else {
        return false;
    };
    let mut signed = Vec::with_capacity(body.len() + timestamp.len());
    signed.extend_from_slice(body);
    signed.extend_from_slice(timestamp.as_bytes());
    hmac::verify(key, &signed, &digest).is_ok()
}

fn request_call(method: &str, path: &str, headers: &hyper::HeaderMap, body: &str) -> String {
    let literal = |text: &str| ops::mimas_lit(&json!(text));
    let headers = ["accept", "content-type", "user-agent", "x-request-id"]
        .into_iter()
        .filter_map(|name| {
            let values = headers
                .get_all(name)
                .iter()
                .filter_map(|value| value.to_str().ok())
                .collect::<Vec<_>>();
            if values.is_empty() {
                return None;
            }
            Some(format!(
                "WebhookHeader({}, {})",
                literal(name),
                literal(&values.join(", "))
            ))
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "WebhookRequest({}, {}, [{headers}], {})",
        literal(method),
        literal(path),
        literal(body)
    )
}

struct Evaluated {
    status: StatusCode,
    body: String,
    notes: Vec<request_outbox::Note>,
    posts: Vec<request_outbox::Post>,
}

fn evaluate(source: &str, call: &str) -> Option<Evaluated> {
    let program =
        format!("{REQUEST_TYPE}\n{source}\nlet __webhook_response = on_request({call})\n");
    let (value, _) = literate_eval::eval_binding(&program, "__webhook_response").ok()?;
    let result = literate_eval::inspect_json(&value?);
    let status = StatusCode::from_u16(result["status"].as_u64()?.try_into().ok()?).ok()?;
    let body = result["body"].as_str()?;
    if !(status.is_success() || status.is_client_error() || status.is_server_error())
        || body.len() > MAX_RESPONSE_BYTES
    {
        return None;
    }
    Some(Evaluated {
        status,
        body: body.to_owned(),
        notes: result
            .get("notes")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .ok()?
            .unwrap_or_default(),
        posts: result
            .get("posts")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .ok()?
            .unwrap_or_default(),
    })
}

// r[impl society.webhook.request-origin]
fn response(status: StatusCode, text: impl Into<Bytes>) -> Response<Full<Bytes>> {
    let body = if matches!(status, StatusCode::NO_CONTENT | StatusCode::RESET_CONTENT) {
        Bytes::new()
    } else {
        text.into()
    };
    Response::builder()
        .status(status)
        .header(CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(CONTENT_SECURITY_POLICY, "sandbox; default-src 'none'")
        .header("x-content-type-options", "nosniff")
        .header(CACHE_CONTROL, "no-store")
        .body(Full::new(body))
        .expect("fixed response headers")
}

#[cfg(test)]
mod tests {
    use super::*;

    const ECHO: &str = r#"fn on_request(req: WebhookRequest) -> WebhookResponse {
        WebhookResponse(201, req.method + " " + req.path + " " + req.headers[0].value + " " + req.body)
    }"#;

    #[tokio::test]
    // r[verify society.webhook.request-outbox]
    async fn request_reports_success_only_with_a_saved_batch() {
        let state = std::env::temp_dir().join(format!("nina-request-{}", crate::rand_hex(16)));
        std::fs::create_dir(&state).unwrap();
        let handler = Arc::new(Handler {
            source: r#"
struct Result { status: int, body: str, notes: [WebhookNote] }
fn on_request(req: WebhookRequest) -> Result {
    Result(202, "Queued", [WebhookNote("@test", req.body)])
}"#
            .into(),
            auth: Auth::Public,
            retell_key: None,
            request_bytes: DEFAULT_REQUEST_BYTES,
            outbox: Some(Arc::new(
                request_outbox::Outbox::load(&state, webhook::send_gate()).unwrap(),
            )),
        });
        let permit =
            || async { Arc::new(Arc::new(Semaphore::new(1)).acquire_owned().await.unwrap()) };
        let request = || {
            Request::post("/")
                .body(Full::new(Bytes::from_static(b"test note")))
                .unwrap()
        };
        assert_eq!(
            handler
                .clone()
                .respond(request(), permit().await)
                .await
                .status(),
            202
        );
        let dir = state.join("request-outbox");
        let mut entries = std::fs::read_dir(&dir).unwrap();
        let batch = std::fs::read_to_string(entries.next().unwrap().unwrap().path()).unwrap();
        assert!(batch.contains("test note"));
        assert!(entries.next().is_none());
        std::fs::remove_dir_all(&state).unwrap();
        assert_eq!(
            handler.respond(request(), permit().await).await.status(),
            503
        );
    }

    #[tokio::test]
    // r[verify society.webhook.request-auth]
    async fn path_token_and_retell_signature_are_checked_before_handler() {
        let key = hmac::Key::new(hmac::HMAC_SHA256, b"throwaway-test-key");
        let handler = Arc::new(Handler {
            source: ECHO.into(),
            auth: Auth::Path(blake3::hash(b"test-path-token")),
            retell_key: Some(key.clone()),
            outbox: None,
            request_bytes: DEFAULT_REQUEST_BYTES,
        });
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis();
        let body = "{ \"event\": \"call_analyzed\" }";
        let sign = |at| {
            let signed = hmac::sign(&key, format!("{body}{at}").as_bytes());
            format!(
                "v={at},d={}",
                data_encoding::HEXLOWER.encode(signed.as_ref())
            )
        };
        let valid = sign(timestamp);
        let stale = sign(timestamp - RETELL_SIGNATURE_WINDOW_MS - 1);
        for (path, signature, body, expected) in [
            ("/test-path-token/events", Some(valid.as_str()), body, 201),
            ("/test-path-token/events", None, body, 401),
            ("/test-path-token/events", Some(&stale), body, 401),
            ("/test-path-token/events", Some(&valid), "{}", 401),
            ("/test-path-token-x/events", Some(&valid), body, 401),
        ] {
            let permit = Arc::new(Arc::new(Semaphore::new(1)).acquire_owned().await.unwrap());
            let mut req = Request::post(path).header(CONTENT_TYPE, "application/json");
            if let Some(signature) = signature {
                req = req.header("x-retell-signature", signature);
            }
            let response = handler
                .clone()
                .respond(
                    req.body(Full::new(Bytes::from_static(body.as_bytes())))
                        .unwrap(),
                    permit,
                )
                .await;
            assert_eq!(response.status(), expected);
            if expected == 201 {
                assert_eq!(
                    response.into_body().collect().await.unwrap().to_bytes(),
                    format!("POST /events application/json {body}")
                );
            }
        }
    }

    #[test]
    fn request_combines_repeated_allowed_headers_and_excludes_set_cookie() {
        let mut headers = hyper::HeaderMap::new();
        headers.append(
            "accept",
            hyper::header::HeaderValue::from_static("text/plain"),
        );
        headers.append(
            "accept",
            hyper::header::HeaderValue::from_static("application/json"),
        );
        headers.append(
            "set-cookie",
            hyper::header::HeaderValue::from_static("private=1"),
        );
        let call = request_call("GET", "/", &headers, "");
        assert_eq!(
            evaluate(ECHO, &call).map(|result| (result.status, result.body)),
            Some((
                StatusCode::CREATED,
                "GET / text/plain, application/json ".to_owned()
            ))
        );
        assert!(!call.contains("set-cookie"));
        assert!(!call.contains("private=1"));
    }

    #[tokio::test]
    // r[verify society.webhook.request]
    // r[verify society.webhook.request-auth]
    // r[verify society.webhook.request-origin]
    async fn authenticated_request_runs_handler_with_allowed_headers() {
        let handler = Arc::new(Handler {
            source: ECHO.into(),
            auth: Auth::Bearer(blake3::hash(b"test-token")),
            retell_key: None,
            outbox: None,
            request_bytes: DEFAULT_REQUEST_BYTES,
        });
        let permit =
            || async { Arc::new(Arc::new(Semaphore::new(1)).acquire_owned().await.unwrap()) };
        let request = |token| {
            Request::post("/events?not-visible")
                .header(AUTHORIZATION, token)
                .header(CONTENT_TYPE, "application/json")
                .header("cookie", "not-visible")
                .body(Full::new(Bytes::from_static(b"{\"hello\":\"<script>\"}")))
                .unwrap()
        };
        let denied = handler
            .clone()
            .respond(request("Bearer incorrect"), permit().await)
            .await;
        assert_eq!(denied.status(), 401);
        let denied = handler
            .clone()
            .respond(request("Basic test-token"), permit().await)
            .await;
        assert_eq!(denied.status(), 401);
        let mixed_case = handler
            .clone()
            .respond(request("bEaReR   test-token"), permit().await)
            .await;
        assert_eq!(mixed_case.status(), 201);
        let result = handler
            .respond(request("Bearer test-token"), permit().await)
            .await;
        assert_eq!(result.status(), 201);
        assert_eq!(result.headers()[CONTENT_TYPE], "text/plain; charset=utf-8");
        assert_eq!(result.headers()["x-content-type-options"], "nosniff");
        assert_eq!(
            result.into_body().collect().await.unwrap().to_bytes(),
            "POST /events application/json {\"hello\":\"<script>\"}"
        );
    }

    #[tokio::test]
    // r[verify society.webhook.request-limits]
    async fn public_request_rejects_oversized_body_without_running_handler() {
        let handler = Arc::new(Handler {
            source: ECHO.into(),
            auth: Auth::Public,
            retell_key: None,
            outbox: None,
            request_bytes: DEFAULT_REQUEST_BYTES,
        });
        let permit = Arc::new(Arc::new(Semaphore::new(1)).acquire_owned().await.unwrap());
        let request = Request::post("/")
            .body(Full::new(Bytes::from(vec![
                b'a';
                DEFAULT_REQUEST_BYTES + 1
            ])))
            .unwrap();
        assert_eq!(handler.respond(request, permit).await.status(), 413);
    }

    #[tokio::test]
    // r[verify society.webhook.request-body-limit]
    async fn configured_request_limit_accepts_more_than_the_default() {
        let mut body = vec![b'a'; DEFAULT_REQUEST_BYTES];
        body.push(b'z');
        for (config, expected) in [(None, 413), (Some("1048576"), 200)] {
            let handler = Arc::new(Handler {
                source: r#"fn on_request(req: WebhookRequest) -> WebhookResponse {
                    WebhookResponse(200, req.body.slice(65536, 65537))
                }"#
                .into(),
                auth: Auth::Public,
                retell_key: None,
                outbox: None,
                request_bytes: request_body_limit(config).unwrap(),
            });
            let permit = Arc::new(Arc::new(Semaphore::new(1)).acquire_owned().await.unwrap());
            let request = Request::post("/")
                .body(Full::new(Bytes::from(body.clone())))
                .unwrap();
            let response = handler.respond(request, permit).await;
            assert_eq!(response.status(), expected);
            if expected == 200 {
                assert_eq!(
                    response.into_body().collect().await.unwrap().to_bytes(),
                    "z"
                );
            }
        }
        assert_eq!(request_body_limit(Some("2097152")), Ok(MAX_REQUEST_BYTES));
        for invalid in ["", "0", "2097153", "1 MiB"] {
            assert!(request_body_limit(Some(invalid)).is_err());
        }
    }
}
