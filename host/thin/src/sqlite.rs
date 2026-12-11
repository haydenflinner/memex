//! Local SQLite repository bridge (`GET /__sqlite/mounts`, `POST /__sqlite/query`)
//! and multi-PC peer pushdown handler (`ALPN = b"lit/data-query/1"`).
//!
//! Every SQLite query is guarded by:
//! 1. `host/thin`'s loopback/Origin/bridge-token gate (`httpd::gate`) on HTTP,
//!    or mutual-authenticated iroh connection (`conn.remote_id()`) on `lit/data-query/1`.
//! 2. Mount audience enforcement (`self`, `peers`, `delegated`) at admission for both
//!    transports before spending capability uses or opening SQLite.
//! 3. An attenuated `lit/cap/1/ed25519` token carrying `sqlite:read`,
//!    `scope.device == <this device>`, `scope.mount == <mount_id>`, no unknown
//!    scope dimensions, valid expiry, and bounded uses persisted durably across
//!    daemon restarts in `UseTracker`.
//! 4. Owner-only (`0600`) `~/.nina/mounts.toml` logical mount lookup.
//! 5. Bounded query concurrency semaphore + `literate_sqlite_repo::execute_query`
//!    (WAL-safe RO + SQLite authorizer + `SQLITE_DBCONFIG_DEFENSIVE` + per-connection
//!    SQLite limits + `progress_handler` timeout + `max_rows` + accumulated byte cap).

use crate::Core;
use literate_sqlite_repo::{
    decode_frame, encode_frame, execute_query, now_ms, validate_mount_id, verify_sqlite_read,
    CallerIdentity, Freshness, MountRegistry, PeerRequest, PeerResponse, QueryOptions, SqlParam,
    SqliteRepoError, SqliteUri, UseTracker, DATA_QUERY_ALPN, MAX_DATA_FRAME,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Mutex, Semaphore};

/// Default maximum concurrent SQLite queries served by one `SqliteBridge`.
pub const DEFAULT_MAX_CONCURRENT_QUERIES: usize = 8;

/// Maximum time a caller waits for a concurrency slot before receiving HTTP 503.
const CONCURRENCY_ACQUIRE_TIMEOUT: Duration = Duration::from_millis(250);

/// Default persistent SQLite path for capability spend counts.
pub fn default_cap_uses_path(mounts_path: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("NINA_CAP_USES_PATH") {
        if !p.is_empty() {
            return Some(PathBuf::from(p));
        }
    }
    if let Some(mp) = mounts_path {
        if let Some(parent) = mp.parent() {
            if !parent.as_os_str().is_empty() {
                return Some(parent.join("sqlite-cap-uses.db"));
            }
        }
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".nina").join("sqlite-cap-uses.db"))
}

/// Runtime SQLite bridge state shared across HTTP and `lit/data-query/1` peer handlers.
#[derive(Debug)]
pub struct SqliteBridge {
    pub device_id: String,
    mounts_path: Option<PathBuf>,
    fixed_registry: Option<MountRegistry>,
    extra_trusted_issuers: BTreeSet<String>,
    use_tracker: Arc<UseTracker>,
    query_semaphore: Arc<Semaphore>,
    acquire_timeout: Duration,
}

impl SqliteBridge {
    /// Construct a bridge backed by `$NINA_MOUNTS_PATH` or `~/.nina/mounts.toml`
    /// and a durable SQLite capability spend store (`$NINA_CAP_USES_PATH` or
    /// `~/.nina/sqlite-cap-uses.db`).
    pub fn for_device(device_id: impl Into<String>) -> Self {
        let device_id = device_id.into();
        let mounts_path = MountRegistry::default_path();
        let use_tracker = default_cap_uses_path(mounts_path.as_deref())
            .and_then(|p| match UseTracker::open(&p, &device_id) {
                Ok(t) => Some(t),
                Err(e) => {
                    eprintln!("thin: sqlite cap spend store ({}) failed: {e}", p.display());
                    None
                }
            })
            .unwrap_or_else(UseTracker::new);
        Self {
            device_id,
            mounts_path,
            fixed_registry: None,
            extra_trusted_issuers: BTreeSet::new(),
            use_tracker: Arc::new(use_tracker),
            query_semaphore: Arc::new(Semaphore::new(DEFAULT_MAX_CONCURRENT_QUERIES)),
            acquire_timeout: CONCURRENCY_ACQUIRE_TIMEOUT,
        }
    }

