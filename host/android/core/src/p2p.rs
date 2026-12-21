//! Encrypted off-LAN `iroh` P2P daemon transport & QR pairing verification
//! for Android (`libnina.so`, `host/android/core`).
//!
//! Uses the workspace `literate-bridge` native `iroh 1.6.0` runtime (UDP hole
//! punching + relay fallback) and `literate-seal` Ed25519 signature checks.
//! Never smuggles failure via sentinels: every entry point returns a typed
//! [`P2pResponse`] envelope (`status: "ok" | "err"` with [`P2pError`]).

use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use literate_bridge::Bridge;
use literate_seal::identity::verify_sig;
use literate_seal::{b64, unb64, unb64u};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const PAIR_PROTOCOL: &str = "memex.pair.v1";
pub const PAIR_URI_PREFIX: &str = "memex-pair://v1#";
pub const PAIR_FRAGMENT_MARKER: &str = "#t=pair.";
pub const IROH_RPC_PROTOCOL: &str = "memex.iroh.rpc.v1";
pub const MAX_P2P_FRAME_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_CLOCK_SKEW_MS: u64 = 60_000;

/// Explicit typed error for Android `iroh` QR pairing and P2P daemon transport.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum P2pError {
    InvalidRequest { message: String },
    InvalidTicket { message: String },
    TamperedSignature { message: String },
    ExpiredTicket { expires_at_ms: u64, now_ms: u64 },
    NotYetValid { issued_at_ms: u64, now_ms: u64 },
    InvalidRelayUrl { message: String },
    BridgeUnavailable { message: String },
    PeerOffline { message: String },
    SessionNotFound { session_id: String },
    FramingError { message: String },
    SerializationError { message: String },
}

/// Explicit typed JSON envelope returned across the JNI boundary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum P2pResponse<T> {
    Ok { data: T },
    Err { error: P2pError },
}

impl<T: Serialize> P2pResponse<T> {
    pub fn from_result(res: Result<T, P2pError>) -> Self {
        match res {
            Ok(data) => Self::Ok { data },
            Err(error) => Self::Err { error },
        }
    }

    pub fn to_json_string(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|e| {
            let fallback: P2pResponse<Value> = P2pResponse::Err {
                error: P2pError::SerializationError {
                    message: e.to_string(),
                },
            };
            serde_json::to_string(&fallback).unwrap_or_else(|_| {
                r#"{"status":"err","error":{"code":"serialization_error","message":"failed to encode p2p response"}}"#
                    .to_owned()
            })
        })
    }
}

/// Verified `memex.pair.v1` QR pairing ticket payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairingTicketPayload {
    pub v: u8,
    pub protocol: String,
    pub ticket_id: String,
    pub host_id: String,
    pub device_id: String,
    pub peer_ticket: String,
    pub relay_url: String,
    pub daemon_alpn: String,
    pub pairing_secret: String,
    pub issued_at_ms: u64,
    pub expires_at_ms: u64,
}

/// Result of cryptographically verifying a scanned or pasted QR pairing ticket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedPairingTicket {
    pub payload: PairingTicketPayload,
    pub signature_b64u: String,
}

/// Framed HTTP-style request carried inside an encrypted `iroh` stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct P2pHttpRequest {
    pub protocol: String,
    pub request_id: String,
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub pairing_secret: String,
}

/// Framed HTTP-style response returned over an encrypted `iroh` stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct P2pHttpResponse {
    pub protocol: String,
    pub request_id: String,
    pub status_code: u16,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub transport_path: String,
}