    /// Construct a bridge with explicit registry, `UseTracker` (e.g. persistent SQLite),
    /// and query concurrency cap.
    #[cfg(test)]
    pub fn from_registry_with_tracker(
        device_id: impl Into<String>,
        registry: MountRegistry,
        extra_trusted_issuers: BTreeSet<String>,
        use_tracker: UseTracker,
        max_concurrent_queries: usize,
    ) -> Self {
        Self {
            device_id: device_id.into(),
            mounts_path: None,
            fixed_registry: Some(registry),
            extra_trusted_issuers,
            use_tracker: Arc::new(use_tracker),
            query_semaphore: Arc::new(Semaphore::new(max_concurrent_queries.max(1))),
            acquire_timeout: CONCURRENCY_ACQUIRE_TIMEOUT,
        }
    }

    #[cfg(test)]
    pub fn with_acquire_timeout(mut self, timeout: Duration) -> Self {
        self.acquire_timeout = timeout;
        self
    }

    fn load_registry(&self) -> Result<MountRegistry, SqliteRepoError> {
        if let Some(reg) = &self.fixed_registry {
            return Ok(reg.clone());
        }
        match &self.mounts_path {
            Some(path) => MountRegistry::load_optional(path),
            None => Ok(MountRegistry::default()),
        }
    }

    /// Collect `(self_devices, trusted_issuers)`:
    /// - `self_devices`: ONLY this device and active devices on the owner's person roster.
    ///   These are the devices that qualify as `self` for `Audience::SelfOnly` mounts.
    /// - `trusted_issuers`: `self_devices` plus any explicitly configured `extra_trusted_issuers`.
    pub async fn identity_sets(&self, core: &Arc<Mutex<Core>>) -> (BTreeSet<String>, BTreeSet<String>) {
        let mut self_devices = BTreeSet::new();
        self_devices.insert(self.device_id.to_ascii_lowercase());
        let c = core.lock().await;
        self_devices.insert(c.device().to_ascii_lowercase());
        if let Some(person) = c.person.as_deref() {
            if let Ok(view_json) = c.kr.view(person) {
                if let Ok(v) = serde_json::from_str::<Value>(&view_json) {
                    if let Some(devs) = v.get("devices").and_then(Value::as_array) {
                        for d in devs {
                            if let Some(id) = d.get("id").and_then(Value::as_str) {
                                self_devices.insert(id.to_ascii_lowercase());
                            }
                        }
                    }
                }
            }
        }
        let mut issuers = self_devices.clone();
        for extra in &self.extra_trusted_issuers {
            issuers.insert(extra.to_ascii_lowercase());
        }
        (self_devices, issuers)
    }

    /// Handle `GET /__sqlite/mounts`: returns sanitized mount metadata (never OS paths)
    /// for the local companion caller.
    pub fn handle_http_mounts(&self) -> (u16, Value) {
        match self.load_registry() {
            Ok(reg) => (
                200,
                json!({
                    "ok": true,
                    "device": self.device_id,
                    "alpn": std::str::from_utf8(DATA_QUERY_ALPN).unwrap_or("lit/data-query/1"),
                    "mounts": reg.summaries(),
                }),
            ),
            Err(err) => (
                err.http_status(),
                json!({ "ok": false, "error": err.to_string() }),
            ),
        }
    }

    /// Resolve a mount id from either `mount` or `uri` (`sqlite://@self/<mount_id>`).
    fn resolve_requested_mount(&self, body: &Value) -> Result<String, SqliteRepoError> {
        let mount_field = body.get("mount").and_then(Value::as_str).map(str::trim);
        let uri_field = body.get("uri").and_then(Value::as_str).map(str::trim);

        let from_uri = match uri_field {
            Some(u) if !u.is_empty() => {
                let parsed = SqliteUri::parse(u)?;
                if !parsed.targets_local(&self.device_id, None) {
                    return Err(SqliteRepoError::InvalidUri(format!(
                        "URI {u:?} targets another device or circle; route remote targets over ALPN 'lit/data-query/1'"
                    )));
                }
                Some(parsed.mount_id)
            }
            _ => None,
        };

        match (mount_field.filter(|s| !s.is_empty()), from_uri) {
            (Some(m), Some(u)) => {
                validate_mount_id(m)?;
                if m != u {
                    return Err(SqliteRepoError::InvalidUri(format!(
                        "mount {m:?} does not match URI mount {u:?}"
                    )));
                }
                Ok(m.to_string())
            }
            (Some(m), None) => {
                validate_mount_id(m)?;
                Ok(m.to_string())
            }
            (None, Some(u)) => Ok(u),
            (None, None) => Err(SqliteRepoError::InvalidQuery(
                "missing `mount` or `uri` field".into(),
            )),
        }
    }

    /// Execute an audience- and capability-gated read-only SQLite query off the async runtime
    /// under the bounded query concurrency semaphore.
    #[allow(clippy::too_many_arguments)]
    pub async fn execute_authorized(
        &self,
        caller: &CallerIdentity,
        mount_id: String,
        sql: String,
        params: Vec<SqlParam>,
        cap_wire: String,
        options: QueryOptions,
        trusted_issuers: BTreeSet<String>,
        self_devices: BTreeSet<String>,
        at_ms: u64,
    ) -> Result<literate_sqlite_repo::QueryResult, SqliteRepoError> {
        let registry = self.load_registry()?;
        let mount = registry.get(&mount_id)?.clone();

        // 1. Enforce mount audience at admission BEFORE verifying/spending uses.
        mount.check_audience(caller, &self_devices, None)?;

        // 2. Verify token cryptographically, right, exact scope, and no unknown scope dimensions.
        let grant = verify_sqlite_read(
            &cap_wire,
            &trusted_issuers,
            &self.device_id,
            &mount.id,
            at_ms,
            None,
        )?;

        // 3. Enforce issuer audience rule (e.g. `self` mounts reject non-self extra issuers).
        mount.check_audience(caller, &self_devices, Some(&grant.issuer))?;

        // 4. Acquire a concurrency permit BEFORE consuming a bounded use count so
        //    temporary overload (503) does not burn a caller's 1-use token.
        let permit = tokio::time::timeout(
            self.acquire_timeout,
            self.query_semaphore.clone().acquire_owned(),
        )
        .await
        .map_err(|_| {
            SqliteRepoError::TooBusy("SQLite query concurrency limit reached; retry later".into())
        })?
        .map_err(|_| SqliteRepoError::TooBusy("SQLite query semaphore closed".into()))?;

        // 5. Durably record bounded-use spend only after admission and slot acquisition succeed.
        self.use_tracker.check_and_consume(&grant)?;

        tokio::task::spawn_blocking(move || {
            let _held_permit = permit;
            execute_query(&mount, &sql, &params, &options)
        })
        .await
        .map_err(|e| SqliteRepoError::Sqlite(format!("query worker panicked: {e}")))?
    }

    /// Handle `POST /__sqlite/query` (local loopback bridge caller = `CallerIdentity::LocalSelf`).
    pub async fn handle_http_query(
        &self,
        body: &Value,
        trusted_issuers: BTreeSet<String>,
        self_devices: BTreeSet<String>,
        at_ms: u64,
    ) -> (u16, Value) {
        let mount_id = match self.resolve_requested_mount(body) {
            Ok(m) => m,
            Err(err) => {
                return (
                    err.http_status(),
                    json!({ "ok": false, "error": err.to_string() }),
                );
            }
        };

        let Some(sql) = body.get("sql").and_then(Value::as_str) else {
            return (
                400,
                json!({ "ok": false, "error": "missing `sql` string field" }),
            );
        };

        let Some(cap_wire) = body
            .get("cap")
            .or_else(|| body.get("cap_token"))
            .and_then(Value::as_str)
        else {
            return (
                403,
                json!({ "ok": false, "error": "capability denied: missing `cap` (lit/cap/1/ed25519) token" }),
            );
        };

        let params: Vec<SqlParam> = match body.get("params") {
            None | Some(Value::Null) => Vec::new(),
            Some(v) => match serde_json::from_value(v.clone()) {
                Ok(p) => p,
                Err(e) => {
                    return (
                        400,
                        json!({ "ok": false, "error": format!("invalid `params` array: {e}") }),
                    );
                }
            },
        };

        let options = QueryOptions {
            max_rows: body
                .get("max_rows")
                .and_then(Value::as_u64)
                .map(|n| n as usize),
            max_bytes: body
                .get("max_bytes")
                .and_then(Value::as_u64)
                .map(|n| n as usize),
            max_files: body
                .get("max_files")
                .and_then(Value::as_u64)
                .map(|n| n as usize),
            timeout_ms: body.get("timeout_ms").and_then(Value::as_u64),
        };

        match self
            .execute_authorized(
                &CallerIdentity::LocalSelf,
                mount_id,
                sql.to_string(),
                params,
                cap_wire.to_string(),
                options,
                trusted_issuers,
                self_devices,
                at_ms,
            )
            .await
        {
            Ok(result) => (
                200,
                json!({
                    "ok": true,
                    "device": self.device_id,
                    "freshness": Freshness::Live,
                    "as_of_ms": at_ms,
                    "result": result,
                }),
            ),
            Err(err) => (
                err.http_status(),
                json!({ "ok": false, "error": err.to_string() }),
            ),
        }
    }