/// Normalized SSE frame transported over an encrypted `iroh` P2P stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct P2pSseFrame {
    pub seq: u64,
    pub event: String,
    pub data: String,
    pub ts_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectPeerRequest {
    pub raw_ticket: String,
    #[serde(default)]
    pub client_secret_hex: String,
    pub now_ms: u64,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectedPeerInfo {
    pub session_id: String,
    pub host_id: String,
    pub device_id: String,
    pub remote_id: String,
    pub relay_url: String,
    pub badge_label: String,
    pub transport_path: String,
    pub client_secret_hex: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerRpcCallRequest {
    pub session_id: String,
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerSsePollRequest {
    pub session_id: String,
    #[serde(default)]
    pub after_seq: u64,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerSsePollResult {
    pub session_id: String,
    pub connected: bool,
    pub badge_label: String,
    pub frames: Vec<P2pSseFrame>,
}

#[derive(Debug, Clone)]
struct LivePeerSession {
    session_id: String,
    endpoint_handle: u64,
    conn_handle: u64,
    host_id: String,
    device_id: String,
    remote_id: String,
    relay_url: String,
    pairing_secret: String,
    client_secret_hex: String,
}

struct P2pRegistry {
    next_id: u64,
    next_op_id: u64,
    sessions: HashMap<String, LivePeerSession>,
}

impl Default for P2pRegistry {
    fn default() -> Self {
        Self {
            next_id: 1,
            next_op_id: 100_000,
            sessions: HashMap::new(),
        }
    }
}

static P2P_REGISTRY: OnceLock<Mutex<P2pRegistry>> = OnceLock::new();

fn registry() -> &'static Mutex<P2pRegistry> {
    P2P_REGISTRY.get_or_init(|| Mutex::new(P2pRegistry::default()))
}

fn next_op_id() -> u64 {
    let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
    let id = reg.next_op_id;
    reg.next_op_id += 1;
    id
}

/// Honest connection badge label for P2P transport state.
pub fn p2p_badge_label(connected: bool) -> &'static str {
    if connected {
        "CONNECTED (iroh)"
    } else {
        "DISCONNECTED"
    }
}

/// Validate relay URL policy: empty (direct), `https://`, or loopback `http://`.
pub fn validate_relay_url(raw: &str) -> Result<String, P2pError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if let Some(rest) = trimmed.strip_prefix("https://") {
        let host = rest.split(['/', ':', '?']).next().unwrap_or("");
        if host.is_empty() || trimmed.chars().any(char::is_whitespace) {
            return Err(P2pError::InvalidRelayUrl {
                message: "https relay URL missing host".into(),
            });
        }
        return Ok(trimmed.to_owned());
    }
    if let Some(rest) = trimmed.strip_prefix("http://") {
        let host = if rest.starts_with('[') {
            rest.split(']')
                .next()
                .map(|h| format!("{h}]"))
                .unwrap_or_default()
        } else {
            rest.split(['/', ':', '?']).next().unwrap_or("").to_owned()
        };
        let lower = host.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "127.0.0.1" | "localhost" | "[::1]" | "10.0.2.2"
        ) && !trimmed.chars().any(char::is_whitespace)
        {
            return Ok(trimmed.to_owned());
        }
        return Err(P2pError::InvalidRelayUrl {
            message: format!("plain http relay is restricted to loopback, got '{host}'"),
        });
    }
    Err(P2pError::InvalidRelayUrl {
        message: "relay_url must use https:// or loopback http://".into(),
    })
}

fn extract_signed_parts(raw: &str) -> Result<(&str, &str), P2pError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(P2pError::InvalidTicket {
            message: "pairing ticket is empty".into(),
        });
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err(P2pError::InvalidTicket {
            message: "pairing ticket must not contain whitespace".into(),
        });
    }
    let body = if let Some(rest) = trimmed.strip_prefix(PAIR_URI_PREFIX) {
        rest
    } else if let Some(idx) = trimmed.find(PAIR_FRAGMENT_MARKER) {
        let prefix = &trimmed[..idx];
        if !(prefix.starts_with("https://") || prefix.starts_with("http://")) {
            return Err(P2pError::InvalidTicket {
                message: "pairing URL must start with https:// or http://".into(),
            });
        }
        &trimmed[idx + PAIR_FRAGMENT_MARKER.len()..]
    } else if let Some(rest) = trimmed.strip_prefix("pair.") {
        rest
    } else {
        return Err(P2pError::InvalidTicket {
            message: "expected memex-pair://v1# or #t=pair. prefix".into(),
        });
    };
    let (payload_b64u, sig_b64u) = body
        .split_once('.')
        .ok_or_else(|| P2pError::InvalidTicket {
            message: "missing signature separator".into(),
        })?;
    if payload_b64u.is_empty() || sig_b64u.is_empty() || sig_b64u.contains('.') {
        return Err(P2pError::InvalidTicket {
            message: "malformed signed pairing envelope".into(),
        });
    }
    Ok((payload_b64u, sig_b64u))
}