    /// Handle one decoded `ALPN = b"lit/data-query/1"` peer request from an authenticated
    /// remote iroh peer (`caller = CallerIdentity::RemotePeer(remote_device_id)`).
    pub async fn handle_peer_request(
        &self,
        caller: &CallerIdentity,
        req: PeerRequest,
        trusted_issuers: BTreeSet<String>,
        self_devices: BTreeSet<String>,
        at_ms: u64,
    ) -> PeerResponse {
        match req {
            PeerRequest::ListMounts { .. } => match self.load_registry() {
                Ok(reg) => PeerResponse::Mounts {
                    device_id: self.device_id.clone(),
                    mounts: reg.summaries_for(caller, &self_devices),
                },
                Err(err) => PeerResponse::Error {
                    code: err.http_status(),
                    error: err.to_string(),
                },
            },
            PeerRequest::Query {
                mount,
                sql,
                params,
                cap,
                max_rows,
                max_bytes,
                timeout_ms,
            } => {
                let options = QueryOptions {
                    max_rows,
                    max_bytes,
                    max_files: None,
                    timeout_ms,
                };
                match self
                    .execute_authorized(
                        caller,
                        mount,
                        sql,
                        params,
                        cap,
                        options,
                        trusted_issuers,
                        self_devices,
                        at_ms,
                    )
                    .await
                {
                    Ok(result) => PeerResponse::QueryResult {
                        device_id: self.device_id.clone(),
                        freshness: Freshness::Live,
                        as_of_ms: at_ms,
                        result,
                    },
                    Err(err) => PeerResponse::Error {
                        code: err.http_status(),
                        error: err.to_string(),
                    },
                }
            }
        }
    }
}

/// Accept incoming iroh connections negotiated on `ALPN = b"lit/data-query/1"`
/// and serve audience- and capability-gated read-only SQLite pushdown queries.
pub async fn serve_data_query_endpoint(
    ep: iroh::Endpoint,
    core: Arc<Mutex<Core>>,
    bridge: Arc<SqliteBridge>,
) {
    while let Some(incoming) = ep.accept().await {
        let Ok(mut accepting) = incoming.accept() else {
            continue;
        };
        let alpn = match accepting.alpn().await {
            Ok(a) => a,
            Err(_) => continue,
        };
        if alpn.as_slice() != DATA_QUERY_ALPN {
            continue;
        }
        let core = core.clone();
        let bridge = bridge.clone();
        tokio::spawn(async move {
            let Ok(conn) = accepting.await else {
                return;
            };
            let remote_caller = CallerIdentity::RemotePeer(conn.remote_id().to_string().to_ascii_lowercase());
            while let Ok((mut send, mut recv)) = conn.accept_bi().await {
                let core = core.clone();
                let bridge = bridge.clone();
                let caller = remote_caller.clone();
                tokio::spawn(async move {
                    let _ = handle_peer_stream(&mut send, &mut recv, &caller, &core, &bridge).await;
                });
            }
        });
    }
}