/// Cryptographically verify a `memex.pair.v1` QR pairing ticket on Android.
/// Fails closed on tampered payload/signature, expiry, future timestamp, or
/// insecure relay URL.
// r[impl android.iroh.qr-pairing]
pub fn parse_and_verify_pairing_ticket(
    raw: &str,
    now_ms: u64,
) -> Result<VerifiedPairingTicket, P2pError> {
    let (payload_b64u, sig_b64u) = extract_signed_parts(raw)?;
    let payload_bytes = unb64u(payload_b64u).map_err(|e| P2pError::InvalidTicket {
        message: format!("payload base64url decode failed: {e}"),
    })?;
    let sig_bytes = unb64u(sig_b64u).map_err(|e| P2pError::InvalidTicket {
        message: format!("signature base64url decode failed: {e}"),
    })?;
    if sig_bytes.len() != 64 {
        return Err(P2pError::TamperedSignature {
            message: "Ed25519 signature must be 64 bytes".into(),
        });
    }
    let payload: PairingTicketPayload =
        serde_json::from_slice(&payload_bytes).map_err(|e| P2pError::InvalidTicket {
            message: format!("payload JSON decode failed: {e}"),
        })?;
    if payload.v != 1 || payload.protocol != PAIR_PROTOCOL {
        return Err(P2pError::InvalidTicket {
            message: format!(
                "unsupported pairing ticket version={} protocol={}",
                payload.v, payload.protocol
            ),
        });
    }
    verify_sig(&payload.device_id, payload_b64u.as_bytes(), &sig_bytes).map_err(|_| {
        P2pError::TamperedSignature {
            message: "Ed25519 pairing ticket signature failed verification".into(),
        }
    })?;
    if now_ms > payload.expires_at_ms {
        return Err(P2pError::ExpiredTicket {
            expires_at_ms: payload.expires_at_ms,
            now_ms,
        });
    }
    if payload.issued_at_ms > now_ms.saturating_add(MAX_CLOCK_SKEW_MS) {
        return Err(P2pError::NotYetValid {
            issued_at_ms: payload.issued_at_ms,
            now_ms,
        });
    }
    if payload.peer_ticket.trim().is_empty() {
        return Err(P2pError::InvalidTicket {
            message: "peer_ticket is empty".into(),
        });
    }
    validate_relay_url(&payload.relay_url)?;
    if payload.pairing_secret.trim().len() < 16 {
        return Err(P2pError::InvalidTicket {
            message: "pairing_secret is too short".into(),
        });
    }
    Ok(VerifiedPairingTicket {
        payload,
        signature_b64u: sig_b64u.to_owned(),
    })
}

/// Encode a typed request or response into a 4-byte big-endian length-prefixed
/// canonical JSON frame for encrypted `iroh` streams.
// r[impl android.iroh.p2p-transport]
pub fn encode_p2p_frame<T: Serialize>(value: &T) -> Result<Vec<u8>, P2pError> {
    let payload = serde_json::to_vec(value).map_err(|e| P2pError::SerializationError {
        message: e.to_string(),
    })?;
    if payload.len() > MAX_P2P_FRAME_BYTES {
        return Err(P2pError::FramingError {
            message: format!(
                "frame size {} exceeds ceiling {}",
                payload.len(),
                MAX_P2P_FRAME_BYTES
            ),
        });
    }
    let len = payload.len() as u32;
    let mut out = Vec::with_capacity(4 + payload.len());
    out.extend_from_slice(&len.to_be_bytes());
    out.extend_from_slice(&payload);
    Ok(out)
}

/// Decode one 4-byte big-endian length-prefixed canonical JSON frame.
// r[impl android.iroh.p2p-transport]
pub fn decode_p2p_frame<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Result<T, P2pError> {
    if bytes.len() < 4 {
        return Err(P2pError::FramingError {
            message: "frame header truncated (< 4 bytes)".into(),
        });
    }
    let len = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    if len == 0 || len > MAX_P2P_FRAME_BYTES {
        return Err(P2pError::FramingError {
            message: format!("invalid frame length {len}"),
        });
    }
    if bytes.len() != 4 + len {
        return Err(P2pError::FramingError {
            message: format!(
                "frame length mismatch: header={len}, actual={}",
                bytes.len().saturating_sub(4)
            ),
        });
    }
    serde_json::from_slice(&bytes[4..]).map_err(|e| P2pError::FramingError {
        message: format!("frame JSON decode failed: {e}"),
    })
}

/// Parse an SSE text chunk received over an encrypted `iroh` stream into
/// ordered [`P2pSseFrame`] records, ignoring keepalive comment lines.
// r[impl android.iroh.p2p-transport]
pub fn parse_sse_frames(raw_chunk: &str) -> Vec<P2pSseFrame> {
    let mut frames = Vec::new();
    let mut current_id: u64 = 0;
    let mut current_event = "message".to_owned();
    let mut data_lines: Vec<&str> = Vec::new();

    for raw_line in raw_chunk.lines().chain(std::iter::once("")) {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() {
            if !data_lines.is_empty() {
                let data = data_lines.join("\n");
                let parsed: Option<Value> = serde_json::from_str(&data).ok();
                let seq = parsed
                    .as_ref()
                    .and_then(|v| v.get("seq").and_then(Value::as_u64))
                    .unwrap_or(current_id);
                let ts_ms = parsed
                    .as_ref()
                    .and_then(|v| v.get("ts_ms").and_then(Value::as_u64))
                    .unwrap_or(0);
                frames.push(P2pSseFrame {
                    seq,
                    event: current_event.clone(),
                    data,
                    ts_ms,
                });
                data_lines.clear();
                current_event = "message".to_owned();
                current_id = 0;
            }
            continue;
        }
        if line.starts_with(':') {
            continue;
        }
        if let Some(rest) = line.strip_prefix("id:") {
            if let Ok(id) = rest.trim().parse::<u64>() {
                current_id = id;
            }
        } else if let Some(rest) = line.strip_prefix("event:") {
            let ev = rest.trim();
            if !ev.is_empty() {
                current_event = ev.to_owned();
            }
        } else if let Some(rest) = line.strip_prefix("data:") {
            data_lines.push(rest.trim_start());
        }
    }
    frames
}

/// Drive one async op on `literate_bridge::Bridge` until its matching `id`
/// answer returns or `timeout` expires.
fn await_bridge_op(
    bridge: &Bridge,
    op_id: u64,
    msg: &Value,
    timeout: Duration,
) -> Result<Value, P2pError> {
    let serialized = serde_json::to_string(msg).map_err(|e| P2pError::SerializationError {
        message: e.to_string(),
    })?;
    bridge.call(&serialized);
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        let wait = remaining.min(Duration::from_millis(120));
        let Some(batch_raw) = bridge.next_batch(wait) else {
            continue;
        };
        let Ok(Value::Array(items)) = serde_json::from_str::<Value>(&batch_raw) else {
            continue;
        };
        for item in items {
            if item.get("id").and_then(Value::as_u64) == Some(op_id) {
                if let Some(err) = item.get("err").and_then(Value::as_str) {
                    return Err(P2pError::PeerOffline {
                        message: err.to_owned(),
                    });
                }
                return Ok(item.get("ok").cloned().unwrap_or(Value::Null));
            }
        }
    }
    Err(P2pError::PeerOffline {
        message: "iroh P2P peer operation timed out".into(),
    })
}