async fn handle_peer_stream(
    send: &mut iroh::endpoint::SendStream,
    recv: &mut iroh::endpoint::RecvStream,
    caller: &CallerIdentity,
    core: &Arc<Mutex<Core>>,
    bridge: &Arc<SqliteBridge>,
) -> Result<(), String> {
    let mut len_buf = [0u8; 4];
    recv.read_exact(&mut len_buf)
        .await
        .map_err(|e| format!("read frame len: {e}"))?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > MAX_DATA_FRAME {
        let err_frame = encode_frame(&PeerResponse::Error {
            code: 413,
            error: format!("frame length {len} exceeds {MAX_DATA_FRAME} byte cap"),
        })
        .map_err(|e| e.to_string())?;
        let _ = send.write_all(&err_frame).await;
        let _ = send.finish();
        return Ok(());
    }
    let mut frame = vec![0u8; 4 + len];
    frame[..4].copy_from_slice(&len_buf);
    recv.read_exact(&mut frame[4..])
        .await
        .map_err(|e| format!("read frame body: {e}"))?;

    let resp = match decode_frame::<PeerRequest>(&frame) {
        Ok(req) => {
            let (self_devices, issuers) = bridge.identity_sets(core).await;
            bridge
                .handle_peer_request(caller, req, issuers, self_devices, now_ms())
                .await
        }
        Err(err) => PeerResponse::Error {
            code: err.http_status(),
            error: err.to_string(),
        },
    };

    let out = match encode_frame(&resp) {
        Ok(bytes) => bytes,
        Err(err) => encode_frame(&PeerResponse::Error {
            code: err.http_status(),
            error: err.to_string(),
        })
        .map_err(|e| e.to_string())?,
    };
    send.write_all(&out)
        .await
        .map_err(|e| format!("write resp: {e}"))?;
    send.finish().map_err(|e| format!("finish stream: {e}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{httpd, Keyring};
    use literate_seal::identity::IdentityKey;
    use literate_sqlite_repo::{mint_sqlite_read, SqlValue};
    use rusqlite::Connection;
    use tempfile::TempDir;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    fn make_test_db(path: &std::path::Path) {
        let conn = Connection::open(path).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE sessions (id INTEGER PRIMARY KEY, title TEXT, tokens INTEGER);
             CREATE TABLE private_keys (id INTEGER PRIMARY KEY, secret TEXT);
             INSERT INTO sessions VALUES (1, 'first', 100), (2, 'second', 250);
             INSERT INTO private_keys VALUES (1, 'do-not-expose');",
        )
        .unwrap();
    }

    async fn http_raw(port: u16, req: &str) -> (u16, Value) {
        let mut sock = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        sock.write_all(req.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        sock.read_to_end(&mut buf).await.unwrap();
        let sep = buf
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .expect("http header separator");
        let head = String::from_utf8_lossy(&buf[..sep]);
        let status: u16 = head
            .lines()
            .next()
            .unwrap()
            .split_whitespace()
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        let body: Value = serde_json::from_slice(&buf[sep + 4..]).unwrap();
        (status, body)
    }

    #[tokio::test]
    async fn production_http_dispatch_enforces_bridge_cap_audience_and_persistent_uses() {
        let started = std::time::Instant::now();
        let dir = TempDir::new().unwrap();
        let db_path = dir.path().join("sessions.db");
        make_test_db(&db_path);
        let uses_db_path = dir.path().join("cap-uses.db");

        let owner_seed = [11u8; 32];
        let owner = IdentityKey::from_seed(&owner_seed);
        let device_id = owner.device_id();
        let peer_allowed = IdentityKey::from_seed(&[22u8; 32]).device_id();
        let peer_stranger = IdentityKey::from_seed(&[33u8; 32]).device_id();

        let toml = format!(
            r#"
[mounts.devin-sessions]
path = "{}"
tables = ["sessions"]
max_rows = 50
timeout_ms = 2000
audience = "self"

[mounts.peer-shared]
path = "{}"
tables = ["sessions"]
max_rows = 50
timeout_ms = 2000
audience = "peers"
allowed_peers = ["{}"]

[mounts.delegated-public]
path = "{}"
tables = ["sessions"]
max_rows = 50
timeout_ms = 2000
audience = "delegated"
"#,
            db_path.display(),
            db_path.display(),
            peer_allowed,
            db_path.display(),
        );
        let reg = MountRegistry::from_toml_str(&toml, None).unwrap();

        let kr = Keyring::new(&literate_seal::hex_lower(&owner_seed)).unwrap();
        let core = Arc::new(Mutex::new(Core::for_test(kr, None)));

        let mut self_devices = BTreeSet::new();
        self_devices.insert(device_id.clone());

        let tracker = UseTracker::open(&uses_db_path, &device_id).unwrap();
        let bridge = Arc::new(SqliteBridge::from_registry_with_tracker(
            device_id.clone(),
            reg.clone(),
            BTreeSet::new(),
            tracker,
            4,
        ));

        // Drive the REAL production `httpd::handle` + `httpd::route` dispatch path.
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let bridge_tok = httpd::bridge_token(&"aa".repeat(32));

        let server_bridge = bridge.clone();
        let server_core = core.clone();
        let server_tok = bridge_tok.clone();
        let server = tokio::spawn(async move {
            for _ in 0..8 {
                let (sock, _) = listener.accept().await.unwrap();
                let b = server_bridge.clone();
                let c = server_core.clone();
                let t = server_tok.clone();
                tokio::spawn(async move {
                    let _ = httpd::handle_for_test(sock, c, b, port, &t).await;
                });
            }
        });

        let now = now_ms();
        let cap = mint_sqlite_read(
            &owner,
            &device_id,
            "devin-sessions",
            now.saturating_sub(1000),
            Some(now + 60_000),
            None,
        )
        .unwrap()
        .wire();

        // 1. Missing bridge token is rejected with 401 by production httpd::gate.
        let (code, _) = http_raw(
            port,
            &format!("GET /__sqlite/mounts HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\n\r\n"),
        )
        .await;
        assert_eq!(code, 401);

        // 2. GET /__sqlite/mounts succeeds via production httpd::route and never leaks OS path.
        let (code, body) = http_raw(
            port,
            &format!(
                "GET /__sqlite/mounts HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\nx-nina-bridge-token: {bridge_tok}\r\n\r\n"
            ),
        )
        .await;
        assert_eq!(code, 200);
        assert_eq!(body["ok"], true);
        assert!(!body.to_string().contains(&db_path.to_string_lossy().to_string()));

        // 3. POST /__sqlite/query without cap token is rejected with 403.
        let payload_no_cap = json!({
            "mount": "devin-sessions",
            "sql": "SELECT id, title FROM sessions",
        })
        .to_string();
        let (code, _) = http_raw(
            port,
            &format!(
                "POST /__sqlite/query HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\nx-nina-bridge-token: {bridge_tok}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{}",
                payload_no_cap.len(),
                payload_no_cap
            ),
        )
        .await;
        assert_eq!(code, 403);

        // 4. Valid POST /__sqlite/query through production httpd::route succeeds.
        let payload_ok = json!({
            "uri": "sqlite://@self/devin-sessions",
            "sql": "SELECT id, title, tokens FROM sessions WHERE tokens >= $1 ORDER BY id",
            "params": [200],
            "cap": cap,
        })
        .to_string();
        let (code, body) = http_raw(
            port,
            &format!(
                "POST /__sqlite/query HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\nx-nina-bridge-token: {bridge_tok}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{}",
                payload_ok.len(),
                payload_ok
            ),
        )
        .await;
        assert_eq!(code, 200, "unexpected body: {body}");
        assert_eq!(body["ok"], true);
        assert_eq!(body["freshness"], "live");
        assert_eq!(body["result"]["columns"], json!(["id", "title", "tokens"]));
        assert_eq!(body["result"]["rows"], json!([[2, "second", 250]]));

        // 5. Un-allowlisted table is hard-denied with 403 by SQLite authorizer.
        let payload_unlisted = json!({
            "mount": "devin-sessions",
            "sql": "SELECT secret FROM private_keys",
            "cap": cap,
        })
        .to_string();
        let (code, body) = http_raw(
            port,
            &format!(
                "POST /__sqlite/query HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\nx-nina-bridge-token: {bridge_tok}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{}",
                payload_unlisted.len(),
                payload_unlisted
            ),
        )
        .await;
        assert_eq!(code, 403, "expected 403 for unlisted table, got {body}");

        // 6. Browser Origin header is rejected with 403 even with valid bridge token + cap.
        let (code, _) = http_raw(
            port,
            &format!(
                "POST /__sqlite/query HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\norigin: https://evil.example\r\nx-nina-bridge-token: {bridge_tok}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{}",
                payload_ok.len(),
                payload_ok
            ),
        )
        .await;
        assert_eq!(code, 403);

        // 7. Wrong-mount capability token is rejected with 403.
        let wrong_cap = mint_sqlite_read(
            &owner,
            &device_id,
            "other-mount",
            now.saturating_sub(1000),
            Some(now + 60_000),
            None,
        )
        .unwrap()
        .wire();
        let payload_wrong_cap = json!({
            "mount": "devin-sessions",
            "sql": "SELECT id FROM sessions",
            "cap": wrong_cap,
        })
        .to_string();
        let (code, _) = http_raw(
            port,
            &format!(
                "POST /__sqlite/query HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\nx-nina-bridge-token: {bridge_tok}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{}",
                payload_wrong_cap.len(),
                payload_wrong_cap
            ),
        )
        .await;
        assert_eq!(code, 403);

        // 8. 1-use token succeeds once via production HTTP, and stays exhausted after daemon restart!
        let one_use_cap = mint_sqlite_read(
            &owner,
            &device_id,
            "devin-sessions",
            now.saturating_sub(1000),
            Some(now + 60_000),
            Some(1),
        )
        .unwrap()
        .wire();
        let payload_one_use = json!({
            "mount": "devin-sessions",
            "sql": "SELECT count(*) FROM sessions",
            "cap": one_use_cap,
        })
        .to_string();
        let (code, _) = http_raw(
            port,
            &format!(
                "POST /__sqlite/query HTTP/1.1\r\nhost: 127.0.0.1:{port}\r\nx-nina-bridge-token: {bridge_tok}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{}",
                payload_one_use.len(),
                payload_one_use
            ),
        )
        .await;
        assert_eq!(code, 200);

        server.await.unwrap();

        // Simulate daemon restart: open a brand-new SqliteBridge pointing at the same uses DB!
        let restarted_tracker = UseTracker::open(&uses_db_path, &device_id).unwrap();
        let restarted_bridge = SqliteBridge::from_registry_with_tracker(
            device_id.clone(),
            reg.clone(),
            BTreeSet::new(),
            restarted_tracker,
            4,
        );
        let (code_after_restart, _) = restarted_bridge
            .handle_http_query(
                &json!({
                    "mount": "devin-sessions",
                    "sql": "SELECT count(*) FROM sessions",
                    "cap": one_use_cap,
                }),
                self_devices.clone(),
                self_devices.clone(),
                now,
            )
            .await;
        assert_eq!(
            code_after_restart, 403,
            "spent 1-use token must remain exhausted across daemon restart"
        );

        // Audience enforcement over peer transport:
        // (a) Stranger peer with valid cap CANNOT read `audience = "self"` mount.
        let resp_self_by_stranger = restarted_bridge
            .handle_peer_request(
                &CallerIdentity::RemotePeer(peer_stranger.clone()),
                PeerRequest::Query {
                    mount: "devin-sessions".into(),
                    sql: "SELECT count(*) FROM sessions".into(),
                    params: vec![],
                    cap: cap.clone(),
                    max_rows: None,
                    max_bytes: None,
                    timeout_ms: None,
                },
                self_devices.clone(),
                self_devices.clone(),
                now,
            )
            .await;
        assert!(
            matches!(resp_self_by_stranger, PeerResponse::Error { code: 403, .. }),
            "remote stranger must be rejected on self-only mount, got {resp_self_by_stranger:?}"
        );

        // (b) Owner's own remote device (in self_devices) CAN read `audience = "self"`.
        let resp_self_by_owner = restarted_bridge
            .handle_peer_request(
                &CallerIdentity::RemotePeer(device_id.clone()),
                PeerRequest::Query {
                    mount: "devin-sessions".into(),
                    sql: "SELECT count(*) FROM sessions".into(),
                    params: vec![],
                    cap: cap.clone(),
                    max_rows: None,
                    max_bytes: None,
                    timeout_ms: None,
                },
                self_devices.clone(),
                self_devices.clone(),
                now,
            )
            .await;
        match resp_self_by_owner {
            PeerResponse::QueryResult { result, .. } => {
                assert_eq!(result.rows[0][0], SqlValue::Integer(2));
            }
            other => panic!("expected owner device to read self mount, got {other:?}"),
        }

        // (c) `audience = "peers"` allows listed `peer_allowed` and denies `peer_stranger`.
        let peer_cap = mint_sqlite_read(
            &owner,
            &device_id,
            "peer-shared",
            now.saturating_sub(1000),
            Some(now + 60_000),
            None,
        )
        .unwrap()
        .wire();
        let resp_allowed = restarted_bridge
            .handle_peer_request(
                &CallerIdentity::RemotePeer(peer_allowed.clone()),
                PeerRequest::Query {
                    mount: "peer-shared".into(),
                    sql: "SELECT count(*) FROM sessions".into(),
                    params: vec![],
                    cap: peer_cap.clone(),
                    max_rows: None,
                    max_bytes: None,
                    timeout_ms: None,
                },
                self_devices.clone(),
                self_devices.clone(),
                now,
            )
            .await;
        assert!(matches!(resp_allowed, PeerResponse::QueryResult { .. }));

        let resp_stranger_peers = restarted_bridge
            .handle_peer_request(
                &CallerIdentity::RemotePeer(peer_stranger.clone()),
                PeerRequest::Query {
                    mount: "peer-shared".into(),
                    sql: "SELECT count(*) FROM sessions".into(),
                    params: vec![],
                    cap: peer_cap,
                    max_rows: None,
                    max_bytes: None,
                    timeout_ms: None,
                },
                self_devices.clone(),
                self_devices.clone(),
                now,
            )
            .await;
        assert!(matches!(resp_stranger_peers, PeerResponse::Error { code: 403, .. }));

        // (d) ListMounts over peer transport hides self-only mounts from non-self peers.
        let list_for_stranger = restarted_bridge
            .handle_peer_request(
                &CallerIdentity::RemotePeer(peer_stranger),
                PeerRequest::ListMounts { cap: None },
                self_devices.clone(),
                self_devices.clone(),
                now,
            )
            .await;
        match list_for_stranger {
            PeerResponse::Mounts { mounts, .. } => {
                let ids: Vec<&str> = mounts.iter().map(|m| m.mount_id.as_str()).collect();
                assert_eq!(ids, vec!["delegated-public"]);
            }
            other => panic!("expected Mounts response, got {other:?}"),
        }

        println!(
            "TORTURE_METRIC {}",
            json!({
                "suite": "thin-sqlite",
                "scenario": "production_http_dispatch_audience_and_restart_persistence",
                "status": "pass",
                "elapsed_ms": started.elapsed().as_millis(),
                "metrics": {
                    "http_checks": 8,
                    "restart_replay_blocked": true,
                    "peer_audience_checks": 5,
                }
            })
        );
    }

    #[tokio::test]
    async fn concurrency_semaphore_bounds_simultaneous_sqlite_queries() {
        let started = std::time::Instant::now();
        let dir = TempDir::new().unwrap();
        let db_path = dir.path().join("slow.db");
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch("CREATE TABLE nums (n INTEGER);").unwrap();
            let mut stmt = conn.prepare("INSERT INTO nums VALUES (?1)").unwrap();
            for i in 0..80 {
                stmt.execute([i]).unwrap();
            }
        }
        let toml = format!(
            r#"
[mounts.nums]
path = "{}"
tables = ["nums"]
max_rows = 100
timeout_ms = 2000
"#,
            db_path.display()
        );
        let reg = MountRegistry::from_toml_str(&toml, None).unwrap();
        let owner = IdentityKey::from_seed(&[44u8; 32]);
        let device_id = owner.device_id();
        let mut self_devices = BTreeSet::new();
        self_devices.insert(device_id.clone());

        // Concurrency limit = 1 and tight acquire timeout (25ms).
        let bridge = Arc::new(
            SqliteBridge::from_registry_with_tracker(
                device_id.clone(),
                reg,
                BTreeSet::new(),
                UseTracker::new(),
                1,
            )
            .with_acquire_timeout(Duration::from_millis(25)),
        );

        let now = now_ms();
        let cap = mint_sqlite_read(
            &owner,
            &device_id,
            "nums",
            now.saturating_sub(1000),
            Some(now + 60_000),
            None,
        )
        .unwrap()
        .wire();

        // Hold the single concurrency slot manually to deterministically test 503 TooBusy.
        let held = bridge.query_semaphore.clone().acquire_owned().await.unwrap();
        let (code, body) = bridge
            .handle_http_query(
                &json!({
                    "mount": "nums",
                    "sql": "SELECT count(*) FROM nums",
                    "cap": cap,
                }),
                self_devices.clone(),
                self_devices.clone(),
                now,
            )
            .await;
        assert_eq!(code, 503, "expected 503 TooBusy while semaphore saturated, got {body}");
        drop(held);

        // Once permit is released, query succeeds cleanly.
        let (code2, body2) = bridge
            .handle_http_query(
                &json!({
                    "mount": "nums",
                    "sql": "SELECT count(*) FROM nums",
                    "cap": cap,
                }),
                self_devices.clone(),
                self_devices,
                now,
            )
            .await;
        assert_eq!(code2, 200, "expected 200 after permit release, got {body2}");
        println!(
            "TORTURE_METRIC {}",
            json!({
                "suite": "thin-sqlite",
                "scenario": "concurrency_semaphore_saturation_and_recovery",
                "status": "pass",
                "elapsed_ms": started.elapsed().as_millis(),
                "metrics": {
                    "saturated_status": code,
                    "recovered_status": code2,
                }
            })
        );
    }
}