/// Establish an encrypted `iroh` P2P session using a verified QR pairing ticket.
// r[impl android.iroh.p2p-transport]
pub fn connect_peer_with_bridge(
    bridge: Option<&Bridge>,
    req: &ConnectPeerRequest,
) -> Result<ConnectedPeerInfo, P2pError> {
    let verified = parse_and_verify_pairing_ticket(&req.raw_ticket, req.now_ms)?;
    let bridge = bridge.ok_or_else(|| P2pError::BridgeUnavailable {
        message: "native iroh bridge is not initialized".into(),
    })?;
    let timeout = Duration::from_millis(req.timeout_ms.unwrap_or(8_000).clamp(500, 30_000));

    let bind_id = next_op_id();
    let bind_res = await_bridge_op(
        bridge,
        bind_id,
        &json!({
            "id": bind_id,
            "op": "bind",
            "relay": verified.payload.relay_url,
            "secret": req.client_secret_hex,
        }),
        timeout,
    )?;
    let ep_handle =
        bind_res
            .get("h")
            .and_then(Value::as_u64)
            .ok_or_else(|| P2pError::BridgeUnavailable {
                message: "iroh bind response omitted endpoint handle".into(),
            })?;
    let client_secret_hex = bind_res
        .get("secret")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();

    let conn_id = next_op_id();
    let conn_res = await_bridge_op(
        bridge,
        conn_id,
        &json!({
            "id": conn_id,
            "op": "connect",
            "h": ep_handle,
            "ticket": verified.payload.peer_ticket,
        }),
        timeout,
    )?;
    let conn_handle =
        conn_res
            .get("h")
            .and_then(Value::as_u64)
            .ok_or_else(|| P2pError::PeerOffline {
                message: "iroh connect response omitted connection handle".into(),
            })?;
    let remote_id = conn_res
        .get("remote")
        .and_then(Value::as_str)
        .unwrap_or(&verified.payload.device_id)
        .to_owned();

    let path_raw = bridge.call_sync(&json!({ "op": "path", "h": conn_handle }).to_string());
    let transport_path = serde_json::from_str::<Value>(&path_raw)
        .ok()
        .and_then(|v| v.get("ok").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_else(|| "iroh".to_owned());

    let session_id = {
        let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
        let sid = format!("iroh-sess-{}", reg.next_id);
        reg.next_id += 1;
        reg.sessions.insert(
            sid.clone(),
            LivePeerSession {
                session_id: sid.clone(),
                endpoint_handle: ep_handle,
                conn_handle,
                host_id: verified.payload.host_id.clone(),
                device_id: verified.payload.device_id.clone(),
                remote_id: remote_id.clone(),
                relay_url: verified.payload.relay_url.clone(),
                pairing_secret: verified.payload.pairing_secret.clone(),
                client_secret_hex: client_secret_hex.clone(),
            },
        );
        sid
    };

    Ok(ConnectedPeerInfo {
        session_id,
        host_id: verified.payload.host_id,
        device_id: verified.payload.device_id,
        remote_id,
        relay_url: verified.payload.relay_url,
        badge_label: p2p_badge_label(true).to_owned(),
        transport_path,
        client_secret_hex,
    })
}

/// Send one framed HTTP-style RPC request over an active encrypted `iroh` P2P
/// session and decode the peer's response frame.
// r[impl android.iroh.p2p-transport]
pub fn send_peer_request_with_bridge(
    bridge: Option<&Bridge>,
    req: &PeerRpcCallRequest,
) -> Result<P2pHttpResponse, P2pError> {
    let session = {
        let reg = registry().lock().unwrap_or_else(|e| e.into_inner());
        reg.sessions
            .get(&req.session_id)
            .cloned()
            .ok_or_else(|| P2pError::SessionNotFound {
                session_id: req.session_id.clone(),
            })?
    };
    let bridge = bridge.ok_or_else(|| P2pError::BridgeUnavailable {
        message: "native iroh bridge is not initialized".into(),
    })?;
    let timeout = Duration::from_millis(req.timeout_ms.unwrap_or(8_000).clamp(500, 30_000));

    let open_id = next_op_id();
    let stream_res = await_bridge_op(
        bridge,
        open_id,
        &json!({ "id": open_id, "op": "open", "h": session.conn_handle }),
        timeout,
    )?;
    let stream_h =
        stream_res
            .get("h")
            .and_then(Value::as_u64)
            .ok_or_else(|| P2pError::PeerOffline {
                message: "iroh stream open failed".into(),
            })?;

    let req_id = format!("req-{}", next_op_id());
    let wire_req = P2pHttpRequest {
        protocol: IROH_RPC_PROTOCOL.to_owned(),
        request_id: req_id,
        method: req.method.clone(),
        path: req.path.clone(),
        headers: req.headers.clone(),
        body: req.body.clone(),
        pairing_secret: session.pairing_secret.clone(),
    };
    let frame = encode_p2p_frame(&wire_req)?;

    let send_id = next_op_id();
    await_bridge_op(
        bridge,
        send_id,
        &json!({ "id": send_id, "op": "send", "h": stream_h, "b": b64(&frame) }),
        timeout,
    )?;
    let fin_id = next_op_id();
    await_bridge_op(
        bridge,
        fin_id,
        &json!({ "id": fin_id, "op": "finish", "h": stream_h }),
        timeout,
    )?;

    let recv_id = next_op_id();
    let recv_res = await_bridge_op(
        bridge,
        recv_id,
        &json!({ "id": recv_id, "op": "recv", "h": stream_h }),
        timeout,
    )?;
    let _ = bridge.call_sync(&json!({ "op": "free", "h": stream_h }).to_string());

    let encoded_resp = recv_res.as_str().ok_or_else(|| P2pError::PeerOffline {
        message: "iroh peer closed stream before sending response".into(),
    })?;
    let raw_bytes = unb64(encoded_resp).map_err(|e| P2pError::FramingError {
        message: format!("invalid base64 response frame: {e}"),
    })?;
    decode_p2p_frame::<P2pHttpResponse>(&raw_bytes)
}

/// Poll SSE events from a connected peer over an encrypted `iroh` request to
/// `/v1/ext/stream?after_seq=<n>&once=1`.
pub fn poll_peer_sse_with_bridge(
    bridge: Option<&Bridge>,
    req: &PeerSsePollRequest,
) -> Result<PeerSsePollResult, P2pError> {
    let call = PeerRpcCallRequest {
        session_id: req.session_id.clone(),
        method: "GET".to_owned(),
        path: format!("/v1/ext/stream?after_seq={}&once=1", req.after_seq),
        headers: BTreeMap::from([("accept".to_owned(), "text/event-stream".to_owned())]),
        body: String::new(),
        timeout_ms: req.timeout_ms,
    };
    let resp = send_peer_request_with_bridge(bridge, &call)?;
    if !(200..=299).contains(&resp.status_code) {
        return Err(P2pError::PeerOffline {
            message: format!("peer SSE poll failed with HTTP {}", resp.status_code),
        });
    }
    let frames = parse_sse_frames(&resp.body);
    Ok(PeerSsePollResult {
        session_id: req.session_id.clone(),
        connected: true,
        badge_label: p2p_badge_label(true).to_owned(),
        frames,
    })
}

/// Disconnect and free an active encrypted `iroh` P2P session.
pub fn disconnect_peer_with_bridge(
    bridge: Option<&Bridge>,
    session_id: &str,
) -> Result<Value, P2pError> {
    let removed = {
        let mut reg = registry().lock().unwrap_or_else(|e| e.into_inner());
        reg.sessions.remove(session_id)
    };
    let Some(sess) = removed else {
        return Err(P2pError::SessionNotFound {
            session_id: session_id.to_owned(),
        });
    };
    if let Some(b) = bridge {
        let _ = b.call_sync(&json!({ "op": "close", "h": sess.conn_handle }).to_string());
        let _ = b.call_sync(&json!({ "op": "free", "h": sess.conn_handle }).to_string());
        let _ = b.call_sync(&json!({ "op": "free", "h": sess.endpoint_handle }).to_string());
    }
    Ok(json!({
        "session_id": sess.session_id,
        "host_id": sess.host_id,
        "device_id": sess.device_id,
        "remote_id": sess.remote_id,
        "relay_url": sess.relay_url,
        "client_secret_hex": sess.client_secret_hex,
        "disconnected": true,
        "badge_label": p2p_badge_label(false),
    }))
}

// ── JSON JNI handlers ────────────────────────────────────────────────────

pub fn handle_verify_ticket_json(raw_ticket: &str, now_ms: u64) -> String {
    P2pResponse::from_result(parse_and_verify_pairing_ticket(raw_ticket, now_ms)).to_json_string()
}

pub fn handle_connect_peer_json(bridge: Option<&Bridge>, request_json: &str) -> String {
    let res = serde_json::from_str::<ConnectPeerRequest>(request_json)
        .map_err(|e| P2pError::InvalidRequest {
            message: format!("invalid ConnectPeerRequest JSON: {e}"),
        })
        .and_then(|req| connect_peer_with_bridge(bridge, &req));
    P2pResponse::from_result(res).to_json_string()
}

pub fn handle_peer_request_json(bridge: Option<&Bridge>, request_json: &str) -> String {
    let res = serde_json::from_str::<PeerRpcCallRequest>(request_json)
        .map_err(|e| P2pError::InvalidRequest {
            message: format!("invalid PeerRpcCallRequest JSON: {e}"),
        })
        .and_then(|req| send_peer_request_with_bridge(bridge, &req));
    P2pResponse::from_result(res).to_json_string()
}

pub fn handle_poll_sse_json(bridge: Option<&Bridge>, request_json: &str) -> String {
    let res = serde_json::from_str::<PeerSsePollRequest>(request_json)
        .map_err(|e| P2pError::InvalidRequest {
            message: format!("invalid PeerSsePollRequest JSON: {e}"),
        })
        .and_then(|req| poll_peer_sse_with_bridge(bridge, &req));
    P2pResponse::from_result(res).to_json_string()
}

pub fn handle_disconnect_peer_json(bridge: Option<&Bridge>, session_id: &str) -> String {
    P2pResponse::from_result(disconnect_peer_with_bridge(bridge, session_id)).to_json_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use literate_seal::b64u;
    use literate_seal::identity::IdentityKey;

    const NOW: u64 = 1_780_000_000_000;

    fn signed_ticket(ttl_ms: u64, relay: &str) -> (String, PairingTicketPayload) {
        let id = IdentityKey::from_seed(&[0x33u8; 32]);
        let payload = PairingTicketPayload {
            v: 1,
            protocol: PAIR_PROTOCOL.to_owned(),
            ticket_id: "pair-test-1".to_owned(),
            host_id: "mac-studio".to_owned(),
            device_id: id.device_id(),
            peer_ticket: id.device_id(),
            relay_url: relay.to_owned(),
            daemon_alpn: "lit/page-sync/1".to_owned(),
            pairing_secret: format!("pair-test-secret-{:016x}", 0xaabb_ccdd_1122_3344u64),
            issued_at_ms: NOW,
            expires_at_ms: NOW + ttl_ms,
        };
        let payload_b64u = b64u(&serde_json::to_vec(&payload).expect("json"));
        let sig_b64u = b64u(&id.sign(payload_b64u.as_bytes()).to_bytes());
        (
            format!("{PAIR_URI_PREFIX}{payload_b64u}.{sig_b64u}"),
            payload,
        )
    }

    // r[verify android.iroh.qr-pairing]
    #[test]
    fn verifies_valid_ticket_and_rejects_tamper_and_expiry() {
        let (uri, expected) = signed_ticket(60_000, "https://relay.vannevar.tech");
        let ok = parse_and_verify_pairing_ticket(&uri, NOW + 1_000).expect("valid");
        assert_eq!(ok.payload, expected);

        assert!(matches!(
            parse_and_verify_pairing_ticket(&uri, NOW + 60_001),
            Err(P2pError::ExpiredTicket { .. })
        ));

        let mut tampered = uri.clone().into_bytes();
        let last = tampered.len() - 1;
        tampered[last] = if tampered[last] == b'A' { b'B' } else { b'A' };
        let bad = String::from_utf8(tampered).expect("utf8");
        assert!(matches!(
            parse_and_verify_pairing_ticket(&bad, NOW + 1_000),
            Err(P2pError::TamperedSignature { .. })
        ));
    }

    // r[verify android.iroh.p2p-transport]
    #[test]
    fn encodes_and_decodes_p2p_frames_and_sse_chunks() {
        let req = P2pHttpRequest {
            protocol: IROH_RPC_PROTOCOL.to_owned(),
            request_id: "req-1".to_owned(),
            method: "POST".to_owned(),
            path: "/v1/ext/items/42/reply".to_owned(),
            headers: BTreeMap::from([("content-type".to_owned(), "application/json".to_owned())]),
            body: r#"{"id":42,"expected_version":2,"comment":"ship"}"#.to_owned(),
            pairing_secret: "a".repeat(20),
        };
        let frame = encode_p2p_frame(&req).expect("encode");
        let decoded: P2pHttpRequest = decode_p2p_frame(&frame).expect("decode");
        assert_eq!(decoded, req);

        // Truncated frame fails closed.
        assert!(matches!(
            decode_p2p_frame::<P2pHttpRequest>(&frame[..frame.len() - 2]),
            Err(P2pError::FramingError { .. })
        ));

        let sse = ": keepalive\n\nid: 7\nevent: agent_event\ndata: {\"seq\":7,\"kind\":\"needs_you\",\"ts_ms\":900}\n\n";
        let frames = parse_sse_frames(sse);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].seq, 7);
        assert_eq!(frames[0].event, "agent_event");
        assert_eq!(frames[0].ts_ms, 900);
    }

    // r[verify android.iroh.p2p-transport]
    #[test]
    fn missing_bridge_or_session_fails_closed_honestly() {
        let (uri, _) = signed_ticket(60_000, "https://relay.vannevar.tech");
        let resp = handle_connect_peer_json(
            None,
            &json!({ "raw_ticket": uri, "now_ms": NOW + 100 }).to_string(),
        );
        let v: Value = serde_json::from_str(&resp).expect("json");
        assert_eq!(v["status"], "err");
        assert_eq!(v["error"]["code"], "bridge_unavailable");
        assert_eq!(p2p_badge_label(false), "DISCONNECTED");
        assert_eq!(p2p_badge_label(true), "CONNECTED (iroh)");
    }
}
