//! Internal adapter seam ("cleavable yoke") wrapping `laravel-rust`.
//!
//! This is the ONLY module in the workspace that imports `laravel::*` directly.
//! Everything outside `seam.rs` speaks Nina's own config/request/effect types so
//! upgrading or swapping `laravel-rust` internals touches one file.

use crate::assets;
use crate::bridge::{csv_row, BridgeClient, BridgeConfig};
use crate::cron::{CronSchedule, UtcMinute};
use crate::federation::{
    valid_slug, CastleInvite, CastleJoinRequest, CastleRole, FedEnvelope, FedIdentity, FedManifest,
    PullAuth, QualifiedPageName,
};
use crate::page_core::{
    encode_form_lines, CompiledPageInfo, PageEngine, PageRequest, WebEffect, WebResp,
    MAX_HOST_ROUNDS, STATUS_NEED_HOST,
};
use crate::ro_mount::{query_ro_mount, RoMountConfig};
use crate::routing::{
    allowed_methods_for_path, match_route, match_sse_route, match_ws_route, split_sql_statements,
    MiddlewareTag, PageManifest,
};
use crate::tls::{BuiltTls, TlsConfig};
use axum::extract::ws::{CloseFrame, Message as WsMessage, WebSocket, WebSocketUpgrade};
use base64::Engine as _;
use futures_util::{SinkExt as _, StreamExt as _, TryStreamExt as _};
use hyper_util::rt::TokioIo;
use laravel::cache;
use laravel::config::database::ConnectionConfig;
use laravel::config::filesystems::LocalDisk;
use laravel::config::mail::MailerConfig;
use laravel::config::Env;
use laravel::crypt::{self, Cipher, Encrypter};
use laravel::db;
use laravel::db::sqlx::sqlite::SqliteConnectOptions;
use laravel::db::sqlx::{AssertSqlSafe, Column as _, Row as _, Sqlite, TypeInfo as _, ValueRef as _};
use laravel::hash;
use laravel::http::sse::{Event as SseEvent, EventStream};
use laravel::http::{IntoResponse as _, Json, Method, Request, Response, StatusCode};
use laravel::mail::{self, Attachment, Email, Message, SentMessage, Transport};
use laravel::queue::Queueable;
use laravel::rate_limit::{self, Limit};
use laravel::routing::Params;
use laravel::storage;
use laravel::testing::MakesHttpRequests;
use laravel::time::ToSpan;
use laravel::Application;
use literate_seal::{
    pqhybrid::{HybridSignature, HybridVerifyingKey, PqSealedBox},
    unb64,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock};
use thiserror::Error;

pub const DEFAULT_WS_OUTBOUND_CAPACITY: usize = 64;
/// Largest WebSocket message a page route accepts. A client that sends
/// more is closed (code 1009) before the bytes are buffered or passed to
/// the room.
pub const DEFAULT_WS_MAX_MESSAGE_BYTES: usize = 1024 * 1024;
pub const DEFAULT_MAX_SSE_CHANNELS: usize = 256;
pub const DEFAULT_SESSION_TTL_SECS: u64 = 86_400;
pub const DEFAULT_QUEUE_LEASE_MS: u64 = 30_000;

/// Request extension attached by `WebHost::serve_tls` to mark TLS connections.
#[derive(Clone, Copy, Debug)]
struct IsTls(bool);

/// Errors returned by `WebHost`.
#[derive(Debug, Error)]
pub enum WebHostError {
    #[error("page compile error: {0}")]
    PageCompile(String),
    #[error("bridge configuration error: {0}")]
    Bridge(String),
    #[error("server boot error: {0}")]
    Boot(String),
    #[error("database error: {0}")]
    Database(String),
    #[error("bind error: {0}")]
    Bind(String),
    #[error("federation error: {0}")]
    Federation(String),
}

/// Transactional mail configuration for waitlist owner notifications.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MailConfig {
    /// Laravel mailer name (`log`, `resend`, `ses`, or custom hook in tests).
    pub mailer: Option<String>,
    /// Owner destination address (`FORM_TO`).
    pub form_to: Option<String>,
    /// Verified sender address (`FORM_FROM`).
    pub form_from: Option<String>,
}

/// Captured email handed to a custom mail hook (for tests or custom providers).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapturedEmail {
    pub to: Vec<String>,
    pub from: String,
    pub reply_to: Vec<String>,
    pub subject: String,
    pub text: String,
    pub html: Option<String>,
    pub attachments: Vec<String>,
}

/// Optional async mail transport hook installed on `WebHostConfig` for tests.
pub type MailHook = Arc<
    dyn Fn(CapturedEmail) -> Pin<Box<dyn Future<Output = Result<(), String>> + Send>> + Send + Sync,
>;

/// Configuration for building a `WebHost`.
#[derive(Clone)]
pub struct WebHostConfig {
    /// Mounted Nina page source (`handle(...)`).
    pub page_source: String,
    /// Additional `use "..."` pages resolved alongside built-in `web-kit`.
    pub extra_includes: BTreeMap<String, String>,
    /// Op budget per HTTP request.
    pub call_budget: u64,
    /// SQLite database path (`":memory:"` for ephemeral/in-memory testing).
    pub sqlite_path: String,
    /// Optional ejected static site directory (`vannevar/dist`, `site/dist`).
    pub assets_dir: Option<PathBuf>,
    /// Secret salt for daily IP-hash rate limiting (missing = fail closed on waitlist).
    pub rate_limit_salt: Option<String>,
    /// Optional transactional mail settings (`FORM_TO`, `FORM_FROM`, mailer).
    pub mail: MailConfig,
    /// Optional custom mail hook (registers a custom Laravel `Transport`).
    pub mail_hook: Option<MailHook>,
    /// Optional `thin` bridge config for writing submissions back into a Nina page.
    pub bridge: Option<BridgeConfig>,
    /// Optional public base URL for absolute `303` redirects if needed (`APP_URL`).
    pub app_url: String,
    /// Optional host identity for Castle Federation (`nina-fed/2-pq`).
    pub federation: Option<FedIdentity>,
    /// Optional read-only external SQLite mounts (`PRAGMA query_only = ON` + authorizer allowlist).
    pub ro_mounts: Vec<RoMountConfig>,
    /// Optional Laravel `APP_KEY` (`base64:...`). Generated automatically when `None`.
    pub app_key: Option<String>,
    /// Optional root directory for scoped per-page blob storage (`laravel::storage`).
    /// When `None`, an isolated ephemeral directory is created and cleaned up on drop.
    pub storage_dir: Option<PathBuf>,
    /// Run background SQLite DB queue worker and cron scheduler tasks (default: `true`).
    pub enable_background_workers: bool,
    /// Explicitly trusted reverse-proxy IPs or CIDRs (e.g. `"127.0.0.1"`, `"10.0.0.0/8"`,
    /// `"fd00::/8"`). Empty by default: forwarded client-IP headers (`cf-connecting-ip`,
    /// `x-forwarded-for`, `x-real-ip`) are ignored unless the immediate peer matches one of these.
    pub trusted_proxies: Vec<String>,
    /// Additional explicitly allowed WebSocket `Origin` values (e.g. `"https://app.example.com"`).
    /// Same-origin upgrades matching the request's `Host` are always allowed.
    pub allowed_ws_origins: Vec<String>,
    /// Per-client bounded outbound WebSocket queue capacity (default: `64`).
    /// Lagging clients whose queue fills are evicted and disconnected cleanly.
    pub ws_outbound_capacity: usize,
    /// Largest inbound WebSocket message (and frame) on a page route
    /// (default: 1 MiB). Larger ones close the sender.
    pub ws_max_message_bytes: usize,
    /// Maximum concurrent live SSE channels retained by `SseHub` (default: `256`).
    pub max_sse_channels: usize,
    /// Server-enforced session cookie lifetime in seconds (default: `86_400` = 24h).
    pub session_ttl_secs: u64,
    /// Queue job visibility/lease duration in milliseconds before a crashed worker's
    /// claimed job becomes eligible for atomic reclaim (default: `30_000` = 30s).
    pub queue_lease_ms: u64,
    /// The account secret that signs admin keycards (`vcap_1...`). With
    /// `None` the generated admin at `/_admin` is off and answers 404.
    pub admin_keycard_secret: Option<String>,
    /// Keycard ids the owner revoked; a chain naming one is refused.
    pub admin_revoked: Vec<String>,
}

impl Default for WebHostConfig {
    fn default() -> Self {
        Self {
            page_source: crate::page_core::VANNEVAR_SITE_MIMAS.to_owned(),
            extra_includes: BTreeMap::new(),
            call_budget: crate::page_core::DEFAULT_CALL_BUDGET,
            sqlite_path: ":memory:".to_owned(),
            assets_dir: None,
            rate_limit_salt: None,
            mail: MailConfig::default(),
            mail_hook: None,
            bridge: None,
            app_url: "http://127.0.0.1".to_owned(),
            federation: None,
            ro_mounts: Vec::new(),
            app_key: None,
            storage_dir: None,
            enable_background_workers: true,
            trusted_proxies: Vec::new(),
            allowed_ws_origins: Vec::new(),
            ws_outbound_capacity: DEFAULT_WS_OUTBOUND_CAPACITY,
            ws_max_message_bytes: DEFAULT_WS_MAX_MESSAGE_BYTES,
            max_sse_channels: DEFAULT_MAX_SSE_CHANNELS,
            session_ttl_secs: DEFAULT_SESSION_TTL_SECS,
            queue_lease_ms: DEFAULT_QUEUE_LEASE_MS,
            admin_keycard_secret: None,
            admin_revoked: Vec::new(),
        }
    }
}

/// One in-process HTTP request for driving `WebHost` without opening a socket.
#[derive(Debug, Clone)]
pub struct LocalRequest {
    pub method: String,
    pub uri: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub remote_ip: Option<String>,
}

impl LocalRequest {
    pub fn get(uri: impl Into<String>) -> Self {
        Self {
            method: "GET".into(),
            uri: uri.into(),
            headers: Vec::new(),
            body: Vec::new(),
            remote_ip: None,
        }
    }

    pub fn post_form(uri: impl Into<String>, fields: &[(&str, &str)]) -> Self {
        let encoded = form_urlencoded_body(fields);
        Self {
            method: "POST".into(),
            uri: uri.into(),
            headers: vec![(
                "content-type".into(),
                "application/x-www-form-urlencoded".into(),
            )],
            body: encoded.into_bytes(),
            remote_ip: None,
        }
    }

    pub fn post_json(uri: impl Into<String>, json_body: impl Into<String>) -> Self {
        Self {
            method: "POST".into(),
            uri: uri.into(),
            headers: vec![("content-type".into(), "application/json".into())],
            body: json_body.into().into_bytes(),
            remote_ip: None,
        }
    }

    pub fn put_json(uri: impl Into<String>, json_body: impl Into<String>) -> Self {
        Self {
            method: "PUT".into(),
            uri: uri.into(),
            headers: vec![("content-type".into(), "application/json".into())],
            body: json_body.into().into_bytes(),
            remote_ip: None,
        }
    }

    pub fn delete(uri: impl Into<String>) -> Self {
        Self {
            method: "DELETE".into(),
            uri: uri.into(),
            headers: Vec::new(),
            body: Vec::new(),
            remote_ip: None,
        }
    }

    pub fn with_cookie(mut self, name: &str, value: &str) -> Self {
        let pair = format!("{name}={value}");
        if let Some((_, existing)) = self
            .headers
            .iter_mut()
            .find(|(k, _)| k.eq_ignore_ascii_case("cookie"))
        {
            existing.push_str("; ");
            existing.push_str(&pair);
        } else {
            self.headers.push(("cookie".into(), pair));
        }
        self
    }

    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }

    pub fn with_body(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = body.into();
        self
    }

    pub fn with_remote_ip(mut self, ip: impl Into<String>) -> Self {
        self.remote_ip = Some(ip.into());
        self
    }
}

/// One in-process HTTP response returned by `WebHost::send`.
#[derive(Debug, Clone)]
pub struct LocalResponse {
    pub status: u16,
    pub headers: BTreeMap<String, String>,
    /// All response headers preserving multi-value headers (e.g. multiple `set-cookie`).
    pub raw_headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl LocalResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }

    pub fn header_values(&self, name: &str) -> Vec<&str> {
        let target = name.to_ascii_lowercase();
        self.raw_headers
            .iter()
            .filter(|(k, _)| k == &target)
            .map(|(_, v)| v.as_str())
            .collect()
    }

    pub fn set_cookies(&self) -> Vec<&str> {
        self.header_values("set-cookie")
    }

    /// Extract the raw value of a cookie named `cookie_name` from `Set-Cookie` headers.
    pub fn cookie_value(&self, cookie_name: &str) -> Option<String> {
        let prefix = format!("{cookie_name}=");
        for sc in self.set_cookies() {
            let first = sc.split(';').next().unwrap_or("").trim();
            if let Some(val) = first.strip_prefix(&prefix) {
                return Some(val.to_owned());
            }
        }
        None
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

/// One Server-Sent Event broadcast on a named channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SseMessage {
    pub event: String,
    pub data: String,
    pub id: String,
}

/// Parsed IPv4 or IPv6 CIDR/address for trusted proxy matching.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrustedProxyNet {
    V4 { network: u32, mask: u32 },
    V6 { network: u128, mask: u128 },
}

impl TrustedProxyNet {
    fn parse(raw: &str) -> Option<Self> {
        let s = raw.trim();
        if s.is_empty() {
            return None;
        }
        if let Some((ip_part, prefix_part)) = s.split_once('/') {
            let ip: IpAddr = ip_part.trim().parse().ok()?;
            let prefix: u32 = prefix_part.trim().parse().ok()?;
            match ip {
                IpAddr::V4(v4) if prefix <= 32 => {
                    let mask = if prefix == 0 {
                        0u32
                    } else {
                        u32::MAX << (32 - prefix)
                    };
                    Some(Self::V4 {
                        network: u32::from(v4) & mask,
                        mask,
                    })
                }
                IpAddr::V6(v6) if prefix <= 128 => {
                    let mask = if prefix == 0 {
                        0u128
                    } else {
                        u128::MAX << (128 - prefix)
                    };
                    Some(Self::V6 {
                        network: u128::from(v6) & mask,
                        mask,
                    })
                }
                _ => None,
            }
        } else {
            let ip: IpAddr = s.parse().ok()?;
            match ip {
                IpAddr::V4(v4) => Some(Self::V4 {
                    network: u32::from(v4),
                    mask: u32::MAX,
                }),
                IpAddr::V6(v6) => Some(Self::V6 {
                    network: u128::from(v6),
                    mask: u128::MAX,
                }),
            }
        }
    }

    fn contains(&self, ip: IpAddr) -> bool {
        let ip = match ip {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(IpAddr::V6(v6)),
            other => other,
        };
        match (*self, ip) {
            (Self::V4 { network, mask }, IpAddr::V4(v4)) => (u32::from(v4) & mask) == network,
            (Self::V6 { network, mask }, IpAddr::V6(v6)) => (u128::from(v6) & mask) == network,
            _ => false,
        }
    }
}

fn parse_trusted_proxies(raw: &[String]) -> Vec<TrustedProxyNet> {
    raw.iter()
        .filter_map(|s| TrustedProxyNet::parse(s))
        .collect()
}

fn is_trusted_proxy(nets: &[TrustedProxyNet], ip: IpAddr) -> bool {
    nets.iter().any(|n| n.contains(ip))
}

/// Live SSE hub metrics for observability and load testing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SseHubStats {
    pub live_channels: usize,
    pub total_subscribers: usize,
    pub max_channels: usize,
    pub rejected_at_cap: u64,
}

struct SseChannelEntry {
    tx: tokio::sync::broadcast::Sender<SseMessage>,
    subscribers: usize,
}

/// RAII subscription guard that retires an SSE channel immediately when the last subscriber drops.
struct SseSubscription {
    hub: SseHub,
    channel: String,
    rx: tokio::sync::broadcast::Receiver<SseMessage>,
}

impl Drop for SseSubscription {
    fn drop(&mut self) {
        self.hub.unsubscribe(&self.channel);
    }
}

/// Named broadcast channel hub powering `laravel::http::sse::EventStream` routes.
///
/// Automatically retires inactive channels when subscriber count reaches zero and
/// enforces a hard cap on maximum concurrent live channels.
#[derive(Clone)]
struct SseHub {
    channels: Arc<RwLock<BTreeMap<String, SseChannelEntry>>>,
    max_channels: usize,
    rejected_at_cap: Arc<std::sync::atomic::AtomicU64>,
}

impl Default for SseHub {
    fn default() -> Self {
        Self::with_max_channels(DEFAULT_MAX_SSE_CHANNELS)
    }
}

impl SseHub {
    fn with_max_channels(max_channels: usize) -> Self {
        Self {
            channels: Arc::new(RwLock::new(BTreeMap::new())),
            max_channels: max_channels.max(1),
            rejected_at_cap: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        }
    }

    fn subscribe(&self, channel: &str) -> Result<SseSubscription, &'static str> {
        let mut guard = self.channels.write().unwrap_or_else(|e| e.into_inner());
        guard.retain(|_, entry| entry.subscribers > 0);
        if let Some(entry) = guard.get_mut(channel) {
            entry.subscribers += 1;
            let rx = entry.tx.subscribe();
            return Ok(SseSubscription {
                hub: self.clone(),
                channel: channel.to_owned(),
                rx,
            });
        }
        if guard.len() >= self.max_channels {
            self.rejected_at_cap
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return Err("SSE channel limit reached");
        }
        let (tx, rx) = tokio::sync::broadcast::channel(128);
        guard.insert(
            channel.to_owned(),
            SseChannelEntry { tx, subscribers: 1 },
        );
        Ok(SseSubscription {
            hub: self.clone(),
            channel: channel.to_owned(),
            rx,
        })
    }

    fn unsubscribe(&self, channel: &str) {
        if let Ok(mut guard) = self.channels.write() {
            let remove = if let Some(entry) = guard.get_mut(channel) {
                entry.subscribers = entry.subscribers.saturating_sub(1);
                entry.subscribers == 0
            } else {
                false
            };
            if remove {
                guard.remove(channel);
            }
        }
    }

    fn publish(&self, channel: &str, event: String, data: String, id: String) -> usize {
        // Never allocate a channel entry when there are zero subscribers.
        let tx_opt = self
            .channels
            .read()
            .ok()
            .and_then(|guard| guard.get(channel).map(|e| e.tx.clone()));
        let Some(tx) = tx_opt else {
            return 0;
        };
        let ev = if event.trim().is_empty() {
            "update".to_owned()
        } else {
            event
        };
        tx.send(SseMessage {
            event: ev,
            data,
            id,
        })
        .unwrap_or(0)
    }

    fn stats(&self) -> SseHubStats {
        let (live_channels, total_subscribers) = self
            .channels
            .read()
            .map(|guard| {
                let live = guard.len();
                let subs = guard.values().map(|e| e.subscribers).sum();
                (live, subs)
            })
            .unwrap_or((0, 0));
        SseHubStats {
            live_channels,
            total_subscribers,
            max_channels: self.max_channels,
            rejected_at_cap: self
                .rejected_at_cap
                .load(std::sync::atomic::Ordering::Relaxed),
        }
    }
}

/// Live WebSocket hub metrics for observability and backpressure verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WsHubStats {
    pub live_connections: usize,
    pub live_rooms: usize,
    pub outbound_capacity: usize,
    pub evicted_slow_consumers: u64,
}

#[derive(Clone)]
struct WsConnHandle {
    room: String,
    tx: tokio::sync::mpsc::Sender<String>,
    evict_tx: tokio::sync::watch::Sender<bool>,
}

/// Room-based WebSocket hub tracking live connections with bounded per-client
/// outbound queues and explicit lagging-subscriber eviction.
#[derive(Clone)]
struct WsHub {
    rooms: Arc<RwLock<BTreeMap<String, BTreeMap<String, WsConnHandle>>>>,
    conns: Arc<RwLock<BTreeMap<String, WsConnHandle>>>,
    next_id: Arc<std::sync::atomic::AtomicU64>,
    outbound_capacity: usize,
    evicted_slow_consumers: Arc<std::sync::atomic::AtomicU64>,
}

impl Default for WsHub {
    fn default() -> Self {
        Self::with_outbound_capacity(DEFAULT_WS_OUTBOUND_CAPACITY)
    }
}

impl WsHub {
    fn with_outbound_capacity(outbound_capacity: usize) -> Self {
        Self {
            rooms: Arc::new(RwLock::new(BTreeMap::new())),
            conns: Arc::new(RwLock::new(BTreeMap::new())),
            next_id: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            outbound_capacity: outbound_capacity.max(1),
            evicted_slow_consumers: Arc::new(std::sync::atomic::AtomicU64::new(0)),
        }
    }

    fn register(
        &self,
        room: &str,
    ) -> (
        String,
        tokio::sync::mpsc::Receiver<String>,
        tokio::sync::watch::Receiver<bool>,
    ) {
        let id_num = self
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        let conn_id = format!("ws-{id_num}");
        let (tx, rx) = tokio::sync::mpsc::channel(self.outbound_capacity);
        let (evict_tx, evict_rx) = tokio::sync::watch::channel(false);
        let handle = WsConnHandle {
            room: room.to_owned(),
            tx,
            evict_tx,
        };
        if let Ok(mut rooms) = self.rooms.write() {
            rooms
                .entry(room.to_owned())
                .or_default()
                .insert(conn_id.clone(), handle.clone());
        }
        if let Ok(mut conns) = self.conns.write() {
            conns.insert(conn_id.clone(), handle);
        }
        (conn_id, rx, evict_rx)
    }

    fn unregister(&self, room: &str, conn_id: &str) {
        if let Ok(mut rooms) = self.rooms.write() {
            if let Some(members) = rooms.get_mut(room) {
                members.remove(conn_id);
                if members.is_empty() {
                    rooms.remove(room);
                }
            }
        }
        if let Ok(mut conns) = self.conns.write() {
            conns.remove(conn_id);
        }
    }

    fn evict_lagging(&self, room: &str, conn_id: &str, evict_tx: &tokio::sync::watch::Sender<bool>) {
        self.unregister(room, conn_id);
        let _ = evict_tx.send(true);
        self.evicted_slow_consumers
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }

    fn broadcast(&self, room: &str, message: &str, exclude_conn_id: Option<&str>) -> usize {
        let targets: Vec<(String, WsConnHandle)> = self
            .rooms
            .read()
            .ok()
            .and_then(|rooms| {
                rooms.get(room).map(|members| {
                    members
                        .iter()
                        .filter(|(cid, _)| exclude_conn_id != Some(cid.as_str()))
                        .map(|(cid, h)| (cid.clone(), h.clone()))
                        .collect()
                })
            })
            .unwrap_or_default();
        let mut sent = 0usize;
        for (cid, handle) in targets {
            match handle.tx.try_send(message.to_owned()) {
                Ok(()) => sent += 1,
                Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                    self.evict_lagging(&handle.room, &cid, &handle.evict_tx);
                }
                Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                    self.unregister(&handle.room, &cid);
                }
            }
        }
        sent
    }

    fn send_to(&self, conn_id: &str, message: &str) -> bool {
        let handle_opt = self
            .conns
            .read()
            .ok()
            .and_then(|conns| conns.get(conn_id).cloned());
        let Some(handle) = handle_opt else {
            return false;
        };
        match handle.tx.try_send(message.to_owned()) {
            Ok(()) => true,
            Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => {
                self.evict_lagging(&handle.room, conn_id, &handle.evict_tx);
                false
            }
            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                self.unregister(&handle.room, conn_id);
                false
            }
        }
    }

    fn stats(&self) -> WsHubStats {
        let live_connections = self.conns.read().map(|g| g.len()).unwrap_or(0);
        let live_rooms = self.rooms.read().map(|g| g.len()).unwrap_or(0);
        WsHubStats {
            live_connections,
            live_rooms,
            outbound_capacity: self.outbound_capacity,
            evicted_slow_consumers: self
                .evicted_slow_consumers
                .load(std::sync::atomic::Ordering::Relaxed),
        }
    }
}

mod vox;

/// Shared state stored in the Laravel service container.
#[derive(Clone)]
struct HostState {
    model_db: Option<crate::model_db::ModelDb>,
    engine: PageEngine,
    page_info: Arc<RwLock<CompiledPageInfo>>,
    assets_dir: Option<PathBuf>,
    rate_limit_salt: Arc<RwLock<Option<String>>>,
    mail_cfg: Arc<RwLock<MailConfig>>,
    bridge: Option<BridgeClient>,
    fed: Arc<RwLock<Option<FedIdentity>>>,
    ro_mounts: Arc<RwLock<BTreeMap<String, RoMountConfig>>>,
    sse_hub: SseHub,
    ws_hub: WsHub,
    ws_max_message_bytes: usize,
    queue_notify: Arc<tokio::sync::Notify>,
    app_ref: Arc<RwLock<Option<Application>>>,
    http: reqwest::Client,
    trusted_proxies: Arc<RwLock<Vec<TrustedProxyNet>>>,
    allowed_ws_origins: Arc<RwLock<Vec<String>>>,
    app_url: String,
    session_ttl_secs: u64,
    queue_lease_ms: u64,
    clip_root: PathBuf,
    admin_secret: Option<String>,
    admin_revoked: std::collections::BTreeSet<String>,
}

/// Durable Laravel Queue job dispatched when a Nina page emits `eff_enqueue(...)`.
#[derive(Debug, Clone, Queueable)]
pub struct NinaEffectJob {
    pub job_kind: String,
    pub key: String,
    pub payload: String,
}

#[laravel::queue::job]
impl NinaEffectJob {
    async fn handle(self) -> laravel::Result<()> {
        let now_ms = unix_ms();
        db::query!(
            "INSERT INTO nina_job_log (job_kind, job_key, payload, ran_at) VALUES ({self.job_kind}, {self.key}, {self.payload}, {now_ms})"
        )
        .insert()
        .await?;
        Ok(())
    }
}

/// Durable Laravel Queue job that delivers one signed `FedEnvelope` to a peer's `/_fed/v1/inbox`.
#[derive(Debug, Clone, Queueable)]
pub struct FedDeliverJob {
    pub envelope_id: String,
    pub target_host: String,
    pub inbox_url: String,
    pub envelope_json: String,
}

#[laravel::queue::job]
impl FedDeliverJob {
    async fn handle(self) -> laravel::Result<()> {
        let now_ms = unix_ms();
        if self.inbox_url.is_empty() {
            // Pull-only / NAT'd peer: no inbound inbox URL. Peer pulls via `/_fed/v1/castles/{slug}/log`.
            db::query!(
                "UPDATE fed_deliveries
                 SET state = 'pull_only', attempts = attempts + 1, updated_at = {now_ms}
                 WHERE envelope_id = {self.envelope_id} AND target_host = {self.target_host}"
            )
            .update()
            .await?;
            return Ok(());
        }

        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .map_err(|e| laravel::Error::msg(format!("fed http client: {e}")))?;

        let outcome = client
            .post(&self.inbox_url)
            .header("content-type", "application/json")
            .body(self.envelope_json)
            .send()
            .await;

        match outcome {
            Ok(resp) if resp.status().is_success() => {
                db::query!(
                    "UPDATE fed_deliveries
                     SET state = 'sent', attempts = attempts + 1, last_error = '', updated_at = {now_ms}
                     WHERE envelope_id = {self.envelope_id} AND target_host = {self.target_host}"
                )
                .update()
                .await?;
            }
            Ok(resp) => {
                let err = format!("HTTP {}", resp.status().as_u16());
                db::query!(
                    "UPDATE fed_deliveries
                     SET state = 'failed', attempts = attempts + 1, last_error = {err}, updated_at = {now_ms}
                     WHERE envelope_id = {self.envelope_id} AND target_host = {self.target_host}"
                )
                .update()
                .await?;
            }
            Err(e) => {
                let err = e.to_string();
                db::query!(
                    "UPDATE fed_deliveries
                     SET state = 'failed', attempts = attempts + 1, last_error = {err}, updated_at = {now_ms}
                     WHERE envelope_id = {self.envelope_id} AND target_host = {self.target_host}"
                )
                .update()
                .await?;
            }
        }
        Ok(())
    }
}

/// Custom Laravel mail transport used when a test or caller installs `MailHook`.
struct HookTransport {
    hook: MailHook,
    recorded: Arc<Mutex<Vec<CapturedEmail>>>,
}

impl Transport for HookTransport {
    async fn send(&self, email: &Email) -> laravel::Result<SentMessage> {
        let captured = CapturedEmail {
            to: email.to().iter().map(|a| a.email().to_owned()).collect(),
            from: email.from().email().to_owned(),
            reply_to: email
                .reply_to()
                .iter()
                .map(|a| a.email().to_owned())
                .collect(),
            subject: email.subject().to_owned(),
            text: email.text().unwrap_or_default().to_owned(),
            html: email.html().map(str::to_owned),
            attachments: email
                .attachments()
                .iter()
                .map(|a| a.file_name().to_owned())
                .collect(),
        };
        if let Ok(mut guard) = self.recorded.lock() {
            guard.push(captured.clone());
        }
        (self.hook)(captured)
            .await
            .map_err(|msg| laravel::Error::msg(msg))?;
        Ok(SentMessage::new("hook-accepted"))
    }
}

/// Running TCP or TLS server handle returned by [`WebHost::serve`] / [`WebHost::serve_tls`].
pub struct BoundServer {
    pub addr: SocketAddr,
    /// When serving TLS, holds the leaf/chain PEM (useful for trusting self-signed certs).
    pub tls_cert_pem: Option<String>,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    task: tokio::task::JoinHandle<()>,
    _workers: Arc<WorkerHandles>,
}

impl BoundServer {
    pub async fn stop(mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if tokio::time::timeout(std::time::Duration::from_secs(2), &mut self.task)
            .await
            .is_err()
        {
            self.task.abort();
            let _ = self.task.await;
        }
    }
}

struct WorkerHandles {
    shutdown: tokio::sync::watch::Sender<bool>,
    tasks: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    ephemeral_storage: Option<PathBuf>,
}

impl Drop for WorkerHandles {
    fn drop(&mut self) {
        let _ = self.shutdown.send(true);
        if let Ok(mut guard) = self.tasks.lock() {
            for handle in guard.drain(..) {
                handle.abort();
            }
        }
        if let Some(dir) = &self.ephemeral_storage {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Embedded Laravel-for-Rust web host serving a live Nina page + static assets.
#[derive(Clone)]
pub struct WebHost {
    app: Application,
    state: HostState,
    captured_mail: Arc<Mutex<Vec<CapturedEmail>>>,
    _workers: Arc<WorkerHandles>,
}

impl WebHost {
    /// Build, boot, and initialize SQLite schema + production background workers for a `WebHost`.
    pub async fn build(cfg: WebHostConfig) -> Result<Self, WebHostError> {
        let engine = PageEngine::start(cfg.page_source, cfg.extra_includes, cfg.call_budget)
            .map_err(WebHostError::PageCompile)?;
        let initial_info = engine.info().await.map_err(WebHostError::PageCompile)?;

        let bridge = match cfg.bridge {
            Some(b) => Some(BridgeClient::new(b).map_err(WebHostError::Bridge)?),
            None => None,
        };

        let http = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .map_err(|e| WebHostError::Boot(format!("http client: {e}")))?;

        let mut ro_mount_map = BTreeMap::new();
        for m in cfg.ro_mounts {
            ro_mount_map.insert(m.name.clone(), m);
        }

        let (storage_root, ephemeral_storage) = match cfg.storage_dir {
            Some(dir) => (dir, None),
            None => {
                static STORAGE_SEQ: std::sync::atomic::AtomicU64 =
                    std::sync::atomic::AtomicU64::new(1);
                let seq = STORAGE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let dir = std::env::temp_dir().join(format!(
                    "nina-webhost-storage-{}-{}-{}",
                    std::process::id(),
                    unix_ms(),
                    seq
                ));
                (dir.clone(), Some(dir))
            }
        };
        std::fs::create_dir_all(&storage_root)
            .map_err(|e| WebHostError::Boot(format!("create storage_dir: {e}")))?;

        let trusted_proxy_nets = parse_trusted_proxies(&cfg.trusted_proxies);
        let app_url_for_state = cfg.app_url.clone();
        let state = HostState {
            model_db: crate::model_db::ModelDb::configured().await.map_err(WebHostError::Boot)?,
            engine,
            page_info: Arc::new(RwLock::new(initial_info.clone())),
            assets_dir: cfg.assets_dir,
            rate_limit_salt: Arc::new(RwLock::new(cfg.rate_limit_salt)),
            mail_cfg: Arc::new(RwLock::new(cfg.mail.clone())),
            bridge,
            fed: Arc::new(RwLock::new(cfg.federation)),
            ro_mounts: Arc::new(RwLock::new(ro_mount_map)),
            sse_hub: SseHub::with_max_channels(cfg.max_sse_channels),
            ws_hub: WsHub::with_outbound_capacity(cfg.ws_outbound_capacity),
            ws_max_message_bytes: cfg.ws_max_message_bytes.max(1),
            queue_notify: Arc::new(tokio::sync::Notify::new()),
            app_ref: Arc::new(RwLock::new(None)),
            http,
            trusted_proxies: Arc::new(RwLock::new(trusted_proxy_nets)),
            allowed_ws_origins: Arc::new(RwLock::new(cfg.allowed_ws_origins)),
            app_url: app_url_for_state,
            session_ttl_secs: cfg.session_ttl_secs.max(1),
            queue_lease_ms: cfg.queue_lease_ms.max(50),
            clip_root: storage_root.join("captures"),
            admin_secret: cfg.admin_keycard_secret.clone().filter(|s| !s.is_empty()),
            admin_revoked: cfg.admin_revoked.iter().cloned().collect(),
        };

        let captured_mail = Arc::new(Mutex::new(Vec::<CapturedEmail>::new()));
        let hook_opt = cfg.mail_hook.clone();
        let recorded_for_transport = Arc::clone(&captured_mail);
        let mailer_name = if hook_opt.is_some() {
            "nina_hook".to_owned()
        } else {
            cfg.mail.mailer.clone().unwrap_or_else(|| "log".to_owned())
        };

        let from_addr = cfg
            .mail
            .form_from
            .clone()
            .unwrap_or_else(|| "noreply@localhost.test".to_owned());

        let state_for_service = state.clone();

        let sqlite_path = cfg.sqlite_path.clone();
        let has_mail_hook = cfg.mail_hook.is_some();
        let app_key = cfg
            .app_key
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| Encrypter::generate_key(Cipher::Aes256Cbc));
        let storage_disk_root = storage_root.clone();

        // Clean production Laravel boot (no `.for_testing(...)`).
        let prod_env = Env::from_iter([
            ("APP_ENV", "production".to_owned()),
            ("APP_NAME", "Nina WebHost".to_owned()),
            ("APP_DEBUG", "false".to_owned()),
            ("APP_BASE_PATH", env!("CARGO_MANIFEST_DIR").to_owned()),
            ("APP_URL", cfg.app_url),
            ("APP_KEY", app_key),
            ("BCRYPT_ROUNDS", "4".to_owned()),
            ("CACHE_STORE", "memory".to_owned()),
            ("DB_CONNECTION", "sqlite".to_owned()),
            ("FILESYSTEM_DISK", "page".to_owned()),
            ("MAIL_MAILER", mailer_name),
            ("MAIL_FROM_ADDRESS", from_addr),
            ("OTEL_SDK_DISABLED", "true".to_owned()),
            ("QUEUE_CONNECTION", "sync".to_owned()),
            ("SESSION_DRIVER", "memory".to_owned()),
        ]);

        let proxies_for_mw = cfg.trusted_proxies.clone();
        let builder = Application::configure()
            .replace_env(prod_env)
            .with_middleware(move |middleware, _| {
                if !proxies_for_mw.is_empty() {
                    let _ = middleware.try_trust_proxies(proxies_for_mw);
                }
            })
            .with_config(move |config, _| {
                let mut conn = if sqlite_path == ":memory:" {
                    let opts = SqliteConnectOptions::new()
                        .in_memory(true)
                        .foreign_keys(true);
                    let mut c = ConnectionConfig::sqlite(opts);
                    c.max_connections = 1;
                    c
                } else {
                    let opts = SqliteConnectOptions::new()
                        .filename(&sqlite_path)
                        .create_if_missing(true)
                        .foreign_keys(true)
                        .busy_timeout(std::time::Duration::from_secs(10));
                    ConnectionConfig::sqlite(opts)
                };
                conn.idle_timeout = None;
                conn.max_lifetime = None;
                config.database.add_connection("sqlite", conn);
                config.database.default = "sqlite".into();
                config
                    .filesystems
                    .add_disk("page", LocalDisk::new(storage_disk_root));
                config.filesystems.default = "page".into();
                if has_mail_hook {
                    config
                        .mail
                        .add_mailer("nina_hook", MailerConfig::custom("nina_hook"));
                }
            })
            .with_services(move |services| {
                services.instance(state_for_service);
                if let Some(hook) = hook_opt {
                    let rec = Arc::clone(&recorded_for_transport);
                    services
                        .mail()
                        .extend("nina_hook", move |_app, _def| {
                            let h = Arc::clone(&hook);
                            let r = Arc::clone(&rec);
                            async move {
                                Ok(HookTransport {
                                    hook: h,
                                    recorded: r,
                                })
                            }
                        });
                }
            })
            .with_routing(|routing, _| {
                routing.health("/up");
                routing.routes(|route| {
                    route.get("/.well-known/nina-federation.json", fed_manifest_handler);
                    route.post("/_fed/v1/castles/join", fed_join_handler);
                    route.post("/_fed/v1/inbox", fed_inbox_handler);
                    route.get("/_fed/v1/castles/{slug}/log", fed_castle_log_handler);
                    route.fallback(dispatch_request);
                });
            });

        let app = builder.create();
        app.boot()
            .await
            .map_err(|e| WebHostError::Boot(e.to_string()))?;
        if let Ok(mut guard) = state.app_ref.write() {
            *guard = Some(app.clone());
        }

        // Initialize operational SQLite tables and apply any page-declared idempotent migrations.
        // Retry transient SQLite lock/acquire contention when multiple hosts boot concurrently
        // against the same shared SQLite file.
        let initial_manifest = initial_info.manifest.clone();
        let init_res: Result<(), String> = app
            .scope(async move || {
                let mut last_err = String::new();
                let mut schema_ok = false;
                for attempt in 0..12 {
                    match init_schema().await {
                        Ok(()) => {
                            schema_ok = true;
                            break;
                        }
                        Err(e) => {
                            last_err = e.to_string();
                            tokio::time::sleep(std::time::Duration::from_millis(
                                15 * (attempt + 1),
                            ))
                            .await;
                        }
                    }
                }
                if !schema_ok {
                    return Err(last_err);
                }
                apply_page_migrations(&initial_manifest).await?;
                Ok(())
            })
            .await;
        init_res.map_err(WebHostError::Database)?;

        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let mut bg_tasks = Vec::new();
        if cfg.enable_background_workers {
            bg_tasks.push(spawn_db_queue_worker(
                app.clone(),
                state.clone(),
                shutdown_rx.clone(),
            ));
            bg_tasks.push(spawn_cron_scheduler(
                app.clone(),
                state.clone(),
                shutdown_rx,
            ));
        }

        Ok(Self {
            app,
            state,
            captured_mail,
            _workers: Arc::new(WorkerHandles {
                shutdown: shutdown_tx,
                tasks: Mutex::new(bg_tasks),
                ephemeral_storage,
            }),
        })
    }

    /// Atomically hot-reload the mounted Nina page source with zero server restart,
    /// applying any newly declared idempotent page migrations automatically.
    pub async fn reload_page(
        &self,
        new_source: impl Into<String>,
        extra_includes: BTreeMap<String, String>,
    ) -> Result<String, WebHostError> {
        let info = self
            .state
            .engine
            .reload(new_source, extra_includes)
            .await
            .map_err(WebHostError::PageCompile)?;
        if let Ok(mut guard) = self.state.page_info.write() {
            *guard = info.clone();
        }
        let manifest = info.manifest.clone();
        let mig_res: Result<(), String> = self
            .app
            .scope(async move || apply_page_migrations(&manifest).await)
            .await;
        mig_res.map_err(WebHostError::Database)?;
        Ok(info.hash)
    }

    /// Return the currently mounted page's parsed declarative manifest.
    pub fn page_manifest(&self) -> PageManifest {
        self.state
            .page_info
            .read()
            .map(|g| g.manifest.clone())
            .unwrap_or_default()
    }

    /// Register or replace a hardened read-only external SQLite mount at runtime.
    pub fn add_ro_mount(&self, mount: RoMountConfig) {
        if let Ok(mut guard) = self.state.ro_mounts.write() {
            guard.insert(mount.name.clone(), mount);
        }
    }

    /// Short hash of the active mounted Nina page.
    pub async fn page_hash(&self) -> Result<String, WebHostError> {
        self.state
            .engine
            .current_hash()
            .await
            .map_err(WebHostError::PageCompile)
    }

    /// Update mail configuration at runtime (useful for late secret setup or tests).
    pub fn set_mail_config(&self, cfg: MailConfig) {
        if let Ok(mut guard) = self.state.mail_cfg.write() {
            *guard = cfg;
        }
    }

    /// Update rate-limit salt at runtime.
    pub fn set_rate_limit_salt(&self, salt: Option<String>) {
        if let Ok(mut guard) = self.state.rate_limit_salt.write() {
            *guard = salt;
        }
    }

    /// Update the advertised public base URL of this host's federation identity
    /// (useful after binding an ephemeral loopback port or attaching a tunnel).
    pub fn set_federation_base_url(&self, base_url: impl Into<String>) {
        if let Ok(mut guard) = self.state.fed.write() {
            if let Some(id) = guard.as_mut() {
                id.base_url = base_url.into();
            }
        }
    }

    /// Return this host's `nina-fed/1` discovery manifest, if federation is enabled.
    pub fn federation_manifest(&self) -> Option<FedManifest> {
        self.state
            .fed
            .read()
            .ok()
            .and_then(|g| g.as_ref().map(FedIdentity::manifest))
    }

    /// Create a new Castle owned by this host (`<this_host>/<slug>`).
    pub async fn create_castle(&self, slug: &str, title: &str) -> Result<String, WebHostError> {
        if !valid_slug(slug) {
            return Err(WebHostError::Federation(format!("invalid castle slug `{slug}`")));
        }
        let id = self.require_fed_identity()?;
        let castle_id = format!("{}/{slug}", id.host);
        let origin_host = id.host.clone();
        let slug_owned = slug.to_owned();
        let title_owned = title.to_owned();
        let manifest = id.manifest();
        let castle_ret = castle_id.clone();

        let res: Result<(), String> = self
            .app
            .scope(async move || {
                let now = unix_ms();
                upsert_peer_in_scope(&manifest, now)
                    .await
                    .map_err(|e| e.to_string())?;
                db::query!(
                    "INSERT INTO fed_castles (castle_id, origin_host, slug, title, created_at)
                     VALUES ({castle_id}, {origin_host}, {slug_owned}, {title_owned}, {now})
                     ON CONFLICT(castle_id) DO UPDATE SET title = excluded.title"
                )
                .insert()
                .await
                .map_err(|e| e.to_string())?;
                db::query!(
                    "INSERT INTO fed_members (castle_id, member_host, role, status, added_at, updated_at)
                     VALUES ({castle_id}, {origin_host}, 'relay', 'active', {now}, {now})
                     ON CONFLICT(castle_id, member_host) DO UPDATE SET status = 'active', updated_at = excluded.updated_at"
                )
                .insert()
                .await
                .map_err(|e| e.to_string())?;
                Ok(())
            })
            .await;
        res.map_err(WebHostError::Federation)?;
        Ok(castle_ret)
    }

    /// Mint a hybrid-PQ-signed, expiring [`CastleInvite`] admitting `member_host`.
    pub fn mint_castle_invite(
        &self,
        slug: &str,
        member_host: &str,
        role: CastleRole,
        ttl_ms: i64,
    ) -> Result<CastleInvite, WebHostError> {
        let id = self.require_fed_identity()?;
        let now = unix_ms();
        CastleInvite::sign(&id, slug, member_host, role, now, now + ttl_ms)
            .map_err(WebHostError::Federation)
    }

    /// Explicitly join a remote Castle using a hybrid-PQ-signed [`CastleInvite`].
    ///
    /// Fetches `{origin_base_url}/.well-known/nina-federation.json`, verifies the
    /// invite against the origin's hybrid Ed25519 + ML-DSA-65 key, posts a signed
    /// [`CastleJoinRequest`] to `{origin_base_url}/_fed/v1/castles/join`, and
    /// persists the Castle + pinned hybrid keys (including X-Wing KEM) in SQLite.
    pub async fn join_castle_from_invite(&self, invite: CastleInvite) -> Result<(), WebHostError> {
        let me = self.require_fed_identity()?;
        if invite.member_host != me.host {
            return Err(WebHostError::Federation(format!(
                "invite targets `{}`, not this host `{}`",
                invite.member_host, me.host
            )));
        }
        let origin_base = invite.origin_base_url.trim_end_matches('/').to_owned();
        if origin_base.is_empty() {
            return Err(WebHostError::Federation(
                "invite origin_base_url is empty".into(),
            ));
        }

        let manifest_url = format!("{origin_base}/.well-known/nina-federation.json");
        let origin_manifest: FedManifest = self
            .state
            .http
            .get(&manifest_url)
            .send()
            .await
            .map_err(|e| WebHostError::Federation(format!("fetch origin manifest: {e}")))?
            .error_for_status()
            .map_err(|e| WebHostError::Federation(format!("origin manifest status: {e}")))?
            .json()
            .await
            .map_err(|e| WebHostError::Federation(format!("parse origin manifest: {e}")))?;

        origin_manifest.validate().map_err(WebHostError::Federation)?;
        if origin_manifest.host != invite.origin_host {
            return Err(WebHostError::Federation(
                "origin manifest host mismatch".into(),
            ));
        }
        invite
            .verify(&origin_manifest.signing_key, unix_ms())
            .map_err(WebHostError::Federation)?;

        let join_req = CastleJoinRequest::sign(&me, invite.clone(), unix_ms());
        let join_url = format!("{origin_base}/_fed/v1/castles/join");
        let resp = self
            .state
            .http
            .post(&join_url)
            .json(&join_req)
            .send()
            .await
            .map_err(|e| WebHostError::Federation(format!("POST join: {e}")))?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(WebHostError::Federation(format!(
                "origin rejected join ({status}): {body}"
            )));
        }

        let slug = invite
            .castle_id
            .split_once('/')
            .map(|(_, s)| s.to_owned())
            .unwrap_or_default();
        let castle_id = invite.castle_id.clone();
        let origin_host = invite.origin_host.clone();
        let my_host = me.host.clone();
        let my_role = invite.role.as_str().to_owned();
        let my_manifest = me.manifest();

        let res: Result<(), String> = self
            .app
            .scope(async move || {
                let now = unix_ms();
                upsert_peer_in_scope(&origin_manifest, now)
                    .await
                    .map_err(|e| e.to_string())?;
                upsert_peer_in_scope(&my_manifest, now)
                    .await
                    .map_err(|e| e.to_string())?;
                db::query!(
                    "INSERT INTO fed_castles (castle_id, origin_host, slug, title, created_at)
                     VALUES ({castle_id}, {origin_host}, {slug}, {slug}, {now})
                     ON CONFLICT(castle_id) DO NOTHING"
                )
                .insert()
                .await
                .map_err(|e| e.to_string())?;
                db::query!(
                    "INSERT INTO fed_members (castle_id, member_host, role, status, added_at, updated_at)
                     VALUES ({castle_id}, {origin_host}, 'relay', 'active', {now}, {now})
                     ON CONFLICT(castle_id, member_host) DO UPDATE SET status = 'active', updated_at = excluded.updated_at"
                )
                .insert()
                .await
                .map_err(|e| e.to_string())?;
                db::query!(
                    "INSERT INTO fed_members (castle_id, member_host, role, status, added_at, updated_at)
                     VALUES ({castle_id}, {my_host}, {my_role}, 'active', {now}, {now})
                     ON CONFLICT(castle_id, member_host) DO UPDATE SET role = excluded.role, status = 'active', updated_at = excluded.updated_at"
                )
                .insert()
                .await
                .map_err(|e| e.to_string())?;
                Ok(())
            })
            .await;
        res.map_err(WebHostError::Federation)
    }

    /// Sign a new hybrid-PQ, hash-chained envelope into `castle_id` and fan it
    /// out to active remote peers through Laravel Queue (`FedDeliverJob`).
    pub async fn publish_to_castle(
        &self,
        castle_id: &str,
        sender_person_id: &str,
        kind: &str,
        payload_json: &str,
    ) -> Result<FedEnvelope, WebHostError> {
        let state = self.state.clone();
        let castle_owned = castle_id.to_owned();
        let person_owned = sender_person_id.to_owned();
        let kind_owned = kind.to_owned();
        let payload_owned = payload_json.to_owned();

        let res = self
            .app
            .scope(async move || {
                publish_envelope_in_scope(
                    &state,
                    &castle_owned,
                    &person_owned,
                    &kind_owned,
                    &payload_owned,
                )
                .await
            })
            .await;
        res.map_err(WebHostError::Federation)
    }

    /// Seal `plaintext` end-to-end with X-Wing (`X25519 + ML-KEM-768`) +
    /// `AES-256-GCM` to every active member Castle's pinned KEM key, then sign
    /// (`Ed25519 + ML-DSA-65`) and publish as `sealed_envelope`. Plaintext never
    /// touches SQLite or the wire.
    pub async fn publish_sealed_to_castle(
        &self,
        castle_id: &str,
        sender_person_id: &str,
        plaintext: &[u8],
    ) -> Result<FedEnvelope, WebHostError> {
        let me = self.require_fed_identity()?;
        let castle_owned = castle_id.to_owned();
        let recipient_rows: Result<Vec<(String, Vec<u8>)>, String> = self
            .app
            .scope(async move || {
                let rows = db::query!(
                    "SELECT m.member_host, p.kem_xwing_b64
                     FROM fed_members m
                     JOIN fed_peers p ON p.host = m.member_host
                     WHERE m.castle_id = {castle_owned} AND m.status = 'active'"
                )
                .select()
                .await
                .map_err(|e| e.to_string())?;
                let mut out = Vec::with_capacity(rows.len());
                for r in rows {
                    let host: String = r.try_get("member_host").unwrap_or_default();
                    let kem_b64: String = r.try_get("kem_xwing_b64").unwrap_or_default();
                    let kem = unb64(&kem_b64)
                        .map_err(|e| format!("bad pinned kem key for {host}: {e}"))?;
                    out.push((host, kem));
                }
                Ok(out)
            })
            .await;
        let recipients = recipient_rows.map_err(WebHostError::Federation)?;
        let rec_refs: Vec<(&str, &[u8])> = recipients
            .iter()
            .map(|(h, k)| (h.as_str(), k.as_slice()))
            .collect();
        let boxed = me
            .seal_payload(castle_id, sender_person_id, plaintext, &rec_refs)
            .map_err(WebHostError::Federation)?;
        let payload_json =
            serde_json::to_string(&boxed).map_err(|e| WebHostError::Federation(e.to_string()))?;
        self.publish_to_castle(castle_id, sender_person_id, "sealed_envelope", &payload_json)
            .await
    }

    /// Decrypt a received `sealed_envelope` (`PqSealedBox`) addressed to this host.
    pub fn open_sealed_envelope(&self, env: &FedEnvelope) -> Result<Vec<u8>, WebHostError> {
        if env.kind != "sealed_envelope" {
            return Err(WebHostError::Federation(format!(
                "expected sealed_envelope, got `{}`",
                env.kind
            )));
        }
        let me = self.require_fed_identity()?;
        let boxed: PqSealedBox = serde_json::from_str(&env.payload_json)
            .map_err(|e| WebHostError::Federation(format!("invalid PqSealedBox JSON: {e}")))?;
        me.open_payload(&env.castle_id, &env.sender_host, &env.sender_person_id, &boxed)
            .map_err(WebHostError::Federation)
    }

    /// Revoke `member_host` from `<this_host>/<slug>` locally and send a signed
    /// `castle_revoke` envelope to active members.
    pub async fn revoke_castle_member(
        &self,
        slug: &str,
        member_host: &str,
    ) -> Result<FedEnvelope, WebHostError> {
        let id = self.require_fed_identity()?;
        let castle_id = format!("{}/{slug}", id.host);
        let payload = serde_json::json!({ "member_host": member_host }).to_string();
        let env = self
            .publish_to_castle(&castle_id, "host_operator", "castle_revoke", &payload)
            .await?;

        let castle_owned = castle_id.clone();
        let member_owned = member_host.to_owned();
        let res: Result<(), String> = self
            .app
            .scope(async move || {
                let now = unix_ms();
                db::query!(
                    "UPDATE fed_members SET status = 'revoked', updated_at = {now}
                     WHERE castle_id = {castle_owned} AND member_host = {member_owned}"
                )
                .update()
                .await
                .map_err(|e| e.to_string())?;
                Ok(())
            })
            .await;
        res.map_err(WebHostError::Federation)?;
        Ok(env)
    }

    /// Pull missing envelopes for `castle_id` from `origin_base_url` using a
    /// hybrid-PQ-signed `X-Nina-Fed-Auth` header (works for NAT'd or tunnel-less nodes).
    pub async fn pull_castle_log(
        &self,
        origin_base_url: &str,
        castle_id: &str,
        after_seq: i64,
    ) -> Result<Vec<FedEnvelope>, WebHostError> {
        let me = self.require_fed_identity()?;
        let (_, slug) = castle_id
            .split_once('/')
            .ok_or_else(|| WebHostError::Federation(format!("invalid castle_id `{castle_id}`")))?;
        let auth = PullAuth::sign(&me, castle_id, after_seq, unix_ms());
        let url = format!(
            "{}/_fed/v1/castles/{slug}/log?after={after_seq}",
            origin_base_url.trim_end_matches('/')
        );
        let resp = self
            .state
            .http
            .get(&url)
            .header("x-nina-fed-auth", auth.to_header_value())
            .send()
            .await
            .map_err(|e| WebHostError::Federation(format!("pull request failed: {e}")))?;
        if !resp.status().is_success() {
            return Err(WebHostError::Federation(format!(
                "pull rejected with HTTP {}",
                resp.status().as_u16()
            )));
        }
        let body: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| WebHostError::Federation(format!("parse pull JSON: {e}")))?;
        let envelopes: Vec<FedEnvelope> = serde_json::from_value(
            body.get("envelopes").cloned().unwrap_or(serde_json::json!([])),
        )
        .map_err(|e| WebHostError::Federation(format!("decode pull envelopes: {e}")))?;
        Ok(envelopes)
    }

    /// Read stored envelopes for `castle_id` with `seq > after_seq` from local SQLite.
    pub async fn castle_log(
        &self,
        castle_id: &str,
        after_seq: i64,
    ) -> Result<Vec<FedEnvelope>, WebHostError> {
        let castle_owned = castle_id.to_owned();
        let res = self
            .app
            .scope(async move || load_castle_log_in_scope(&castle_owned, after_seq).await)
            .await;
        res.map_err(WebHostError::Federation)
    }

    fn require_fed_identity(&self) -> Result<FedIdentity, WebHostError> {
        self.state
            .fed
            .read()
            .ok()
            .and_then(|g| g.clone())
            .ok_or_else(|| WebHostError::Federation("federation identity is not configured".into()))
    }

    /// Emails recorded by the installed custom `MailHook`, if any.
    pub fn captured_mails(&self) -> Vec<CapturedEmail> {
        self.captured_mail
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    /// Send one HTTP request in-process through Laravel's middleware and router.
    pub async fn send(&self, req: LocalRequest) -> LocalResponse {
        let method = Method::from_bytes(req.method.as_bytes()).unwrap_or(Method::GET);
        let mut t = self.app.request(method, &req.uri);
        for (k, v) in req.headers {
            t = t.header(&k, v);
        }
        if let Some(ip_str) = req.remote_ip {
            if let Ok(ip) = ip_str.parse::<IpAddr>() {
                t = t.with_ip(ip);
            }
        }
        if !req.body.is_empty() {
            t = t.body(req.body);
        }
        let resp = t.await;
        let status = resp.status().as_u16();
        let mut headers = BTreeMap::new();
        let mut raw_headers = Vec::new();
        for (k, v) in resp.headers() {
            if let Ok(vs) = v.to_str() {
                let lower = k.as_str().to_ascii_lowercase();
                headers.insert(lower.clone(), vs.to_owned());
                raw_headers.push((lower, vs.to_owned()));
            }
        }
        let body = resp.text().into_bytes();
        LocalResponse {
            status,
            headers,
            raw_headers,
            body,
        }
    }

    /// Bind a real TCP socket and serve this `WebHost` via Axum/Tokio.
    pub async fn serve(self, addr: SocketAddr) -> Result<BoundServer, WebHostError> {
        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .map_err(|e| WebHostError::Bind(e.to_string()))?;
        let actual = listener
            .local_addr()
            .map_err(|e| WebHostError::Bind(e.to_string()))?;
        let router = vox::mount(self.app.into_router(), self.state);
        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            let _ = laravel::axum::serve(
                listener,
                router.into_make_service_with_connect_info::<SocketAddr>(),
            )
            .with_graceful_shutdown(async {
                let _ = rx.await;
            })
            .await;
        });
        Ok(BoundServer {
            addr: actual,
            tls_cert_pem: None,
            shutdown: Some(tx),
            task,
            _workers: Arc::clone(&self._workers),
        })
    }

    /// Bind a real TLS socket (`--tls self-signed` or PEM cert/key) and serve
    /// HTTPS + SSE + WSS over `tokio-rustls`.
    pub async fn serve_tls(
        self,
        addr: SocketAddr,
        tls: TlsConfig,
    ) -> Result<BoundServer, WebHostError> {
        let built = BuiltTls::build(&tls).map_err(WebHostError::Bind)?;
        let acceptor = built.acceptor;
        let cert_pem = built.cert_pem;

        let listener = tokio::net::TcpListener::bind(addr)
            .await
            .map_err(|e| WebHostError::Bind(e.to_string()))?;
        let actual = listener
            .local_addr()
            .map_err(|e| WebHostError::Bind(e.to_string()))?;

        let router = vox::mount(self.app.into_router(), self.state);
        let (tx, mut rx) = tokio::sync::oneshot::channel::<()>();

        let task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = &mut rx => break,
                    accepted = listener.accept() => {
                        let Ok((stream, peer_addr)) = accepted else {
                            continue;
                        };
                        let acceptor = acceptor.clone();
                        let router = router.clone();
                        tokio::spawn(async move {
                            let Ok(tls_stream) = acceptor.accept(stream).await else {
                                return;
                            };
                            let io = TokioIo::new(tls_stream);
                            let service = hyper::service::service_fn(
                                move |mut req: hyper::Request<hyper::body::Incoming>| {
                                    let mut r = router.clone();
                                    req.extensions_mut()
                                        .insert(axum::extract::ConnectInfo(peer_addr));
                                    req.extensions_mut().insert(IsTls(true));
                                    async move {
                                        let axum_req = req.map(axum::body::Body::new);
                                        tower::ServiceExt::oneshot(&mut r, axum_req).await
                                    }
                                },
                            );
                            let _ = hyper::server::conn::http1::Builder::new()
                                .serve_connection(io, service)
                                .with_upgrades()
                                .await;
                        });
                    }
                }
            }
        });

        Ok(BoundServer {
            addr: actual,
            tls_cert_pem: Some(cert_pem),
            shutdown: Some(tx),
            task,
            _workers: Arc::clone(&self._workers),
        })
    }

    /// Push a durable async job directly onto the SQLite DB queue (`nina_jobs`).
    pub async fn enqueue_job(
        &self,
        queue: &str,
        job_kind: &str,
        key: &str,
        payload: &str,
        max_attempts: i64,
    ) -> Result<i64, WebHostError> {
        let q = queue.to_owned();
        let k = job_kind.to_owned();
        let jk = key.to_owned();
        let p = payload.to_owned();
        let notify = Arc::clone(&self.state.queue_notify);
        let res: Result<i64, String> = self
            .app
            .scope(async move || {
                let id = push_db_job_in_scope(&q, &k, &jk, &p, max_attempts).await?;
                notify.notify_one();
                Ok(id)
            })
            .await;
        res.map_err(WebHostError::Database)
    }

    /// Manually process at most one pending job from the SQLite DB queue (`nina_jobs`).
    pub async fn process_one_queued_job(&self) -> Result<bool, WebHostError> {
        let state = self.state.clone();
        let res = self
            .app
            .scope(async move || process_one_queued_job_in_scope(&state).await)
            .await;
        res.map_err(WebHostError::Database)
    }

    /// Manually trigger a named scheduled cron task from `manifest.schedules`.
    pub async fn run_scheduled_task(&self, task_name: &str) -> Result<(), WebHostError> {
        let sched = self
            .page_manifest()
            .schedules
            .into_iter()
            .find(|s| s.name == task_name)
            .ok_or_else(|| {
                WebHostError::Boot(format!("unknown scheduled task `{task_name}`"))
            })?;
        let state = self.state.clone();
        let res = self
            .app
            .scope(async move || {
                run_cron_task_in_scope(&state, &sched.name, &sched.handler, &sched.cron).await
            })
            .await;
        res.map_err(WebHostError::Database)
    }

    /// Publish one Server-Sent Event to all active subscribers on `channel`.
    pub fn publish_sse(
        &self,
        channel: &str,
        event: impl Into<String>,
        data: impl Into<String>,
        id: impl Into<String>,
    ) -> usize {
        self.state
            .sse_hub
            .publish(channel, event.into(), data.into(), id.into())
    }

    /// Broadcast a text message to every active WebSocket connection in `room`.
    pub fn broadcast_ws(&self, room: &str, message: &str, exclude_conn_id: Option<&str>) -> usize {
        self.state.ws_hub.broadcast(room, message, exclude_conn_id)
    }

    /// Send a direct text message to one WebSocket connection by `conn_id`.
    pub fn send_ws(&self, conn_id: &str, message: &str) -> bool {
        self.state.ws_hub.send_to(conn_id, message)
    }

    /// Snapshot live SSE channel & subscriber counts.
    pub fn sse_stats(&self) -> SseHubStats {
        self.state.sse_hub.stats()
    }

    /// Snapshot live WebSocket connection & slow-consumer eviction counts.
    pub fn ws_stats(&self) -> WsHubStats {
        self.state.ws_hub.stats()
    }

    /// Update trusted reverse-proxy CIDRs/IPs at runtime.
    pub fn set_trusted_proxies(&self, cidrs: Vec<String>) {
        if let Ok(mut guard) = self.state.trusted_proxies.write() {
            *guard = parse_trusted_proxies(&cidrs);
        }
    }

    /// Run a raw SQLite statement inside the application's database scope.
    pub async fn sql_exec(&self, sql: &'static str) -> Result<(), WebHostError> {
        let res: Result<(), String> = self
            .app
            .scope(async move || {
                let conn = db::default_connection().map_err(|e| e.to_string())?;
                conn.query(sql)
                    .statement()
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(())
            })
            .await;
        res.map_err(WebHostError::Database)
    }

    /// Read a single integer scalar (e.g. `SELECT count(*) AS n FROM ...`).
    pub async fn sql_scalar_i64(&self, sql: &'static str) -> Result<Option<i64>, WebHostError> {
        let res: Result<Option<i64>, String> = self
            .app
            .scope(async move || {
                let conn = db::default_connection().map_err(|e| e.to_string())?;
                let row = conn
                    .query(sql)
                    .select_one()
                    .await
                    .map_err(|e| e.to_string())?;
                match row {
                    Some(r) => r.try_get::<i64>(0).map(Some).map_err(|e| e.to_string()),
                    None => Ok(None),
                }
            })
            .await;
        res.map_err(WebHostError::Database)
    }

    /// Read a single text scalar from SQLite.
    pub async fn sql_scalar_str(&self, sql: &'static str) -> Result<Option<String>, WebHostError> {
        let res: Result<Option<String>, String> = self
            .app
            .scope(async move || {
                let conn = db::default_connection().map_err(|e| e.to_string())?;
                let row = conn
                    .query(sql)
                    .select_one()
                    .await
                    .map_err(|e| e.to_string())?;
                match row {
                    Some(r) => r
                        .try_get::<String>(0)
                        .map(Some)
                        .map_err(|e| e.to_string()),
                    None => Ok(None),
                }
            })
            .await;
        res.map_err(WebHostError::Database)
    }
}

async fn init_schema() -> laravel::Result<()> {
    let conn = db::default_connection()?;
    conn.query("PRAGMA foreign_keys = ON").statement().await?;
    conn.query(
        "CREATE TABLE IF NOT EXISTS waitlist (
            email TEXT PRIMARY KEY,
            created_at INTEGER NOT NULL,
            source TEXT NOT NULL DEFAULT '',
            persona TEXT NOT NULL DEFAULT '',
            wants TEXT NOT NULL DEFAULT ''
        )",
    )
    .statement()
    .await?;
    conn.query(
        "CREATE TABLE IF NOT EXISTS hits (
            who TEXT NOT NULL,
            day TEXT NOT NULL
        )",
    )
    .statement()
    .await?;
    conn.query("CREATE INDEX IF NOT EXISTS hits_who ON hits (who)")
        .statement()
        .await?;
    conn.query("CREATE INDEX IF NOT EXISTS hits_day ON hits (day)")
        .statement()
        .await?;
    conn.query(
        "CREATE TABLE IF NOT EXISTS waitlist_notifications (
            email TEXT PRIMARY KEY REFERENCES waitlist(email) ON DELETE CASCADE,
            state TEXT NOT NULL CHECK (state IN ('queued', 'sending', 'sent', 'failed')),
            updated_at INTEGER NOT NULL
        )",
    )
    .statement()
    .await?;
    conn.query(
        "CREATE TABLE IF NOT EXISTS nina_kv (
            k TEXT PRIMARY KEY,
            v TEXT NOT NULL,
            updated_at INTEGER NOT NULL
        )",
    )
    .statement()
    .await?;
    conn.query(
        "CREATE TABLE IF NOT EXISTS nina_job_log (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            job_kind TEXT NOT NULL,
            job_key TEXT NOT NULL,
            payload TEXT NOT NULL,
            ran_at INTEGER NOT NULL
        )",
    )
    .statement()
    .await?;
    conn.query(
        "CREATE TABLE IF NOT EXISTS nina_jobs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            queue TEXT NOT NULL DEFAULT 'default',
            job_kind TEXT NOT NULL,
            job_key TEXT NOT NULL DEFAULT '',
            payload TEXT NOT NULL DEFAULT '',
            status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'running', 'done', 'failed')),
            attempts INTEGER NOT NULL DEFAULT 0,
            max_attempts INTEGER NOT NULL DEFAULT 3,
            available_at INTEGER NOT NULL,
            reserved_at INTEGER,
            lease_token TEXT NOT NULL DEFAULT '',
            lease_expires_at INTEGER,
            last_error TEXT NOT NULL DEFAULT '',
            created_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL
        )",
    )
    .statement()
    .await?;
    // Upgrade existing SQLite databases created before lease columns existed.
    let job_cols = conn.query("PRAGMA table_info(nina_jobs)").select().await?;
    let mut has_lease_token = false;
    let mut has_lease_expires = false;
    for r in &job_cols {
        let name: String = r.try_get("name").unwrap_or_default();
        if name == "lease_token" {
            has_lease_token = true;
        } else if name == "lease_expires_at" {
            has_lease_expires = true;
        }
    }
    if !has_lease_token {
        conn.query("ALTER TABLE nina_jobs ADD COLUMN lease_token TEXT NOT NULL DEFAULT ''")
            .statement()
            .await?;
    }
    if !has_lease_expires {
        conn.query("ALTER TABLE nina_jobs ADD COLUMN lease_expires_at INTEGER")
            .statement()
            .await?;
    }
    conn.query(
        "CREATE INDEX IF NOT EXISTS nina_jobs_ready ON nina_jobs (status, available_at, id)",
    )
    .statement()
    .await?;
    conn.query(
        "CREATE INDEX IF NOT EXISTS nina_jobs_lease ON nina_jobs (status, lease_expires_at, id)",
    )
    .statement()
    .await?;
    conn.query(
        "CREATE TABLE IF NOT EXISTS nina_failed_jobs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            original_job_id INTEGER NOT NULL,
            queue TEXT NOT NULL,
            job_kind TEXT NOT NULL,
            job_key TEXT NOT NULL,
            payload TEXT NOT NULL,
            attempts INTEGER NOT NULL,
            error TEXT NOT NULL,
            failed_at INTEGER NOT NULL
        )",
    )
    .statement()
    .await?;
    conn.query(
        "CREATE TABLE IF NOT EXISTS nina_cron_runs (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            task_name TEXT NOT NULL,
            handler TEXT NOT NULL,
            status TEXT NOT NULL,
            output TEXT NOT NULL DEFAULT '',
            error TEXT NOT NULL DEFAULT '',
            ran_at INTEGER NOT NULL,
            duration_ms INTEGER NOT NULL DEFAULT 0
        )",
    )
    .statement()
    .await?;
    conn.query(
        "CREATE TABLE IF NOT EXISTS fed_peers (
            host TEXT PRIMARY KEY,
            display_name TEXT NOT NULL,
            base_url TEXT NOT NULL,
            inbox_url TEXT NOT NULL,
            signing_key_ed25519_b64 TEXT NOT NULL,
            signing_key_ml_dsa_65_b64 TEXT NOT NULL,
            kem_xwing_b64 TEXT NOT NULL,
            keeper_endpoint TEXT NOT NULL DEFAULT '',
            updated_at INTEGER NOT NULL
        )",
    )
    .statement()
    .await?;
    conn.query(
        "CREATE TABLE IF NOT EXISTS fed_castles (
            castle_id TEXT PRIMARY KEY,
            origin_host TEXT NOT NULL,
            slug TEXT NOT NULL,
            title TEXT NOT NULL,
            created_at INTEGER NOT NULL
        )",
    )
    .statement()
    .await?;
    conn.query(
        "CREATE TABLE IF NOT EXISTS fed_members (
            castle_id TEXT NOT NULL,
            member_host TEXT NOT NULL,
            role TEXT NOT NULL CHECK (role IN ('read', 'write', 'relay')),
            status TEXT NOT NULL CHECK (status IN ('active', 'revoked')),
            added_at INTEGER NOT NULL,
            updated_at INTEGER NOT NULL,
            PRIMARY KEY (castle_id, member_host)
        )",
    )
    .statement()
    .await?;
    conn.query(
        "CREATE TABLE IF NOT EXISTS fed_envelopes (
            envelope_id TEXT PRIMARY KEY,
            castle_id TEXT NOT NULL,
            seq INTEGER NOT NULL,
            prev_hash TEXT NOT NULL,
            content_hash TEXT NOT NULL,
            sender_host TEXT NOT NULL,
            sender_person_id TEXT NOT NULL,
            kind TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            sent_at INTEGER NOT NULL,
            signature_json TEXT NOT NULL,
            received_at INTEGER NOT NULL
        )",
    )
    .statement()
    .await?;
    conn.query(
        "CREATE INDEX IF NOT EXISTS fed_envelopes_castle_seq ON fed_envelopes (castle_id, seq)",
    )
    .statement()
    .await?;
    conn.query(
        "CREATE TABLE IF NOT EXISTS nina_migrations (
            version TEXT PRIMARY KEY,
            checksum TEXT NOT NULL,
            applied_at INTEGER NOT NULL
        )",
    )
    .statement()
    .await?;
    conn.query(
        "CREATE TABLE IF NOT EXISTS nina_migration_lock (
            id INTEGER PRIMARY KEY CHECK (id = 1),
            locked_at INTEGER NOT NULL
        )",
    )
    .statement()
    .await?;
    conn.query(
        "CREATE TABLE IF NOT EXISTS nina_revoked_sessions (
            session_id TEXT PRIMARY KEY,
            revoked_at INTEGER NOT NULL,
            expires_at INTEGER NOT NULL
        )",
    )
    .statement()
    .await?;
    conn.query(
        "CREATE INDEX IF NOT EXISTS nina_revoked_sessions_exp ON nina_revoked_sessions (expires_at)",
    )
    .statement()
    .await?;
    conn.query(
        "CREATE TABLE IF NOT EXISTS fed_deliveries (
            envelope_id TEXT NOT NULL,
            target_host TEXT NOT NULL,
            state TEXT NOT NULL CHECK (state IN ('queued', 'sent', 'pull_only', 'failed')),
            attempts INTEGER NOT NULL DEFAULT 0,
            last_error TEXT NOT NULL DEFAULT '',
            updated_at INTEGER NOT NULL,
            PRIMARY KEY (envelope_id, target_host)
        )",
    )
    .statement()
    .await?;
    Ok(())
}

/// Apply all page-declared SQL DDL migrations atomically inside a write-locked
/// transaction per migration, verifying stored checksums on startup.
async fn apply_page_migrations(manifest: &PageManifest) -> Result<(), String> {
    if manifest.migrations.is_empty() {
        return Ok(());
    }
    let conn = db::default_connection_for::<Sqlite>().map_err(|e| e.to_string())?;
    for mig in &manifest.migrations {
        let ver = mig.version.trim().to_owned();
        if ver.is_empty() {
            return Err("page migration has empty version".into());
        }
        let expected_checksum = blake3::hash(mig.sql.as_bytes()).to_hex().to_string();
        let stmts = split_sql_statements(&mig.sql);

        conn.transaction_with_attempts(10, async move |tx| {
            let now = unix_ms();
            // Perform a write first so SQLite acquires the RESERVED/IMMEDIATE write
            // lock immediately (preventing read-then-upgrade races across startups).
            tx.query(
                "INSERT INTO nina_migration_lock (id, locked_at) VALUES (1, ?)
                 ON CONFLICT(id) DO UPDATE SET locked_at = excluded.locked_at",
            )
            .bind(now)
            .statement()
            .await?;

            let existing = tx
                .query("SELECT checksum FROM nina_migrations WHERE version = ?")
                .bind(ver.clone())
                .select_one()
                .await?;
            if let Some(row) = existing {
                let stored_checksum: String = row.try_get("checksum").unwrap_or_default();
                if stored_checksum != expected_checksum {
                    return Err(laravel::Error::msg(format!(
                        "migration `{ver}` checksum mismatch: stored `{stored_checksum}`, expected `{expected_checksum}`"
                    )));
                }
                return Ok(());
            }

            for stmt in &stmts {
                tx.query(AssertSqlSafe(stmt.clone()))
                    .statement()
                    .await
                    .map_err(|e| laravel::Error::msg(format!("migration `{ver}` failed: {e}")))?;
            }

            tx.query(
                "INSERT INTO nina_migrations (version, checksum, applied_at) VALUES (?, ?, ?)",
            )
            .bind(ver.clone())
            .bind(expected_checksum.clone())
            .bind(now)
            .statement()
            .await
            .map_err(|e| laravel::Error::msg(format!("record migration `{ver}`: {e}")))?;

            Ok(())
        })
        .await
        .map_err(|e| e.to_string())?;
    }
    Ok(())
}

const SESSION_COOKIE_NAME: &str = "nina_session";
const SIGNED_COOKIE_PREFIX: &str = "signed:";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SessionState {
    #[serde(default)]
    session_id: String,
    #[serde(default)]
    user_id: String,
    #[serde(default)]
    role: String,
    #[serde(default)]
    csrf_token: String,
    #[serde(default)]
    issued_at_ms: i64,
    #[serde(default)]
    expires_at_ms: i64,
    #[serde(default)]
    data: BTreeMap<String, String>,
}

fn generate_random_hex_16() -> String {
    let key = Encrypter::generate_key(Cipher::Aes256Cbc);
    let h = blake3::hash(key.as_bytes());
    let mut out = String::with_capacity(32);
    for b in &h.as_bytes()[..16] {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn generate_csrf_token() -> String {
    generate_random_hex_16()
}

fn new_session_state(ttl_secs: u64) -> SessionState {
    let now = unix_ms();
    let ttl_ms = (ttl_secs.max(1) as i64).saturating_mul(1000);
    SessionState {
        session_id: generate_random_hex_16(),
        user_id: String::new(),
        role: String::new(),
        csrf_token: generate_csrf_token(),
        issued_at_ms: now,
        expires_at_ms: now.saturating_add(ttl_ms),
        data: BTreeMap::new(),
    }
}

async fn is_session_revoked(session_id: &str) -> bool {
    if session_id.trim().is_empty() {
        return true;
    }
    let sid = session_id.to_owned();
    match db::query!("SELECT session_id FROM nina_revoked_sessions WHERE session_id = {sid}")
        .select_one()
        .await
    {
        Ok(Some(_)) => true,
        Ok(None) => false,
        Err(e) => {
            tracing::error!(error = %e, "session revocation lookup failed; failing closed");
            true
        }
    }
}

async fn revoke_session_id(session_id: &str, expires_at_ms: i64) {
    if session_id.trim().is_empty() {
        return;
    }
    let sid = session_id.to_owned();
    let now = unix_ms();
    let exp = expires_at_ms.max(now + 60_000);
    if let Err(e) = db::query!(
        "INSERT INTO nina_revoked_sessions (session_id, revoked_at, expires_at)
         VALUES ({sid}, {now}, {exp})
         ON CONFLICT(session_id) DO UPDATE SET revoked_at = excluded.revoked_at"
    )
    .insert()
    .await
    {
        tracing::error!(error = %e, "failed to record revoked session");
    }
}

fn build_session_cookie_header(session: &SessionState, ttl_secs: u64, is_https: bool) -> Option<String> {
    let encrypted = crypt::encrypt(session).ok()?;
    let secure_part = if is_https { "; Secure" } else { "" };
    Some(format!(
        "{SESSION_COOKIE_NAME}={}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{}",
        pct_encode(&encrypted),
        ttl_secs.max(1),
        secure_part,
    ))
}

fn is_request_https(state: &HostState, peer_ip: IpAddr, request: &Request) -> bool {
    if request.extension::<IsTls>().is_some_and(|t| t.0) {
        return true;
    }
    if state
        .app_url
        .trim()
        .to_ascii_lowercase()
        .starts_with("https://")
    {
        return true;
    }
    let trusted = state
        .trusted_proxies
        .read()
        .map(|g| is_trusted_proxy(&g, peer_ip))
        .unwrap_or(false);
    if trusted {
        if let Some(proto) = request.header("x-forwarded-proto") {
            if proto.trim().eq_ignore_ascii_case("https") {
                return true;
            }
        }
    }
    false
}

/// Resolve client IP for rate limiting: use peer `SocketAddr` by default, and
/// ONLY honor forwarded client-IP headers when the immediate peer matches `trusted_proxies`.
fn resolve_client_ip(state: &HostState, peer_ip: IpAddr, request: &Request) -> String {
    let trusted_nets = state
        .trusted_proxies
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();
    if is_trusted_proxy(&trusted_nets, peer_ip) {
        if let Some(ip) = request
            .header("cf-connecting-ip")
            .and_then(|s| s.trim().parse::<IpAddr>().ok())
        {
            return ip.to_string();
        }
        if let Some(ip) = request
            .header("x-real-ip")
            .and_then(|s| s.trim().parse::<IpAddr>().ok())
        {
            return ip.to_string();
        }
        if let Some(xff) = request.header("x-forwarded-for") {
            let parsed: Vec<IpAddr> = xff
                .split(',')
                .filter_map(|part| part.trim().parse::<IpAddr>().ok())
                .collect();
            for ip in parsed.iter().rev() {
                if !is_trusted_proxy(&trusted_nets, *ip) {
                    return ip.to_string();
                }
            }
            if let Some(first) = parsed.first() {
                return first.to_string();
            }
        }
    }
    peer_ip.to_string()
}

fn normalize_origin(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("null") {
        return None;
    }
    let (scheme, rest) = s.split_once("://")?;
    let scheme_l = scheme.to_ascii_lowercase();
    if scheme_l != "http" && scheme_l != "https" {
        return None;
    }
    // Origin must not contain path, query, fragment, or userinfo.
    if rest.is_empty()
        || rest.contains('/')
        || rest.contains('?')
        || rest.contains('#')
        || rest.contains('@')
    {
        return None;
    }
    let host_port = rest.to_ascii_lowercase();
    // Strip default ports for canonical comparison.
    let canonical_hp = match (scheme_l.as_str(), host_port.strip_suffix(":80"), host_port.strip_suffix(":443")) {
        ("http", Some(h), _) => h.to_owned(),
        ("https", _, Some(h)) => h.to_owned(),
        _ => host_port,
    };
    Some(format!("{scheme_l}://{canonical_hp}"))
}

/// Validate `Origin` / `Sec-Fetch-Site` on WebSocket upgrade handshakes so untrusted
/// cross-origin or same-site browser pages cannot hijack session-authenticated sockets.
fn validate_ws_origin(state: &HostState, request: &Request, is_https: bool) -> Option<Response> {
    let mut allowed: Vec<String> = Vec::new();
    if let Some(host_hdr) = request.header("host").map(str::trim).filter(|s| !s.is_empty()) {
        let scheme = if is_https { "https" } else { "http" };
        if let Some(norm) = normalize_origin(&format!("{scheme}://{host_hdr}")) {
            allowed.push(norm);
        }
    }
    if let Ok(extra) = state.allowed_ws_origins.read() {
        for o in extra.iter() {
            if let Some(norm) = normalize_origin(o) {
                if !allowed.contains(&norm) {
                    allowed.push(norm);
                }
            }
        }
    }

    let origin_hdr = request
        .header("origin")
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let raw_cookies = parse_cookie_header(request.header("cookie").unwrap_or_default());
    let carries_session_cookie = raw_cookies.contains_key(SESSION_COOKIE_NAME);

    let mut explicitly_allowed_origin = false;
    if let Some(origin) = origin_hdr {
        let ok = normalize_origin(origin).is_some_and(|norm| allowed.contains(&norm));
        if !ok {
            return Some(
                Response::new(r#"{"error":"Cross-origin WebSocket upgrade forbidden"}"#)
                    .with_status(StatusCode::FORBIDDEN)
                    .with_header("content-type", "application/json; charset=utf-8"),
            );
        }
        explicitly_allowed_origin = true;
    } else if carries_session_cookie {
        // Browser upgrades carrying session cookies must present a matching Origin header.
        return Some(
            Response::new(r#"{"error":"Missing Origin header on cookie-authenticated WebSocket upgrade"}"#)
                .with_status(StatusCode::FORBIDDEN)
                .with_header("content-type", "application/json; charset=utf-8"),
        );
    }

    if let Some(sfs) = request.header("sec-fetch-site") {
        let s = sfs.trim().to_ascii_lowercase();
        if s != "same-origin" && s != "none" && !explicitly_allowed_origin {
            return Some(
                Response::new(r#"{"error":"Untrusted Sec-Fetch-Site on WebSocket upgrade"}"#)
                    .with_status(StatusCode::FORBIDDEN)
                    .with_header("content-type", "application/json; charset=utf-8"),
            );
        }
    }

    None
}

fn parse_cookie_header(header_val: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for part in header_val.split(';') {
        let trimmed = part.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            if !key.is_empty() {
                map.insert(key.to_owned(), v.trim().to_owned());
            }
        }
    }
    map
}

async fn load_session_and_cookies(
    state: &HostState,
    request: &Request,
) -> (SessionState, bool, BTreeMap<String, String>) {
    let raw_cookie_hdr = request.header("cookie").unwrap_or_default();
    let raw_cookies = parse_cookie_header(raw_cookie_hdr);
    let mut is_new_session = true;
    let mut session = new_session_state(state.session_ttl_secs);
    let now = unix_ms();

    if let Some(enc) = raw_cookies.get(SESSION_COOKIE_NAME) {
        if let Ok(mut decoded) = crypt::decrypt::<SessionState>(&pct_decode(enc)) {
            let not_expired = decoded.expires_at_ms > now;
            let not_revoked = !decoded.session_id.is_empty()
                && !is_session_revoked(&decoded.session_id).await;
            if not_expired && not_revoked {
                if decoded.csrf_token.is_empty() {
                    decoded.csrf_token = generate_csrf_token();
                }
                session = decoded;
                is_new_session = false;
            }
        }
    }

    let mut page_cookies = BTreeMap::new();
    for (k, v) in raw_cookies {
        if k == SESSION_COOKIE_NAME {
            continue;
        }
        let decoded_v = pct_decode(&v);
        if let Some(cipher) = decoded_v.strip_prefix(SIGNED_COOKIE_PREFIX) {
            if let Ok(plain) = crypt::decrypt_string(cipher) {
                page_cookies.insert(k, plain);
            }
            // Tampered signed cookies are silently dropped before reaching Mimas.
        } else {
            page_cookies.insert(k, decoded_v);
        }
    }

    (session, is_new_session, page_cookies)
}

fn constant_time_str_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

struct MaybeWs(Option<WebSocketUpgrade>);

impl axum::extract::FromRequestParts<()> for MaybeWs {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &(),
    ) -> Result<Self, Self::Rejection> {
        let upgrade = WebSocketUpgrade::from_request_parts(parts, state).await.ok();
        Ok(Self(upgrade))
    }
}

/// Core Axum/Laravel fallback handler: invokes the mounted Nina page via `hostcall`,
/// handles declarative SSE/WS routes, enforces routing + middleware, runs the
/// bidirectional host trampoline, executes returned typed effects, or falls through
/// to static assets.
async fn dispatch_request(MaybeWs(ws_upgrade): MaybeWs, request: Request) -> Response {
    let state = match laravel::resolve::<HostState>().await {
        Ok(s) => s,
        Err(e) => {
            tracing::error!(error = %e, "missing HostState in Laravel container");
            return Response::new("Internal error.\n").with_status(StatusCode::INTERNAL_SERVER_ERROR);
        }
    };

    let method = request.method().as_str().to_owned();
    let path = request.path().to_owned();
    let query = request.uri().query().unwrap_or_default().to_owned();
    let content_type = request
        .header("content-type")
        .unwrap_or_default()
        .to_owned();

    // Extract client IP only inside the Rust host (never passed to Mimas).
    // Uses peer SocketAddr by default; honors forwarded IP headers ONLY from trusted_proxies.
    let raw_peer_ip = request
        .extension::<axum::extract::ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0.ip().to_canonical())
        .unwrap_or_else(|| request.ip());
    let client_ip = resolve_client_ip(&state, raw_peer_ip, &request);
    let is_https = is_request_https(&state, raw_peer_ip, &request);

    if path == "/api/clip" || path.starts_with("/api/clip/") {
        return clip::receive(&state, &request, &client_ip).await;
    }
    if path == "/_admin" || path.starts_with("/_admin/") {
        return dispatch_admin_request(&state, &request, &method, &path, &query, &client_ip).await;
    }

    let page_info = state
        .page_info
        .read()
        .map(|g| g.clone())
        .unwrap_or_else(|_| CompiledPageInfo {
            hash: String::new(),
            manifest: PageManifest::default(),
            capabilities: Default::default(),
        });

    // WebSocket routes declared in `manifest.ws`.
    if let Some((ws_route, room, params)) = match_ws_route(&page_info.manifest.ws, &path) {
        if let Some(rej) = validate_ws_origin(&state, &request, is_https) {
            return rej;
        }
        let (session, _, _) = load_session_and_cookies(&state, &request).await;
        let mut mw_headers = Vec::new();
        if let Some(rej) = enforce_middleware(
            &state,
            &ws_route.middleware,
            &ws_route.path,
            &method,
            &request,
            &client_ip,
            &session,
            &BTreeMap::new(),
            "",
            &mut mw_headers,
        )
        .await
        {
            return rej;
        }
        let Some(upgrade) = ws_upgrade else {
            return Response::new("Expected WebSocket upgrade.\n")
                .with_status(StatusCode::UPGRADE_REQUIRED);
        };
        let state_clone: HostState = (*state).clone();
        let client_ip_clone = client_ip.clone();
        // r[impl webhost.ws.frame-limits]
        let limit = state.ws_max_message_bytes;
        let axum_resp = upgrade
            .max_message_size(limit)
            .max_frame_size(limit)
            .on_upgrade(move |socket| async move {
                handle_ws_connection(state_clone, room, params, session, client_ip_clone, socket).await;
            });
        return Response::from_http(axum_resp);
    }

    // Server-Sent Event routes declared in `manifest.sse`.
    if method == "GET" {
        if let Some((sse_route, channel, _params)) = match_sse_route(&page_info.manifest.sse, &path)
        {
            let (session, _, _) = load_session_and_cookies(&state, &request).await;
            let mut mw_headers = Vec::new();
            if let Some(rej) = enforce_middleware(
                &state,
                &sse_route.middleware,
                &sse_route.path,
                &method,
                &request,
                &client_ip,
                &session,
                &BTreeMap::new(),
                "",
                &mut mw_headers,
            )
            .await
            {
                return rej;
            }
            let sub = match state.sse_hub.subscribe(&channel) {
                Ok(s) => s,
                Err(msg) => {
                    return Response::new(serde_json::json!({ "error": msg }).to_string())
                        .with_status(StatusCode::SERVICE_UNAVAILABLE)
                        .with_header("content-type", "application/json; charset=utf-8");
                }
            };
            let chan_name = channel.clone();
            let initial = SseEvent::new(
                "connected",
                serde_json::json!({ "channel": chan_name }).to_string(),
            );
            // Own `sub` directly inside the response body stream (no detached producer task),
            // so dropping the HTTP client stream immediately invokes `SseSubscription::drop`
            // and retires the channel when subscriber count reaches zero.
            let events = futures_util::stream::unfold(
                (Some(initial), sub),
                |(first, mut sub)| async move {
                    if let Some(ev) = first {
                        return Some((ev, (None, sub)));
                    }
                    loop {
                        match sub.rx.recv().await {
                            Ok(msg) => {
                                let mut ev = SseEvent::new(msg.event, msg.data);
                                if !msg.id.is_empty() {
                                    ev = ev.id(msg.id);
                                }
                                return Some((ev, (None, sub)));
                            }
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
                        }
                    }
                },
            );
            return EventStream::new(events).without_end_event().into_response();
        }
    }

    let (form_lines, form_map, raw_body) = extract_form_map_and_body(&request, &content_type);

    if page_info.capabilities.has_handle_req {
        return dispatch_v2_request(
            &state,
            &page_info,
            &request,
            &method,
            &path,
            &query,
            &content_type,
            &client_ip,
            is_https,
            &form_lines,
            &form_map,
            &raw_body,
        )
        .await;
    }

    // Legacy 6-argument `handle(...)` path (100% backward compatible with vannevar-site.mimas).
    let page_req = PageRequest {
        method: method.clone(),
        path: path.clone(),
        query,
        content_type,
        form_lines,
        body: raw_body,
    };

    let turn = match state.engine.handle(page_req).await {
        Ok(t) => t,
        Err(err) => {
            tracing::error!(error = %err, path = %path, "Nina page handler failed");
            return Response::new("Page error.\n").with_status(StatusCode::INTERNAL_SERVER_ERROR);
        }
    };

    if turn.resp.status == 0 {
        return serve_static_or_404(&state, &method, &path);
    }

    let mut final_resp = turn.resp;
    let mut session = SessionState::default();
    let mut session_dirty = false;
    let mut extra_headers: Vec<(String, String)> = Vec::new();
    let mut extra_cookies: Vec<String> = Vec::new();
    for effect in turn.effects {
        let outcome = execute_effect_or_op(
            &state,
            &client_ip,
            &mut session,
            &mut session_dirty,
            &mut extra_headers,
            &mut extra_cookies,
            effect,
        )
        .await;
        if let Some(override_resp) = outcome.override_resp {
            final_resp = override_resp;
        }
    }

    build_http_response(final_resp, &extra_headers, &extra_cookies)
}

/// A middleware tag the host does not know, such as `role:admin`. The page's
/// `handle_middleware(mw_json)` decides: `pass()` lets the request through,
/// any other response goes back to the client. With no handler, or when the
/// handler fails, the request gets 403 (fail closed).
async fn run_custom_middleware(
    state: &HostState,
    tag: &str,
    pattern: &str,
    method: &str,
    request: &Request,
    session: &SessionState,
) -> Option<Response> {
    let deny = |why: &str| {
        Some(
            Response::new(serde_json::json!({ "error": why }).to_string())
                .with_status(StatusCode::FORBIDDEN)
                .with_header("content-type", "application/json; charset=utf-8"),
        )
    };
    let has_handler = state
        .page_info
        .read()
        .map(|g| g.capabilities.has_handle_middleware)
        .unwrap_or(false);
    if !has_handler {
        return deny(&format!("route middleware `{tag}` has no handler"));
    }
    let mw_json = serde_json::json!({
        "tag": tag,
        "route": pattern,
        "method": method,
        "path": request.path(),
        "session": {
            "user_id": session.user_id,
            "role": session.role,
        },
    })
    .to_string();
    match state.engine.handle_middleware_json(mw_json).await {
        Ok(turn) if turn.resp.status == 0 => None,
        Ok(turn) if turn.resp.status == STATUS_NEED_HOST => {
            deny(&format!("route middleware `{tag}` asked for host work, which middleware cannot do"))
        }
        Ok(turn) => Some(build_http_response(turn.resp, &[], &[])),
        Err(err) => {
            tracing::error!(error = %err, tag, "handle_middleware failed");
            deny(&format!("route middleware `{tag}` failed"))
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn enforce_middleware(
    state: &HostState,
    middleware: &[String],
    pattern: &str,
    method: &str,
    request: &Request,
    client_ip: &str,
    session: &SessionState,
    form_map: &BTreeMap<String, String>,
    raw_body: &str,
    extra_headers: &mut Vec<(String, String)>,
) -> Option<Response> {
    for raw_tag in middleware {
        match MiddlewareTag::parse(raw_tag) {
            MiddlewareTag::Throttle { max, window_secs } => {
                let key = format!("throttle:{pattern}:{client_ip}");
                let limit = Limit::per(max, (window_secs as i64).seconds());
                match rate_limit::attempt(&key, limit).await {
                    Ok(Ok(quota)) => {
                        extra_headers.push((
                            "x-ratelimit-limit".to_owned(),
                            quota.limit().to_string(),
                        ));
                        extra_headers.push((
                            "x-ratelimit-remaining".to_owned(),
                            quota.remaining().to_string(),
                        ));
                    }
                    Ok(Err(too_many)) => {
                        let mut resp = Response::new(
                            serde_json::json!({
                                "error": "Too Many Requests",
                                "retry_after": too_many.retry_after().as_secs().max(1),
                            })
                            .to_string(),
                        )
                        .with_status(StatusCode::TOO_MANY_REQUESTS)
                        .with_header("content-type", "application/json; charset=utf-8");
                        for (hk, hv) in too_many.headers() {
                            if let (Some(name), Ok(val)) = (hk, hv.to_str()) {
                                resp = resp.with_header(name.as_str(), val.to_owned());
                            }
                        }
                        return Some(resp);
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "rate limiter failed");
                    }
                }
            }
            MiddlewareTag::Auth => {
                if session.user_id.is_empty() {
                    return Some(
                        Response::new(r#"{"error":"Unauthenticated"}"#)
                            .with_status(StatusCode::UNAUTHORIZED)
                            .with_header("content-type", "application/json; charset=utf-8"),
                    );
                }
            }
            MiddlewareTag::Guest => {
                if !session.user_id.is_empty() {
                    return Some(
                        Response::new(r#"{"error":"Already authenticated"}"#)
                            .with_status(StatusCode::FORBIDDEN)
                            .with_header("content-type", "application/json; charset=utf-8"),
                    );
                }
            }
            MiddlewareTag::Csrf => {
                if matches!(method, "POST" | "PUT" | "PATCH" | "DELETE") {
                    if let Some(sfs) = request.header("sec-fetch-site") {
                        let s = sfs.trim().to_ascii_lowercase();
                        if !matches!(s.as_str(), "same-origin" | "same-site" | "none") {
                            return Some(
                                Response::new(r#"{"error":"Cross-site request forbidden"}"#)
                                    .with_status(StatusCode::FORBIDDEN)
                                    .with_header("content-type", "application/json; charset=utf-8"),
                            );
                        }
                    }
                    let submitted_token = request
                        .header("x-csrf-token")
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .or_else(|| form_map.get("_token").cloned().filter(|s| !s.is_empty()))
                        .or_else(|| {
                            serde_json::from_str::<serde_json::Value>(raw_body)
                                .ok()
                                .and_then(|v| {
                                    v.get("_token").and_then(|t| t.as_str()).map(str::to_owned)
                                })
                        });
                    let ok = submitted_token.as_deref().is_some_and(|tok| {
                        !session.csrf_token.is_empty()
                            && constant_time_str_eq(tok, &session.csrf_token)
                    });
                    if !ok {
                        let status_419 =
                            StatusCode::from_u16(419).unwrap_or(StatusCode::FORBIDDEN);
                        return Some(
                            Response::new(r#"{"error":"CSRF token mismatch"}"#)
                                .with_status(status_419)
                                .with_header("content-type", "application/json; charset=utf-8"),
                        );
                    }
                }
            }
            // r[impl webhost.middleware.fail-closed]
            // A tag the host does not know goes to the page's own
            // `handle_middleware`. Without one the request fails closed.
            MiddlewareTag::Custom(tag) => {
                if let Some(rej) = run_custom_middleware(state, &tag, pattern, method, request, session).await {
                    return Some(rej);
                }
            }
        }
    }
    None
}

async fn wait_ws_evicted(rx: &mut tokio::sync::watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    while rx.changed().await.is_ok() {
        if *rx.borrow() {
            return;
        }
    }
    std::future::pending::<()>().await;
}

async fn handle_ws_connection(
    state: HostState,
    room: String,
    params: BTreeMap<String, String>,
    session: SessionState,
    client_ip: String,
    socket: WebSocket,
) {
    let (conn_id, mut out_rx, mut evict_rx) = state.ws_hub.register(&room);
    let mut writer_evict_rx = evict_rx.clone();
    let (mut ws_tx, mut ws_rx) = socket.split();

    let writer_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                biased;
                _ = wait_ws_evicted(&mut writer_evict_rx) => {
                    let close = WsMessage::Close(Some(CloseFrame {
                        code: 1008,
                        reason: "slow consumer evicted".into(),
                    }));
                    let _ = tokio::time::timeout(
                        std::time::Duration::from_millis(50),
                        ws_tx.send(close),
                    )
                    .await;
                    break;
                }
                maybe_msg = out_rx.recv() => {
                    let Some(msg) = maybe_msg else {
                        break;
                    };
                    let send_res = tokio::select! {
                        biased;
                        _ = wait_ws_evicted(&mut writer_evict_rx) => Err(()),
                        res = ws_tx.send(WsMessage::Text(msg.into())) => res.map_err(|_| ()),
                    };
                    if send_res.is_err() {
                        break;
                    }
                }
            }
        }
    });

    dispatch_ws_lifecycle(&state, "connect", &room, &conn_id, "", &params, &session, &client_ip)
        .await;

    loop {
        let next_frame = tokio::select! {
            biased;
            _ = wait_ws_evicted(&mut evict_rx) => None,
            frame = ws_rx.next() => frame,
        };
        let Some(Ok(frame)) = next_frame else {
            break;
        };
        match frame {
            WsMessage::Text(txt) => {
                let text = txt.to_string();
                let handled = dispatch_ws_lifecycle(
                    &state,
                    "message",
                    &room,
                    &conn_id,
                    &text,
                    &params,
                    &session,
                    &client_ip,
                )
                .await;
                if !handled {
                    // Default room broadcast when page has no `handle_ws` function.
                    state.ws_hub.broadcast(&room, &text, Some(&conn_id));
                }
            }
            WsMessage::Close(_) => break,
            _ => {}
        }
    }

    dispatch_ws_lifecycle(
        &state,
        "disconnect",
        &room,
        &conn_id,
        "",
        &params,
        &session,
        &client_ip,
    )
    .await;

    state.ws_hub.unregister(&room, &conn_id);
    writer_task.abort();
}

#[allow(clippy::too_many_arguments)]
async fn dispatch_ws_lifecycle(
    state: &HostState,
    event: &str,
    room: &str,
    conn_id: &str,
    message: &str,
    params: &BTreeMap<String, String>,
    session: &SessionState,
    client_ip: &str,
) -> bool {
    let has_ws = state
        .page_info
        .read()
        .map(|g| g.capabilities.has_handle_ws)
        .unwrap_or(false);
    if !has_ws {
        return false;
    }
    let Some(app) = state.app_ref.read().ok().and_then(|g| g.clone()) else {
        return false;
    };

    let state_c = state.clone();
    let event_s = event.to_owned();
    let room_s = room.to_owned();
    let conn_s = conn_id.to_owned();
    let msg_s = message.to_owned();
    let params_c = params.clone();
    let mut sess_c = session.clone();
    let ip_s = client_ip.to_owned();

    app.scope(async move || {
        let mut resume_state = String::new();
        let mut results = serde_json::Map::new();
        let mut session_dirty = false;
        let mut extra_headers = Vec::new();
        let mut extra_cookies = Vec::new();

        for step in 0..MAX_HOST_ROUNDS {
            let payload = serde_json::json!({
                "event": event_s,
                "room": room_s,
                "conn_id": conn_s,
                "message": msg_s,
                "params": params_c,
                "session": {
                    "authenticated": !sess_c.user_id.is_empty(),
                    "user_id": sess_c.user_id,
                    "role": sess_c.role,
                    "data": sess_c.data,
                },
                "step": step,
                "state": resume_state,
                "results": results,
            });
            let Ok(turn) = state_c.engine.handle_ws_json(payload.to_string()).await else {
                break;
            };
            if turn.resp.status == STATUS_NEED_HOST {
                resume_state = turn.resp.body;
                results.clear();
                for eff in turn.effects {
                    let handle = eff.a.clone();
                    let outcome = execute_effect_or_op(
                        &state_c,
                        &ip_s,
                        &mut sess_c,
                        &mut session_dirty,
                        &mut extra_headers,
                        &mut extra_cookies,
                        eff,
                    )
                    .await;
                    if let Some(val) = outcome.op_result {
                        if !handle.is_empty() {
                            results.insert(handle, val);
                        }
                    }
                }
                continue;
            }
            for eff in turn.effects {
                let _ = execute_effect_or_op(
                    &state_c,
                    &ip_s,
                    &mut sess_c,
                    &mut session_dirty,
                    &mut extra_headers,
                    &mut extra_cookies,
                    eff,
                )
                .await;
            }
            if !turn.resp.body.is_empty() {
                state_c.ws_hub.send_to(&conn_s, &turn.resp.body);
            }
            break;
        }
    })
    .await;
    true
}

#[allow(clippy::too_many_arguments)]
async fn dispatch_v2_request(
    state: &HostState,
    page_info: &CompiledPageInfo,
    request: &Request,
    method: &str,
    path: &str,
    query: &str,
    content_type: &str,
    client_ip: &str,
    is_https: bool,
    form_lines: &str,
    form_map: &BTreeMap<String, String>,
    raw_body: &str,
) -> Response {
    // 1. Declarative route matching (when manifest declares routes).
    let (route_name, pattern, params, middleware) = if !page_info.manifest.routes.is_empty() {
        match match_route(&page_info.manifest.routes, method, path) {
            Some(matched) => (
                matched.route.name.clone(),
                matched.route.pattern.clone(),
                matched.params,
                matched.route.middleware.clone(),
            ),
            None => {
                let allowed = allowed_methods_for_path(&page_info.manifest.routes, path);
                if !allowed.is_empty() {
                    return Response::new("Method not allowed.\n")
                        .with_status(StatusCode::METHOD_NOT_ALLOWED)
                        .with_header("allow", allowed.join(", "));
                }
                return serve_static_or_404(state, method, path);
            }
        }
    } else {
        (String::new(), String::new(), BTreeMap::new(), Vec::new())
    };

    // 2. Load signed session cookie (verifying expiry + revocation) and incoming cookies.
    let (mut session, is_new_session, cookies_map) = load_session_and_cookies(state, request).await;
    let mut session_dirty = is_new_session;
    let mut extra_headers: Vec<(String, String)> = Vec::new();
    let mut extra_cookies: Vec<String> = Vec::new();

    // 3. Enforce declarative middleware tags (`throttle`, `auth`, `guest`, `csrf`).
    if let Some(rej) = enforce_middleware(
        state,
        &middleware,
        &pattern,
        method,
        request,
        client_ip,
        &session,
        form_map,
        raw_body,
        &mut extra_headers,
    )
    .await
    {
        return rej;
    }

    // 4. Build safe headers + query map.
    let mut safe_headers = BTreeMap::new();
    for (k, v) in request.headers() {
        let lower = k.as_str().to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "cookie"
                | "authorization"
                | "proxy-authorization"
                | "cf-connecting-ip"
                | "x-forwarded-for"
                | "x-real-ip"
        ) {
            continue;
        }
        if let Ok(vs) = v.to_str() {
            safe_headers.insert(lower, vs.to_owned());
        }
    }
    let query_map: BTreeMap<String, String> = form_urlencoded_parse(query.as_bytes())
        .into_iter()
        .collect();

    // 5. Bidirectional trampoline loop (`status == -1` suspends for host ops & resumes).
    let mut resume_state = String::new();
    let mut results = serde_json::Map::new();
    let mut final_turn = None;

    for step in 0..MAX_HOST_ROUNDS {
        let req_payload = serde_json::json!({
            "dialect": state.model_db.as_ref().map(|db| db.dialect),
            "now": unix_ms() / 1000,
            "model_edit": crate::model_db::can_edit(
                state.engine.model_scope.as_deref(),
                form_map.get("keycard").or_else(|| session.data.get("model_key")).map(String::as_str).unwrap_or(""),
                unix_ms() as u64,
            ),
            "method": method,
            "path": path,
            "query": query,
            "query_map": query_map,
            "params": params,
            "route": route_name,
            "pattern": pattern,
            "middleware": middleware,
            "content_type": content_type,
            "headers": safe_headers,
            "cookies": cookies_map,
            "session": {
                "authenticated": !session.user_id.is_empty(),
                "user_id": session.user_id,
                "role": session.role,
                "csrf_token": session.csrf_token,
                "data": session.data,
            },
            "form": form_map,
            "form_lines": form_lines,
            "body": raw_body,
            "step": step,
            "state": resume_state,
            "results": results,
        });
        let turn = match state.engine.handle_req_json(req_payload.to_string()).await {
            Ok(t) => t,
            Err(err) => {
                tracing::error!(error = %err, path = %path, step = step, "Nina handle_req failed");
                return Response::new("Page error.\n")
                    .with_status(StatusCode::INTERNAL_SERVER_ERROR);
            }
        };

        if turn.resp.status == STATUS_NEED_HOST {
            resume_state = turn.resp.body;
            results.clear();
            for eff in turn.effects {
                let handle = eff.a.clone();
                let outcome = execute_effect_or_op(
                    state,
                    client_ip,
                    &mut session,
                    &mut session_dirty,
                    &mut extra_headers,
                    &mut extra_cookies,
                    eff,
                )
                .await;
                if let Some(val) = outcome.op_result {
                    if !handle.is_empty() {
                        results.insert(handle, val);
                    }
                }
            }
            continue;
        }

        final_turn = Some(turn);
        break;
    }

    let Some(turn) = final_turn else {
        tracing::error!(path = %path, "Nina page exceeded MAX_HOST_ROUNDS");
        return Response::new("Page exceeded host query rounds.\n")
            .with_status(StatusCode::INTERNAL_SERVER_ERROR);
    };

    if turn.resp.status == 0 {
        return serve_static_or_404(state, method, path);
    }

    let mut final_resp = turn.resp;
    for effect in turn.effects {
        let outcome = execute_effect_or_op(
            state,
            client_ip,
            &mut session,
            &mut session_dirty,
            &mut extra_headers,
            &mut extra_cookies,
            effect,
        )
        .await;
        if let Some(override_resp) = outcome.override_resp {
            final_resp = override_resp;
        }
    }

    if session_dirty {
        if let Some(cookie_hdr) =
            build_session_cookie_header(&session, state.session_ttl_secs, is_https)
        {
            extra_cookies.push(cookie_hdr);
        }
    }

    build_http_response(final_resp, &extra_headers, &extra_cookies)
}

fn admin_json(status: StatusCode, body: serde_json::Value) -> Response {
    Response::new(body.to_string())
        .with_status(status)
        .with_header("content-type", "application/json; charset=utf-8")
        .with_header("cache-control", "no-store")
}

/// `CREATE TABLE` text of each table a read-only mount lets the admin
/// read: the allowlist, or every user table when the list is empty.
fn mount_schema_sql(cfg: &RoMountConfig) -> String {
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let Ok(conn) = rusqlite::Connection::open_with_flags(&cfg.path, flags) else {
        return String::new();
    };
    let Ok(mut stmt) = conn.prepare(
        "SELECT name, sql FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND sql IS NOT NULL",
    ) else {
        return String::new();
    };
    let allowed: Vec<String> = cfg.allowed_tables.iter().map(|t| t.to_ascii_lowercase()).collect();
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)));
    let mut out = String::new();
    if let Ok(rows) = rows {
        for (name, sql) in rows.flatten() {
            if allowed.is_empty() || allowed.contains(&name.to_ascii_lowercase()) {
                out.push_str(&sql);
                out.push_str(";\n");
            }
        }
    }
    out
}

// r[impl admin.server]
/// The generated admin: `/_admin` lists the tables, and
/// `/_admin/<db>/<table>[/<key>|/check|/delete]` lists, checks, adds,
/// changes and deletes rows. A keycard (`Authorization: Bearer vcap_1...`)
/// signed with the host's admin secret gates each call by its powers on
/// `sqlite:<db>:<table>`: GET and check need read, add needs append,
/// change and delete need edit. The rows and rules live in `web-kit`'s
/// `handle_admin`, which checks each row with `form-kit`.
async fn dispatch_admin_request(
    state: &HostState,
    request: &Request,
    method: &str,
    path: &str,
    query: &str,
    client_ip: &str,
) -> Response {
    use literate_seal::keycard;
    let Some(secret) = state.admin_secret.clone() else {
        return Response::new("Not found.\n").with_status(StatusCode::NOT_FOUND);
    };
    // A bounded rate per client IP slows guessing at tokens.
    let limit = Limit::per(240, 60_i64.seconds());
    if let Ok(Err(_)) = rate_limit::attempt(&format!("admin:{client_ip}"), limit).await {
        return admin_json(StatusCode::TOO_MANY_REQUESTS, serde_json::json!({ "error": "Too many admin requests. Wait a minute." }));
    }
    let token = request
        .header("authorization")
        .and_then(|h| h.strip_prefix("Bearer ").map(|t| t.trim().to_owned()))
        .unwrap_or_default();
    if token.is_empty() {
        return admin_json(StatusCode::UNAUTHORIZED, serde_json::json!({ "error": "The admin needs a keycard: Authorization: Bearer vcap_1..." }));
    }
    let k = match keycard::verify(&token, &secret, &state.admin_revoked, unix_ms() as u64) {
        Ok(k) => k,
        Err(e) => return admin_json(StatusCode::UNAUTHORIZED, serde_json::json!({ "error": format!("keycard refused: {}", e.0) })),
    };
    if !k.guards().is_empty() {
        return admin_json(StatusCode::FORBIDDEN, serde_json::json!({ "error": "This keycard has a guard, and the admin cannot run guards. Mint one without a guard." }));
    }

    let page_info = state.page_info.read().map(|g| g.clone()).unwrap_or_else(|_| CompiledPageInfo {
        hash: String::new(),
        manifest: PageManifest::default(),
        capabilities: Default::default(),
    });
    if !page_info.capabilities.has_handle_admin {
        return Response::new("Not found.\n").with_status(StatusCode::NOT_FOUND);
    }
    let app_db = if page_info.manifest.app_name.is_empty() { "app".to_owned() } else { page_info.manifest.app_name.clone() };
    let mounts: Vec<RoMountConfig> = state.ro_mounts.read().map(|m| m.values().cloned().collect()).unwrap_or_default();

    // The route: which table, which action, which keycard power.
    let parts: Vec<&str> = path.trim_start_matches("/_admin").split('/').filter(|p| !p.is_empty()).collect();
    let (op, db_name, table, key, power) = match (method, parts.as_slice()) {
        ("GET", []) => ("tables", String::new(), String::new(), String::new(), "read"),
        ("GET", [db, t]) => ("list", db.to_string(), t.to_string(), String::new(), "read"),
        ("POST", [db, t]) => ("create", db.to_string(), t.to_string(), String::new(), "append"),
        ("POST", [db, t, "check"]) => ("check", db.to_string(), t.to_string(), String::new(), "read"),
        ("POST", [db, t, "delete"]) => ("bulk_delete", db.to_string(), t.to_string(), String::new(), "edit"),
        ("PUT" | "PATCH", [db, t, key]) => ("update", db.to_string(), t.to_string(), pct_decode(key), "edit"),
        ("DELETE", [db, t, key]) => ("delete", db.to_string(), t.to_string(), pct_decode(key), "edit"),
        _ => return admin_json(StatusCode::NOT_FOUND, serde_json::json!({ "error": "No such admin action." })),
    };
    let mount_names: Vec<&str> = mounts.iter().map(|m| m.name.as_str()).collect();
    if op != "tables" {
        if db_name != app_db && !mount_names.contains(&db_name.as_str()) {
            return admin_json(StatusCode::NOT_FOUND, serde_json::json!({ "error": "No such database." }));
        }
        // r[impl admin.keycard-scope]
        // r[impl admin.powers]
        let target = format!("sqlite:{db_name}:{table}");
        if !keycard::allows(&k, power, &target) {
            return admin_json(
                StatusCode::FORBIDDEN,
                serde_json::json!({ "error": format!("This keycard does not give {power} on {target}.") }),
            );
        }
        if power != "read" && db_name != app_db {
            // r[impl admin.mounts]
            return admin_json(StatusCode::FORBIDDEN, serde_json::json!({ "error": "This mounted SQLite file is read-only." }));
        }
    }
    // For the table list: per database, "*" or the tables the keycard reads.
    let mut readable = serde_json::Map::new();
    for db in std::iter::once(app_db.as_str()).chain(mount_names.iter().copied()) {
        match k.sqlite_tables(db) {
            Ok(None) => {
                readable.insert(db.to_owned(), serde_json::json!("*"));
            }
            Ok(Some(ts)) => {
                readable.insert(db.to_owned(), serde_json::json!(ts.into_iter().collect::<Vec<_>>()));
            }
            Err(_) => {}
        }
    }
    let schema_sql: String = page_info.manifest.migrations.iter().map(|m| format!("{};\n", m.sql)).collect();
    let mount_json: Vec<serde_json::Value> = {
        let cfgs = mounts.clone();
        let schemas = tokio::task::spawn_blocking(move || {
            cfgs.iter().map(|c| (c.name.clone(), mount_schema_sql(c))).collect::<Vec<_>>()
        })
        .await
        .unwrap_or_default();
        schemas.into_iter().map(|(name, sql)| serde_json::json!({ "name": name, "schema_sql": sql })).collect()
    };
    let raw_body = request.content().and_then(|b| std::str::from_utf8(b).ok()).unwrap_or_default().to_owned();
    let query_map: BTreeMap<String, String> = form_urlencoded_parse(query.as_bytes()).into_iter().collect();

    let mut resume_state = String::new();
    let mut results = serde_json::Map::new();
    let mut session = SessionState::default();
    let mut session_dirty = false;
    let mut extra_headers: Vec<(String, String)> = Vec::new();
    let mut extra_cookies: Vec<String> = Vec::new();
    for step in 0..MAX_HOST_ROUNDS {
        let payload = serde_json::json!({
            "method": method,
            "path": path,
            "query_map": query_map,
            "body": raw_body,
            "step": step,
            "state": resume_state,
            "results": results,
            "admin": {
                "op": op,
                "db": app_db,
                "db_name": db_name,
                "table": table,
                "key": key,
                "schema_sql": schema_sql,
                "mounts": mount_json,
                "readable": readable,
            },
        });
        let turn = match state.engine.handle_admin_json(payload.to_string()).await {
            Ok(t) => t,
            Err(err) => {
                tracing::error!(error = %err, path = %path, "handle_admin failed");
                return admin_json(StatusCode::INTERNAL_SERVER_ERROR, serde_json::json!({ "error": "The admin failed." }));
            }
        };
        if turn.resp.status != STATUS_NEED_HOST {
            return build_http_response(turn.resp, &[("cache-control".to_owned(), "no-store".to_owned())], &[]);
        }
        resume_state = turn.resp.body;
        results.clear();
        for eff in turn.effects {
            // The admin reads and writes rows, nothing else.
            if !matches!(eff.kind.as_str(), "db_query" | "db_exec" | "mount_query") {
                continue;
            }
            if eff.kind == "db_exec" && power == "read" {
                continue;
            }
            let handle = eff.a.clone();
            let outcome = execute_effect_or_op(
                state,
                client_ip,
                &mut session,
                &mut session_dirty,
                &mut extra_headers,
                &mut extra_cookies,
                eff,
            )
            .await;
            if let Some(val) = outcome.op_result {
                if !handle.is_empty() {
                    results.insert(handle, val);
                }
            }
        }
    }
    admin_json(StatusCode::INTERNAL_SERVER_ERROR, serde_json::json!({ "error": "The admin ran out of query rounds." }))
}

fn serve_static_or_404(state: &HostState, method: &str, path: &str) -> Response {
    if matches!(method, "GET" | "HEAD") {
        if let Some(root) = &state.assets_dir {
            if let Some(file) = assets::resolve_asset(root, path) {
                let body = if method == "HEAD" {
                    Vec::new()
                } else {
                    file.bytes
                };
                let mut resp = Response::new(body)
                    .with_status(StatusCode::OK)
                    .with_header("content-type", file.content_type);
                let mut has_nosniff = false;
                for (k, v) in file.extra_headers {
                    if k.eq_ignore_ascii_case("x-content-type-options") {
                        has_nosniff = true;
                    }
                    resp = resp.with_header(k, v);
                }
                if !has_nosniff {
                    resp = resp.with_header("x-content-type-options", "nosniff");
                }
                return resp;
            }
            if let Some(not_found) = assets::resolve_not_found(root) {
                let body = if method == "HEAD" {
                    Vec::new()
                } else {
                    not_found.bytes
                };
                let mut resp = Response::new(body)
                    .with_status(StatusCode::NOT_FOUND)
                    .with_header("content-type", not_found.content_type);
                for (k, v) in not_found.extra_headers {
                    resp = resp.with_header(k, v);
                }
                return resp;
            }
        }
    }
    Response::new("Not found.\n").with_status(StatusCode::NOT_FOUND)
}

fn extract_form_map_and_body(
    request: &Request,
    content_type: &str,
) -> (String, BTreeMap<String, String>, String) {
    let ct_lower = content_type.to_ascii_lowercase();
    let raw_body = request
        .content()
        .and_then(|b| std::str::from_utf8(b).ok())
        .unwrap_or_default()
        .to_owned();

    if ct_lower.starts_with("application/x-www-form-urlencoded") {
        if let Some(bytes) = request.content() {
            let pairs: Vec<(String, String)> = form_urlencoded_parse(bytes);
            let mut map = BTreeMap::new();
            for (k, v) in &pairs {
                map.insert(k.clone(), v.clone());
            }
            let refs: Vec<(&str, &str)> = pairs
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            return (encode_form_lines(refs), map, raw_body);
        }
    }

    if ct_lower.starts_with("multipart/form-data") {
        // Laravel's `Request::load_input()` already parsed multipart fields & uploaded files.
        let mut pairs: Vec<(String, String)> = Vec::new();
        let mut map = BTreeMap::new();
        if let Ok(parsed) = request.parse::<serde_json::Map<String, serde_json::Value>>() {
            for (k, v) in parsed {
                let val_str = match v {
                    serde_json::Value::String(s) => Some(s),
                    serde_json::Value::Number(n) => Some(n.to_string()),
                    serde_json::Value::Bool(b) => Some(b.to_string()),
                    _ => None,
                };
                if let Some(s) = val_str {
                    map.insert(k.clone(), s.clone());
                    pairs.push((k, s));
                }
            }
        }
        #[laravel::input]
        #[derive(Default)]
        struct UploadedWaitlistFiles {
            #[serde(default)]
            email: Option<laravel::http::UploadedFile>,
            #[serde(default)]
            persona: Option<laravel::http::UploadedFile>,
            #[serde(default)]
            wants: Option<laravel::http::UploadedFile>,
        }
        if let Ok(files) = request.parse::<UploadedWaitlistFiles>() {
            if files.email.is_some() {
                map.insert("__file__:email".to_owned(), "1".to_owned());
                pairs.push(("__file__:email".to_owned(), "1".to_owned()));
            }
            if files.persona.is_some() {
                map.insert("__file__:persona".to_owned(), "1".to_owned());
                pairs.push(("__file__:persona".to_owned(), "1".to_owned()));
            }
            if files.wants.is_some() {
                map.insert("__file__:wants".to_owned(), "1".to_owned());
                pairs.push(("__file__:wants".to_owned(), "1".to_owned()));
            }
        }
        let refs: Vec<(&str, &str)> = pairs
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        return (encode_form_lines(refs), map, raw_body);
    }

    (String::new(), BTreeMap::new(), raw_body)
}

struct EffectOutcome {
    override_resp: Option<WebResp>,
    op_result: Option<serde_json::Value>,
}

impl EffectOutcome {
    fn none() -> Self {
        Self {
            override_resp: None,
            op_result: None,
        }
    }

    fn result(v: serde_json::Value) -> Self {
        Self {
            override_resp: None,
            op_result: Some(v),
        }
    }
}

async fn execute_effect_or_op(
    state: &HostState,
    client_ip: &str,
    session: &mut SessionState,
    session_dirty: &mut bool,
    extra_headers: &mut Vec<(String, String)>,
    extra_cookies: &mut Vec<String>,
    eff: WebEffect,
) -> EffectOutcome {
    match eff.kind.as_str() {
        "waitlist_submit" => {
            let daily = eff.n.max(1);
            let anchor = run_waitlist_submit(
                state,
                client_ip,
                &eff.a,
                &eff.b,
                &eff.c,
                &eff.d,
                daily,
            )
            .await;
            EffectOutcome {
                override_resp: Some(WebResp {
                    status: 303,
                    content_type: String::new(),
                    location: format!("/#waitlist-{anchor}"),
                    allow: String::new(),
                    body: String::new(),
                }),
                op_result: Some(serde_json::json!({ "ok": true, "anchor": anchor })),
            }
        }
        "resp_header" => {
            if !eff.a.trim().is_empty() {
                extra_headers.push((eff.a, eff.b));
            }
            EffectOutcome::none()
        }
        "cookie_set" => {
            let cookie_str = format_set_cookie(&eff.a, &eff.b, &eff.c, eff.n, &eff.d);
            if !cookie_str.is_empty() {
                extra_cookies.push(cookie_str);
            }
            EffectOutcome::none()
        }
        "cookie_del" => {
            let path = if eff.b.is_empty() { "/" } else { eff.b.as_str() };
            if !eff.a.is_empty() {
                extra_cookies.push(format!("{}=; Path={path}; Max-Age=0", eff.a));
            }
            EffectOutcome::none()
        }
        "session_set" => {
            session.data.insert(eff.a, eff.b);
            *session_dirty = true;
            EffectOutcome::result(serde_json::json!({ "ok": true }))
        }
        "session_del" => {
            session.data.remove(&eff.a);
            *session_dirty = true;
            EffectOutcome::result(serde_json::json!({ "ok": true }))
        }
        "session_clear" => {
            session.data.clear();
            *session_dirty = true;
            EffectOutcome::result(serde_json::json!({ "ok": true }))
        }
        "auth_login" => {
            if !session.user_id.is_empty() && !session.session_id.is_empty() {
                revoke_session_id(&session.session_id, session.expires_at_ms).await;
            }
            let now = unix_ms();
            let ttl_ms = (state.session_ttl_secs.max(1) as i64).saturating_mul(1000);
            session.session_id = generate_random_hex_16();
            session.user_id = eff.a;
            session.role = eff.b;
            session.csrf_token = generate_csrf_token();
            session.issued_at_ms = now;
            session.expires_at_ms = now.saturating_add(ttl_ms);
            *session_dirty = true;
            EffectOutcome::result(serde_json::json!({
                "ok": true,
                "csrf_token": session.csrf_token,
            }))
        }
        "auth_logout" => {
            if !session.session_id.is_empty() {
                revoke_session_id(&session.session_id, session.expires_at_ms).await;
            }
            let now = unix_ms();
            let ttl_ms = (state.session_ttl_secs.max(1) as i64).saturating_mul(1000);
            session.session_id = generate_random_hex_16();
            session.user_id.clear();
            session.role.clear();
            session.data.clear();
            session.csrf_token = generate_csrf_token();
            session.issued_at_ms = now;
            session.expires_at_ms = now.saturating_add(ttl_ms);
            *session_dirty = true;
            EffectOutcome::result(serde_json::json!({ "ok": true }))
        }
        "hash_password" => match hash::make(&eff.b).await {
            Ok(h) => EffectOutcome::result(serde_json::json!({
                "ok": true,
                "hash": h.as_str(),
            })),
            Err(e) => EffectOutcome::result(serde_json::json!({
                "ok": false,
                "error": e.to_string(),
            })),
        },
        "verify_password" => {
            let ok = match hash::PasswordHash::try_from(eff.c.clone()) {
                Ok(parsed) => hash::check(&eff.b, &parsed).await,
                Err(_) => false,
            };
            EffectOutcome::result(serde_json::json!({
                "ok": true,
                "valid": ok,
            }))
        }
        "model_batch" => {
            let Some(db) = &state.model_db else {
                return EffectOutcome::result(serde_json::json!({"ok":false}));
            };
            match db.run(&eff.b).await {
                Ok(result) => EffectOutcome::result(result),
                Err(e) => {
                    tracing::error!(error = %e, "model batch failed");
                    EffectOutcome::result(serde_json::json!({"ok":false}))
                }
            }
        }
        "db_query" => {
            let params = parse_json_params(&eff.c);
            match run_sqlite_select(&eff.b, &params).await {
                Ok(rows) => EffectOutcome::result(serde_json::json!({
                    "ok": true,
                    "rows": rows,
                    "count": rows.len(),
                })),
                Err(e) => EffectOutcome::result(serde_json::json!({
                    "ok": false,
                    "error": e,
                    "rows": [],
                })),
            }
        }
        "db_exec" => {
            let params = parse_json_params(&eff.c);
            match run_sqlite_exec(&eff.b, &params).await {
                Ok((rows_affected, last_insert_rowid)) => EffectOutcome::result(serde_json::json!({
                    "ok": true,
                    "rows_affected": rows_affected,
                    "last_insert_rowid": last_insert_rowid,
                })),
                Err(e) => {
                    tracing::error!(error = %e, "db_exec failed");
                    EffectOutcome::result(serde_json::json!({
                        "ok": false,
                        "error": e,
                    }))
                }
            }
        }
        "mount_query" => {
            let mount_cfg = state
                .ro_mounts
                .read()
                .ok()
                .and_then(|g| g.get(&eff.b).cloned());
            match mount_cfg {
                Some(cfg) => {
                    let params = parse_json_params(&eff.d);
                    match query_ro_mount(cfg, eff.c, params).await {
                        Ok(rows) => EffectOutcome::result(serde_json::json!({
                            "ok": true,
                            "rows": rows,
                            "count": rows.len(),
                        })),
                        Err(e) => EffectOutcome::result(serde_json::json!({
                            "ok": false,
                            "error": e,
                            "rows": [],
                        })),
                    }
                }
                None => EffectOutcome::result(serde_json::json!({
                    "ok": false,
                    "error": format!("unknown read-only mount `{}`", eff.b),
                    "rows": [],
                })),
            }
        }
        "kv_set" => {
            let now = unix_ms();
            match db::query!(
                "INSERT INTO nina_kv (k, v, updated_at) VALUES ({eff.a}, {eff.b}, {now})
                 ON CONFLICT(k) DO UPDATE SET v = excluded.v, updated_at = excluded.updated_at"
            )
            .insert()
            .await
            {
                Ok(_) => EffectOutcome::result(serde_json::json!({ "ok": true })),
                Err(e) => {
                    tracing::error!(error = %e, "kv_set failed");
                    EffectOutcome::result(serde_json::json!({ "ok": false, "error": e.to_string() }))
                }
            }
        }
        "kv_get" => {
            let key = eff.b;
            match db::query!("SELECT v FROM nina_kv WHERE k = {key}")
                .select_one()
                .await
            {
                Ok(Some(row)) => {
                    let v: String = row.try_get("v").unwrap_or_default();
                    EffectOutcome::result(serde_json::json!({
                        "ok": true,
                        "found": true,
                        "value": v,
                    }))
                }
                Ok(None) => EffectOutcome::result(serde_json::json!({
                    "ok": true,
                    "found": false,
                    "value": "",
                })),
                Err(e) => EffectOutcome::result(serde_json::json!({
                    "ok": false,
                    "found": false,
                    "error": e.to_string(),
                })),
            }
        }
        "kv_del" => {
            let key = if eff.b.is_empty() { eff.a } else { eff.b };
            match db::query!("DELETE FROM nina_kv WHERE k = {key}")
                .delete()
                .await
            {
                Ok(n) => EffectOutcome::result(serde_json::json!({ "ok": true, "deleted": n })),
                Err(e) => EffectOutcome::result(serde_json::json!({ "ok": false, "error": e.to_string() })),
            }
        }
        "kv_list" => {
            let prefix = format!("{}%", eff.b);
            match db::query!("SELECT k, v FROM nina_kv WHERE k LIKE {prefix} ORDER BY k ASC LIMIT 500")
                .select()
                .await
            {
                Ok(rows) => {
                    let entries: Vec<serde_json::Value> = rows
                        .into_iter()
                        .map(|r| {
                            serde_json::json!({
                                "key": r.try_get::<String>("k").unwrap_or_default(),
                                "value": r.try_get::<String>("v").unwrap_or_default(),
                            })
                        })
                        .collect();
                    EffectOutcome::result(serde_json::json!({
                        "ok": true,
                        "entries": entries,
                        "count": entries.len(),
                    }))
                }
                Err(e) => EffectOutcome::result(serde_json::json!({
                    "ok": false,
                    "error": e.to_string(),
                    "entries": [],
                })),
            }
        }
        "cache_get" => match cache::get::<String>(&eff.b).await {
            Ok(Some(v)) => EffectOutcome::result(serde_json::json!({
                "ok": true,
                "hit": true,
                "value": v,
            })),
            Ok(None) => EffectOutcome::result(serde_json::json!({
                "ok": true,
                "hit": false,
                "value": "",
            })),
            Err(e) => EffectOutcome::result(serde_json::json!({
                "ok": false,
                "hit": false,
                "error": e.to_string(),
            })),
        },
        "cache_put" => {
            let put_res = if eff.d == "ms" {
                let ms = eff.c.trim().parse::<i64>().unwrap_or(1000).max(1);
                cache::put(&eff.a, &eff.b, ms.milliseconds()).await
            } else {
                let secs = if eff.n > 0 { eff.n } else { 60 };
                cache::put(&eff.a, &eff.b, secs.seconds()).await
            };
            match put_res {
                Ok(()) => EffectOutcome::result(serde_json::json!({ "ok": true })),
                Err(e) => EffectOutcome::result(serde_json::json!({
                    "ok": false,
                    "error": e.to_string(),
                })),
            }
        }
        "cache_forget" => match cache::forget(&eff.a).await {
            Ok(_) => EffectOutcome::result(serde_json::json!({ "ok": true })),
            Err(e) => EffectOutcome::result(serde_json::json!({
                "ok": false,
                "error": e.to_string(),
            })),
        },
        "rate_limit" => {
            let max = eff.n.max(1) as u32;
            let win_secs = eff.c.trim().parse::<i64>().unwrap_or(60).max(1);
            let bucket = format!("page:{}:{client_ip}", eff.b);
            match rate_limit::attempt(&bucket, Limit::per(max, win_secs.seconds())).await {
                Ok(Ok(quota)) => EffectOutcome::result(serde_json::json!({
                    "ok": true,
                    "allowed": true,
                    "limit": quota.limit(),
                    "remaining": quota.remaining(),
                    "retry_after": 0,
                })),
                Ok(Err(too_many)) => EffectOutcome::result(serde_json::json!({
                    "ok": true,
                    "allowed": false,
                    "limit": too_many.limit(),
                    "remaining": 0,
                    "retry_after": too_many.retry_after().as_secs().max(1),
                })),
                Err(e) => EffectOutcome::result(serde_json::json!({
                    "ok": false,
                    "allowed": false,
                    "error": e.to_string(),
                })),
            }
        }
        "storage_put" => {
            let bytes = if eff.c.eq_ignore_ascii_case("base64") {
                match base64::engine::general_purpose::STANDARD.decode(eff.b.trim()) {
                    Ok(b) => b,
                    Err(e) => {
                        return EffectOutcome::result(serde_json::json!({
                            "ok": false,
                            "error": format!("invalid base64: {e}"),
                        }));
                    }
                }
            } else {
                eff.b.into_bytes()
            };
            match storage::disk("page") {
                Ok(disk) => match disk.put(&eff.a, bytes).await {
                    Ok(()) => EffectOutcome::result(serde_json::json!({ "ok": true })),
                    Err(e) => EffectOutcome::result(serde_json::json!({
                        "ok": false,
                        "error": e.to_string(),
                    })),
                },
                Err(e) => EffectOutcome::result(serde_json::json!({
                    "ok": false,
                    "error": e.to_string(),
                })),
            }
        }
        "storage_get" => match storage::disk("page") {
            Ok(disk) => match disk.get(&eff.b).await {
                Ok(bytes) => {
                    let content = if eff.c.eq_ignore_ascii_case("base64") {
                        base64::engine::general_purpose::STANDARD.encode(&bytes)
                    } else {
                        String::from_utf8_lossy(&bytes).into_owned()
                    };
                    EffectOutcome::result(serde_json::json!({
                        "ok": true,
                        "found": true,
                        "size": bytes.len(),
                        "content": content,
                    }))
                }
                Err(_) => EffectOutcome::result(serde_json::json!({
                    "ok": true,
                    "found": false,
                    "size": 0,
                    "content": "",
                })),
            },
            Err(e) => EffectOutcome::result(serde_json::json!({
                "ok": false,
                "found": false,
                "error": e.to_string(),
            })),
        },
        "storage_del" => {
            let path = if eff.b.is_empty() { eff.a } else { eff.b };
            match storage::disk("page") {
                Ok(disk) => match disk.delete(&path).await {
                    Ok(()) => EffectOutcome::result(serde_json::json!({ "ok": true })),
                    Err(e) => EffectOutcome::result(serde_json::json!({
                        "ok": false,
                        "error": e.to_string(),
                    })),
                },
                Err(e) => EffectOutcome::result(serde_json::json!({
                    "ok": false,
                    "error": e.to_string(),
                })),
            }
        }
        "storage_list" => match storage::disk("page") {
            Ok(disk) => match disk.all_files(&eff.b).try_collect::<Vec<String>>().await {
                Ok(mut files) => {
                    files.sort();
                    EffectOutcome::result(serde_json::json!({
                        "ok": true,
                        "files": files,
                        "count": files.len(),
                    }))
                }
                Err(e) => EffectOutcome::result(serde_json::json!({
                    "ok": false,
                    "files": [],
                    "error": e.to_string(),
                })),
            },
            Err(e) => EffectOutcome::result(serde_json::json!({
                "ok": false,
                "files": [],
                "error": e.to_string(),
            })),
        },
        "sse_publish" => {
            let delivered = state.sse_hub.publish(&eff.a, eff.b, eff.c, eff.d);
            EffectOutcome::result(serde_json::json!({
                "ok": true,
                "subscribers": delivered,
            }))
        }
        "ws_broadcast" => {
            let excl = (!eff.c.is_empty()).then_some(eff.c.as_str());
            let delivered = state.ws_hub.broadcast(&eff.a, &eff.b, excl);
            EffectOutcome::result(serde_json::json!({
                "ok": true,
                "delivered": delivered,
            }))
        }
        "ws_send" => {
            let sent = state.ws_hub.send_to(&eff.a, &eff.b);
            EffectOutcome::result(serde_json::json!({
                "ok": sent,
            }))
        }
        "mail" => {
            let mut msg = Message::new().subject(eff.c).text(eff.d);
            if !eff.b.trim().is_empty() {
                msg = msg.reply_to(eff.b.as_str());
            }
            if let Err(e) = mail::to(eff.a.as_str()).send(msg).await {
                tracing::error!(error = %e, "page mail effect failed");
            }
            EffectOutcome::none()
        }
        "mail_rich" => {
            let spec: serde_json::Value = match serde_json::from_str(&eff.c) {
                Ok(v) => v,
                Err(e) => {
                    tracing::error!(error = %e, "mail_rich spec_json parse failed");
                    return EffectOutcome::result(serde_json::json!({
                        "ok": false,
                        "error": format!("invalid mail_rich JSON: {e}"),
                    }));
                }
            };
            let mut msg = Message::new().subject(eff.b);
            if let Some(from) = spec.get("from").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                msg = msg.from(from);
            }
            if let Some(reply_to) = spec
                .get("reply_to")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            {
                msg = msg.reply_to(reply_to);
            }
            if let Some(html) = spec.get("html").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                msg = msg.html(html.to_owned());
            }
            if let Some(text) = spec.get("text").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                msg = msg.text(text.to_owned());
            }
            if let Some(atts) = spec.get("attachments").and_then(|v| v.as_array()) {
                for att in atts {
                    let name = att.get("name").and_then(|v| v.as_str()).unwrap_or("attachment.bin");
                    let content = att.get("content").and_then(|v| v.as_str()).unwrap_or("");
                    let is_b64 = att.get("base64").and_then(|v| v.as_bool()).unwrap_or(false);
                    let bytes = if is_b64 {
                        base64::engine::general_purpose::STANDARD
                            .decode(content.trim())
                            .unwrap_or_default()
                    } else {
                        content.as_bytes().to_vec()
                    };
                    let mut a = Attachment::from_bytes(bytes, name.to_owned());
                    if let Some(mime) = att.get("mime").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                        a = a.content_type(mime.to_owned());
                    }
                    msg = msg.attach(a);
                }
            }
            match mail::to(eff.a.as_str()).send(msg).await {
                Ok(_) => EffectOutcome::result(serde_json::json!({ "ok": true })),
                Err(e) => {
                    tracing::error!(error = %e, "page mail_rich effect failed");
                    EffectOutcome::result(serde_json::json!({ "ok": false, "error": e.to_string() }))
                }
            }
        }
        "queue_push" => {
            let queue = if eff.d.trim().is_empty() {
                "default"
            } else {
                eff.d.trim()
            };
            let max_attempts = if eff.n > 0 { eff.n } else { 3 };
            match push_db_job_in_scope(queue, &eff.a, &eff.b, &eff.c, max_attempts).await {
                Ok(id) => {
                    state.queue_notify.notify_one();
                    EffectOutcome::result(serde_json::json!({ "ok": true, "job_id": id }))
                }
                Err(e) => {
                    tracing::error!(error = %e, "queue_push failed");
                    EffectOutcome::result(serde_json::json!({ "ok": false, "error": e }))
                }
            }
        }
        "enqueue" => {
            let has_page_job_handler = state
                .page_info
                .read()
                .map(|g| g.capabilities.has_handle_job)
                .unwrap_or(false);
            if has_page_job_handler || eff.n > 0 || !eff.d.is_empty() {
                let queue = if eff.d.trim().is_empty() {
                    "default"
                } else {
                    eff.d.trim()
                };
                let max_attempts = if eff.n > 0 { eff.n } else { 3 };
                match push_db_job_in_scope(queue, &eff.a, &eff.b, &eff.c, max_attempts).await {
                    Ok(id) => {
                        state.queue_notify.notify_one();
                        EffectOutcome::result(serde_json::json!({ "ok": true, "job_id": id }))
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "async enqueue failed");
                        EffectOutcome::result(serde_json::json!({ "ok": false, "error": e }))
                    }
                }
            } else {
                let job = NinaEffectJob {
                    job_kind: eff.a,
                    key: eff.b,
                    payload: eff.c,
                };
                if let Err(e) = job.dispatch().await {
                    tracing::error!(error = %e, "laravel queue dispatch failed");
                }
                EffectOutcome::none()
            }
        }
        "page_append" => {
            if let Some(bridge) = &state.bridge {
                if let Err(e) = bridge.table_append(&eff.a, &eff.b, &eff.c, &eff.d).await {
                    tracing::warn!(error = %e, "bridge page_append failed");
                }
            }
            EffectOutcome::none()
        }
        "fed_publish" => {
            if let Err(e) =
                publish_envelope_in_scope(state, &eff.a, &eff.b, &eff.c, &eff.d).await
            {
                tracing::error!(error = %e, castle_id = %eff.a, "fed_publish effect failed");
            }
            EffectOutcome::none()
        }
        other => {
            tracing::warn!(kind = %other, "ignoring unknown Nina web effect");
            EffectOutcome::none()
        }
    }
}

fn format_set_cookie(name: &str, value: &str, path: &str, max_age: i64, flags: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        return String::new();
    }
    let path = if path.trim().is_empty() { "/" } else { path.trim() };
    let flag_parts: Vec<String> = flags
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let is_signed = flag_parts.iter().any(|f| f == "signed");
    let final_val = if is_signed {
        match crypt::encrypt_string(value) {
            Ok(enc) => pct_encode(&format!("{SIGNED_COOKIE_PREFIX}{enc}")),
            Err(_) => return String::new(),
        }
    } else {
        pct_encode(value)
    };
    let mut parts = vec![format!("{name}={final_val}"), format!("Path={path}")];
    if max_age > 0 {
        parts.push(format!("Max-Age={max_age}"));
    }
    for f in &flag_parts {
        match f.as_str() {
            "httponly" => parts.push("HttpOnly".into()),
            "secure" => parts.push("Secure".into()),
            "samesite=lax" => parts.push("SameSite=Lax".into()),
            "samesite=strict" => parts.push("SameSite=Strict".into()),
            "samesite=none" => parts.push("SameSite=None".into()),
            _ => {}
        }
    }
    parts.join("; ")
}

fn parse_json_params(raw: &str) -> Vec<serde_json::Value> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    match serde_json::from_str::<serde_json::Value>(trimmed) {
        Ok(serde_json::Value::Array(arr)) => arr,
        Ok(single) => vec![single],
        Err(_) => Vec::new(),
    }
}

async fn run_sqlite_select(
    sql: &str,
    params: &[serde_json::Value],
) -> Result<Vec<serde_json::Map<String, serde_json::Value>>, String> {
    let conn = db::default_connection_for::<Sqlite>().map_err(|e| e.to_string())?;
    let mut q = conn.query(AssertSqlSafe(sql.to_owned()));
    for p in params {
        q = bind_json_param(q, p);
    }
    let rows = q.select().await.map_err(|e| e.to_string())?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let mut obj = serde_json::Map::with_capacity(row.len());
        for col in row.columns() {
            let idx = col.ordinal();
            let val = decode_sqlite_cell(&row, idx);
            obj.insert(col.name().to_owned(), val);
        }
        out.push(obj);
    }
    Ok(out)
}

async fn run_sqlite_exec(sql: &str, params: &[serde_json::Value]) -> Result<(u64, i64), String> {
    let conn = db::default_connection_for::<Sqlite>().map_err(|e| e.to_string())?;
    let mut q = conn.query(AssertSqlSafe(sql.to_owned()));
    for p in params {
        q = bind_json_param(q, p);
    }
    let res = q.statement().await.map_err(|e| e.to_string())?;
    Ok((res.rows_affected(), res.last_insert_rowid()))
}

fn bind_json_param<'c>(
    q: db::Query<'c, Sqlite>,
    p: &serde_json::Value,
) -> db::Query<'c, Sqlite> {
    match p {
        serde_json::Value::Null => q.bind(Option::<String>::None),
        serde_json::Value::Bool(b) => q.bind(if *b { 1i64 } else { 0i64 }),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                q.bind(i)
            } else if let Some(f) = n.as_f64() {
                q.bind(f)
            } else {
                q.bind(n.to_string())
            }
        }
        serde_json::Value::String(s) => q.bind(s.clone()),
        other => q.bind(other.to_string()),
    }
}

fn decode_sqlite_cell(row: &db::sqlx::sqlite::SqliteRow, idx: usize) -> serde_json::Value {
    let Ok(raw) = row.try_get_raw(idx) else {
        return serde_json::Value::Null;
    };
    if raw.is_null() {
        return serde_json::Value::Null;
    }
    let ty = raw.type_info().name().to_ascii_uppercase();
    if ty.contains("INT") {
        if let Ok(i) = row.try_get::<i64, _>(idx) {
            return serde_json::Value::Number(i.into());
        }
    } else if ty.contains("REAL") || ty.contains("FLOAT") || ty.contains("DOUB") {
        if let Ok(f) = row.try_get::<f64, _>(idx) {
            return serde_json::Number::from_f64(f)
                .map(serde_json::Value::Number)
                .unwrap_or(serde_json::Value::Null);
        }
    } else if ty.contains("BLOB") {
        if let Ok(bytes) = row.try_get::<Vec<u8>, _>(idx) {
            return serde_json::Value::String(
                base64::engine::general_purpose::STANDARD.encode(bytes),
            );
        }
    }
    if let Ok(s) = row.try_get::<String, _>(idx) {
        return serde_json::Value::String(s);
    }
    if let Ok(i) = row.try_get::<i64, _>(idx) {
        return serde_json::Value::Number(i.into());
    }
    if let Ok(f) = row.try_get::<f64, _>(idx) {
        return serde_json::Number::from_f64(f)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null);
    }
    if let Ok(bytes) = row.try_get::<Vec<u8>, _>(idx) {
        return serde_json::Value::String(
            base64::engine::general_purpose::STANDARD.encode(bytes),
        );
    }
    serde_json::Value::Null
}

/// Exact transactional waitlist semantics matching `vannevar/worker/index.js`:
/// - Missing rate-limit salt fails closed (`error`) before writing or sending.
/// - Daily salted IP hash rate limit (`hits` table, raw IP never stored).
/// - Single atomic SQLite transaction writes `hits`, `waitlist` upsert, and `queued` notification.
/// - Optional keyed write-back to a live Nina page via `thin` bridge.
/// - Atomic claim (`queued` → `sending`) ensures at-most-one email attempt per address.
async fn run_waitlist_submit(
    state: &HostState,
    client_ip: &str,
    email: &str,
    persona: &str,
    wants: &str,
    source: &str,
    daily_limit: i64,
) -> &'static str {
    let salt = state
        .rate_limit_salt
        .read()
        .ok()
        .and_then(|g| g.clone())
        .filter(|s| !s.is_empty());
    let Some(salt) = salt else {
        return "error";
    };

    let day = utc_day_string();
    let who = sha256_hex(&format!("{day}\n{client_ip}\n{salt}"));

    let seen: i64 = match db::query!("SELECT count(*) AS n FROM hits WHERE who = {who}")
        .select_one()
        .await
    {
        Ok(Some(row)) => row.try_get::<i64>("n").unwrap_or(0),
        Ok(None) => 0,
        Err(_) => return "error",
    };
    if seen >= daily_limit {
        return "busy";
    }

    let now = unix_ms();
    let email_owned = email.to_owned();
    let persona_owned = persona.to_owned();
    let wants_owned = wants.to_owned();
    let source_owned = source.to_owned();
    let day_owned = day.clone();
    let who_owned = who.clone();

    let tx_result = db::transaction(async move |tx| {
        db::query!(tx, "DELETE FROM hits WHERE day < {day_owned}")
            .delete()
            .await?;
        db::query!(
            tx,
            "INSERT INTO hits (who, day) VALUES ({who_owned}, {day_owned})"
        )
        .insert()
        .await?;
        db::query!(
            tx,
            "INSERT INTO waitlist (email, created_at, source, persona, wants)
             VALUES ({email_owned}, {now}, {source_owned}, {persona_owned}, {wants_owned})
             ON CONFLICT(email) DO UPDATE SET
               persona = CASE WHEN excluded.persona != '' THEN excluded.persona ELSE waitlist.persona END,
               wants = CASE WHEN excluded.wants != '' THEN excluded.wants ELSE waitlist.wants END"
        )
        .insert()
        .await?;
        db::query!(
            tx,
            "INSERT INTO waitlist_notifications (email, state, updated_at)
             VALUES ({email_owned}, 'queued', {now})
             ON CONFLICT(email) DO NOTHING"
        )
        .insert()
        .await?;
        Ok(())
    })
    .await;

    if tx_result.is_err() {
        return "error";
    }

    // Optional live write-back to a Nina page data card (keyed idempotently).
    if let Some(bridge) = &state.bridge {
        if let (Some(page), Some(card)) = (
            bridge.config().waitlist_page.as_deref(),
            bridge.config().waitlist_card.as_deref(),
        ) {
            let ts = now.to_string();
            let row = csv_row(&[email, &ts, source, persona, wants]);
            let key = format!("waitlist:{email}:{now}");
            if let Err(e) = bridge.table_append(page, card, &row, &key).await {
                tracing::warn!(error = %e, "waitlist bridge write-back failed (SQLite copy is durable)");
            }
        }
    }

    // Notification phase: read current config; missing config leaves `queued` -> `saved`.
    let mail_cfg = state
        .mail_cfg
        .read()
        .ok()
        .map(|g| g.clone())
        .unwrap_or_default();
    let (Some(form_to), Some(form_from)) = (
        mail_cfg.form_to.filter(|s| valid_simple_email(s)),
        mail_cfg.form_from.filter(|s| valid_simple_email(s)),
    ) else {
        return "saved";
    };

    let claim_time = unix_ms();
    let claimed = match db::query!(
        "UPDATE waitlist_notifications SET state = 'sending', updated_at = {claim_time}
         WHERE email = {email} AND state = 'queued' RETURNING email"
    )
    .select_one()
    .await
    {
        Ok(r) => r.is_some(),
        Err(_) => return "saved",
    };

    if claimed {
        let row = match db::query!(
            "SELECT email, persona, wants FROM waitlist WHERE email = {email}"
        )
        .select_one()
        .await
        {
            Ok(Some(r)) => r,
            _ => return "saved",
        };
        let r_email: String = row.try_get("email").unwrap_or_default();
        let r_persona: String = row.try_get("persona").unwrap_or_default();
        let r_wants: String = row.try_get("wants").unwrap_or_default();

        let body = format!(
            "A person joined the Vannevar Write waitlist.\n\nEmail: {r_email}\nI am: {}\nWhat I want to make:\n{}\n",
            if r_persona.is_empty() {
                "(not supplied)"
            } else {
                r_persona.as_str()
            },
            if r_wants.is_empty() {
                "(not supplied)"
            } else {
                r_wants.as_str()
            }
        );

        let message = Message::new()
            .from(form_from.as_str())
            .reply_to(r_email.as_str())
            .subject("Vannevar Write waitlist")
            .text(body);

        let send_res = mail::to(form_to.as_str()).send(message).await;
        let done_time = unix_ms();
        match send_res {
            Ok(_) => {
                if db::query!(
                    "UPDATE waitlist_notifications SET state = 'sent', updated_at = {done_time} WHERE email = {email}"
                )
                .update()
                .await
                .is_err()
                {
                    return "saved";
                }
            }
            Err(_) => {
                let _ = db::query!(
                    "UPDATE waitlist_notifications SET state = 'failed', updated_at = {done_time} WHERE email = {email}"
                )
                .update()
                .await;
                return "saved";
            }
        }
    }

    match db::query!("SELECT state FROM waitlist_notifications WHERE email = {email}")
        .select_one()
        .await
    {
        Ok(Some(row)) => {
            let st: String = row.try_get("state").unwrap_or_default();
            if st == "sent" {
                "joined"
            } else {
                "saved"
            }
        }
        _ => "saved",
    }
}

fn build_http_response(
    r: WebResp,
    extra_headers: &[(String, String)],
    extra_cookies: &[String],
) -> Response {
    let status = StatusCode::from_u16(r.status.clamp(100, 599) as u16)
        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    let mut resp = Response::new(r.body).with_status(status);
    if !r.content_type.is_empty() {
        resp = resp.with_header("content-type", r.content_type);
    }
    if !r.location.is_empty() {
        resp = resp.with_header("location", r.location);
    }
    if !r.allow.is_empty() {
        resp = resp.with_header("allow", r.allow);
    }
    for (k, v) in extra_headers {
        if let (Ok(name), Ok(val)) = (
            laravel::http::header::HeaderName::from_bytes(k.as_bytes()),
            laravel::http::HeaderValue::from_str(v),
        ) {
            resp.headers_mut().append(name, val);
        }
    }
    for sc in extra_cookies {
        if let Ok(val) = laravel::http::HeaderValue::from_str(sc) {
            resp.headers_mut()
                .append(laravel::http::header::SET_COOKIE, val);
        }
    }
    resp
}

fn valid_simple_email(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && local.len() <= 64
        && domain.len() <= 251
        && domain.contains('.')
        && !s.bytes().any(|b| b <= 32 || b == 127 || b"<>\"\\".contains(&b))
}

fn sha256_hex(input: &str) -> String {
    let digest = Sha256::digest(input.as_bytes());
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn unix_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn utc_day_string() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    // Civil date from Unix days (Howard Hinnant algorithm).
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

fn form_urlencoded_body(fields: &[(&str, &str)]) -> String {
    fields
        .iter()
        .map(|(k, v)| format!("{}={}", pct_encode(k), pct_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

fn form_urlencoded_parse(bytes: &[u8]) -> Vec<(String, String)> {
    let Ok(text) = std::str::from_utf8(bytes) else {
        return Vec::new();
    };
    text.split('&')
        .filter(|part| !part.is_empty())
        .map(|part| match part.split_once('=') {
            Some((k, v)) => (pct_decode(k), pct_decode(v)),
            None => (pct_decode(part), String::new()),
        })
        .collect()
}

fn pct_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                    continue;
                }
                out.push(b'%');
                i += 1;
            }
            other => {
                out.push(other);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

// ── Castle Federation (`nina-fed/2-pq`) handlers & SQLite helpers ───────────

async fn fed_manifest_handler() -> Response {
    let Ok(state) = laravel::resolve::<HostState>().await else {
        return Response::new("Internal error.\n").with_status(StatusCode::INTERNAL_SERVER_ERROR);
    };
    let manifest = state
        .fed
        .read()
        .ok()
        .and_then(|g| g.as_ref().map(FedIdentity::manifest));
    match manifest {
        Some(m) => Response::new(Json(m)).with_status(StatusCode::OK),
        None => Response::new("Federation disabled.\n").with_status(StatusCode::NOT_FOUND),
    }
}

async fn fed_join_handler(request: Request) -> Response {
    let Ok(state) = laravel::resolve::<HostState>().await else {
        return Response::new("Internal error.\n").with_status(StatusCode::INTERNAL_SERVER_ERROR);
    };
    let Some(origin) = state.fed.read().ok().and_then(|g| g.clone()) else {
        return Response::new("Federation disabled.\n").with_status(StatusCode::NOT_FOUND);
    };
    let Some(body) = request.content() else {
        return Response::new("Missing JSON body.\n").with_status(StatusCode::BAD_REQUEST);
    };
    let join_req: CastleJoinRequest = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => {
            return Response::new(format!("Invalid join request: {e}\n"))
                .with_status(StatusCode::BAD_REQUEST);
        }
    };

    let now = unix_ms();
    if let Err(err) = join_req.verify(&origin.verifying_key(), now) {
        return Response::new(format!("Join refused: {err}\n")).with_status(StatusCode::FORBIDDEN);
    }

    let castle_id = join_req.invite.castle_id.clone();
    let exists = db::query!("SELECT castle_id FROM fed_castles WHERE castle_id = {castle_id}")
        .select_one()
        .await
        .ok()
        .flatten()
        .is_some();
    if !exists {
        return Response::new("Unknown castle.\n").with_status(StatusCode::NOT_FOUND);
    }

    if let Err(e) = upsert_peer_in_scope(&join_req.member_manifest, now).await {
        tracing::error!(error = %e, "fed_join upsert peer failed");
        return Response::new("Storage error.\n").with_status(StatusCode::INTERNAL_SERVER_ERROR);
    }

    let member_host = join_req.member_manifest.host.clone();
    let role = join_req.invite.role.as_str().to_owned();
    if let Err(e) = db::query!(
        "INSERT INTO fed_members (castle_id, member_host, role, status, added_at, updated_at)
         VALUES ({castle_id}, {member_host}, {role}, 'active', {now}, {now})
         ON CONFLICT(castle_id, member_host) DO UPDATE SET
           role = excluded.role,
           status = 'active',
           updated_at = excluded.updated_at"
    )
    .insert()
    .await
    {
        tracing::error!(error = %e, "fed_join upsert member failed");
        return Response::new("Storage error.\n").with_status(StatusCode::INTERNAL_SERVER_ERROR);
    }

    Response::new(Json(serde_json::json!({
        "ok": true,
        "castle_id": castle_id,
        "member_host": member_host,
        "role": role,
    })))
    .with_status(StatusCode::OK)
}

async fn fed_inbox_handler(request: Request) -> Response {
    let Ok(state) = laravel::resolve::<HostState>().await else {
        return Response::new("Internal error.\n").with_status(StatusCode::INTERNAL_SERVER_ERROR);
    };
    if state.fed.read().ok().and_then(|g| g.clone()).is_none() {
        return Response::new("Federation disabled.\n").with_status(StatusCode::NOT_FOUND);
    }
    let Some(body) = request.content() else {
        return Response::new("Missing JSON body.\n").with_status(StatusCode::BAD_REQUEST);
    };
    let env: FedEnvelope = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => {
            return Response::new(format!("Invalid envelope: {e}\n"))
                .with_status(StatusCode::BAD_REQUEST);
        }
    };

    // Validate host-qualified page address on `page_announce` envelopes.
    if env.kind == "page_announce" {
        let valid_page = serde_json::from_str::<serde_json::Value>(&env.payload_json)
            .ok()
            .and_then(|v| v.get("page").and_then(|p| p.as_str()).map(str::to_owned))
            .and_then(|raw| QualifiedPageName::parse(&raw).ok())
            .is_some();
        if !valid_page {
            return Response::new("page_announce requires host/person_id/name.\n")
                .with_status(StatusCode::BAD_REQUEST);
        }
    }

    // Look up pinned hybrid verifying key (Ed25519 + ML-DSA-65) for sender_host.
    let sender_host = env.sender_host.clone();
    let sender_vk = match load_peer_verifying_key_in_scope(&sender_host).await {
        Ok(Some(vk)) => vk,
        Ok(None) => {
            return Response::new("Unknown federated peer.\n").with_status(StatusCode::FORBIDDEN);
        }
        Err(_) => {
            return Response::new("Storage error.\n")
                .with_status(StatusCode::INTERNAL_SERVER_ERROR);
        }
    };

    // Verify BOTH Ed25519 and FIPS 204 ML-DSA-65 signatures before checking anything else.
    if let Err(err) = env.verify(&sender_vk) {
        return Response::new(format!("Invalid signature: {err}\n"))
            .with_status(StatusCode::UNAUTHORIZED);
    }

    // Check active Castle membership & write role.
    let castle_id = env.castle_id.clone();
    let member_row = match db::query!(
        "SELECT role, status FROM fed_members WHERE castle_id = {castle_id} AND member_host = {sender_host}"
    )
    .select_one()
    .await
    {
        Ok(Some(r)) => r,
        Ok(None) => {
            return Response::new("Sender is not a member of this castle.\n")
                .with_status(StatusCode::FORBIDDEN);
        }
        Err(_) => {
            return Response::new("Storage error.\n")
                .with_status(StatusCode::INTERNAL_SERVER_ERROR);
        }
    };
    let role_str: String = member_row.try_get("role").unwrap_or_default();
    let status_str: String = member_row.try_get("status").unwrap_or_default();
    let role = CastleRole::parse(&role_str).unwrap_or(CastleRole::Read);
    if status_str != "active" || !role.can_write() {
        return Response::new("Sender membership is revoked or read-only.\n")
            .with_status(StatusCode::FORBIDDEN);
    }

    // Idempotent deduplication by envelope_id.
    let env_id = env.envelope_id.clone();
    let dup = db::query!("SELECT envelope_id FROM fed_envelopes WHERE envelope_id = {env_id}")
        .select_one()
        .await
        .ok()
        .flatten()
        .is_some();
    if dup {
        return Response::new(Json(serde_json::json!({
            "ok": true,
            "duplicate": true,
            "envelope_id": env_id,
        })))
        .with_status(StatusCode::OK);
    }

    let now = unix_ms();
    let content_hash = env.content_hash();
    let seq = env.seq;
    let prev_hash = env.prev_hash.clone();
    let sender_person_id = env.sender_person_id.clone();
    let kind = env.kind.clone();
    let payload_json = env.payload_json.clone();
    let sent_at = env.sent_at;
    let Ok(signature_json) = serde_json::to_string(&env.signature) else {
        return Response::new("Signature encode error.\n")
            .with_status(StatusCode::INTERNAL_SERVER_ERROR);
    };

    if let Err(e) = db::query!(
        "INSERT INTO fed_envelopes
         (envelope_id, castle_id, seq, prev_hash, content_hash, sender_host, sender_person_id, kind, payload_json, sent_at, signature_json, received_at)
         VALUES ({env_id}, {castle_id}, {seq}, {prev_hash}, {content_hash}, {sender_host}, {sender_person_id}, {kind}, {payload_json}, {sent_at}, {signature_json}, {now})"
    )
    .insert()
    .await
    {
        tracing::error!(error = %e, "fed_inbox insert envelope failed");
        return Response::new("Storage error.\n").with_status(StatusCode::INTERNAL_SERVER_ERROR);
    }

    // If the origin host revoked a member, enforce it locally immediately.
    if kind == "castle_revoke" {
        let is_origin = db::query!(
            "SELECT origin_host FROM fed_castles WHERE castle_id = {castle_id}"
        )
        .select_one()
        .await
        .ok()
        .flatten()
        .and_then(|r| r.try_get::<String>("origin_host").ok())
        .is_some_and(|origin| origin == sender_host);

        if is_origin {
            if let Some(target_member) = serde_json::from_str::<serde_json::Value>(&payload_json)
                .ok()
                .and_then(|v| v.get("member_host").and_then(|m| m.as_str()).map(str::to_owned))
            {
                let _ = db::query!(
                    "UPDATE fed_members SET status = 'revoked', updated_at = {now}
                     WHERE castle_id = {castle_id} AND member_host = {target_member}"
                )
                .update()
                .await;
            }
        }
    }

    Response::new(Json(serde_json::json!({
        "ok": true,
        "duplicate": false,
        "envelope_id": env_id,
    })))
    .with_status(StatusCode::OK)
}

async fn fed_castle_log_handler(Params(slug): Params<String>, request: Request) -> Response {
    let Ok(state) = laravel::resolve::<HostState>().await else {
        return Response::new("Internal error.\n").with_status(StatusCode::INTERNAL_SERVER_ERROR);
    };
    let Some(me) = state.fed.read().ok().and_then(|g| g.clone()) else {
        return Response::new("Federation disabled.\n").with_status(StatusCode::NOT_FOUND);
    };
    let castle_id = format!("{}/{slug}", me.host);

    let after_seq = request
        .uri()
        .query()
        .and_then(|q| {
            q.split('&').find_map(|pair| {
                let (k, v) = pair.split_once('=')?;
                (k == "after").then(|| v.parse::<i64>().ok()).flatten()
            })
        })
        .unwrap_or(0);

    let Some(auth_raw) = request.header("x-nina-fed-auth") else {
        return Response::new("Missing X-Nina-Fed-Auth header.\n")
            .with_status(StatusCode::UNAUTHORIZED);
    };
    let auth = match PullAuth::parse_header(auth_raw) {
        Ok(a) => a,
        Err(e) => {
            return Response::new(format!("{e}\n")).with_status(StatusCode::UNAUTHORIZED);
        }
    };

    let member_host = auth.member_host.clone();
    let member_vk = match load_peer_verifying_key_in_scope(&member_host).await {
        Ok(Some(vk)) => vk,
        Ok(None) => {
            return Response::new("Unknown peer.\n").with_status(StatusCode::FORBIDDEN);
        }
        Err(_) => {
            return Response::new("Storage error.\n")
                .with_status(StatusCode::INTERNAL_SERVER_ERROR);
        }
    };
    if let Err(err) = auth.verify(&member_vk, &castle_id, after_seq, unix_ms()) {
        return Response::new(format!("{err}\n")).with_status(StatusCode::UNAUTHORIZED);
    }

    let active = db::query!(
        "SELECT status FROM fed_members WHERE castle_id = {castle_id} AND member_host = {member_host}"
    )
    .select_one()
    .await
    .ok()
    .flatten()
    .and_then(|r| r.try_get::<String>("status").ok())
    .is_some_and(|s| s == "active");
    if !active {
        return Response::new("Not an active member of this castle.\n")
            .with_status(StatusCode::FORBIDDEN);
    }

    match load_castle_log_in_scope(&castle_id, after_seq).await {
        Ok(envelopes) => Response::new(Json(serde_json::json!({
            "castle_id": castle_id,
            "after": after_seq,
            "envelopes": envelopes,
        })))
        .with_status(StatusCode::OK),
        Err(e) => Response::new(format!("Storage error: {e}\n"))
            .with_status(StatusCode::INTERNAL_SERVER_ERROR),
    }
}

async fn load_peer_verifying_key_in_scope(
    host: &str,
) -> Result<Option<HybridVerifyingKey>, String> {
    let host_owned = host.to_owned();
    let row = db::query!(
        "SELECT signing_key_ed25519_b64, signing_key_ml_dsa_65_b64 FROM fed_peers WHERE host = {host_owned}"
    )
    .select_one()
    .await
    .map_err(|e| e.to_string())?;
    Ok(row.map(|r| HybridVerifyingKey {
        ed25519_b64: r.try_get("signing_key_ed25519_b64").unwrap_or_default(),
        ml_dsa_65_b64: r.try_get("signing_key_ml_dsa_65_b64").unwrap_or_default(),
    }))
}

async fn upsert_peer_in_scope(manifest: &FedManifest, now: i64) -> laravel::Result<()> {
    let host = manifest.host.clone();
    let display_name = manifest.display_name.clone();
    let base_url = manifest
        .inbox_url
        .strip_suffix("/_fed/v1/inbox")
        .unwrap_or(&manifest.inbox_url)
        .to_owned();
    let inbox_url = manifest.inbox_url.clone();
    let ed_b64 = manifest.signing_key.ed25519_b64.clone();
    let ml_b64 = manifest.signing_key.ml_dsa_65_b64.clone();
    let kem_b64 = manifest.kem_xwing_b64.clone();
    let keeper_endpoint = manifest.keeper_endpoint.clone().unwrap_or_default();

    db::query!(
        "INSERT INTO fed_peers (host, display_name, base_url, inbox_url, signing_key_ed25519_b64, signing_key_ml_dsa_65_b64, kem_xwing_b64, keeper_endpoint, updated_at)
         VALUES ({host}, {display_name}, {base_url}, {inbox_url}, {ed_b64}, {ml_b64}, {kem_b64}, {keeper_endpoint}, {now})
         ON CONFLICT(host) DO UPDATE SET
           display_name = excluded.display_name,
           base_url = excluded.base_url,
           inbox_url = excluded.inbox_url,
           signing_key_ed25519_b64 = excluded.signing_key_ed25519_b64,
           signing_key_ml_dsa_65_b64 = excluded.signing_key_ml_dsa_65_b64,
           kem_xwing_b64 = excluded.kem_xwing_b64,
           keeper_endpoint = excluded.keeper_endpoint,
           updated_at = excluded.updated_at"
    )
    .insert()
    .await?;
    Ok(())
}

async fn publish_envelope_in_scope(
    state: &HostState,
    castle_id: &str,
    sender_person_id: &str,
    kind: &str,
    payload_json: &str,
) -> Result<FedEnvelope, String> {
    let me = state
        .fed
        .read()
        .ok()
        .and_then(|g| g.clone())
        .ok_or_else(|| "federation identity is not configured".to_owned())?;

    if kind == "page_announce" {
        let valid_page = serde_json::from_str::<serde_json::Value>(payload_json)
            .ok()
            .and_then(|v| v.get("page").and_then(|p| p.as_str()).map(str::to_owned))
            .and_then(|raw| QualifiedPageName::parse(&raw).ok())
            .is_some();
        if !valid_page {
            return Err("page_announce payload must carry qualified `page`: host/person_id/name".into());
        }
    }

    let tip = db::query!(
        "SELECT seq, content_hash FROM fed_envelopes WHERE castle_id = {castle_id} ORDER BY seq DESC LIMIT 1"
    )
    .select_one()
    .await
    .map_err(|e| e.to_string())?;

    let (next_seq, prev_hash) = match tip {
        Some(row) => (
            row.try_get::<i64>("seq").unwrap_or(0) + 1,
            row.try_get::<String>("content_hash").unwrap_or_default(),
        ),
        None => (1, String::new()),
    };

    let now = unix_ms();
    let env = FedEnvelope::sign(
        &me,
        castle_id,
        sender_person_id,
        kind,
        payload_json,
        next_seq,
        prev_hash,
        now,
    )?;

    let env_id = env.envelope_id.clone();
    let content_hash = env.content_hash();
    let sender_host = env.sender_host.clone();
    let signature_json = serde_json::to_string(&env.signature).map_err(|e| e.to_string())?;

    db::query!(
        "INSERT INTO fed_envelopes
         (envelope_id, castle_id, seq, prev_hash, content_hash, sender_host, sender_person_id, kind, payload_json, sent_at, signature_json, received_at)
         VALUES ({env_id}, {castle_id}, {next_seq}, {env.prev_hash}, {content_hash}, {sender_host}, {sender_person_id}, {kind}, {payload_json}, {now}, {signature_json}, {now})"
    )
    .insert()
    .await
    .map_err(|e| e.to_string())?;

    // Fan out to every active remote peer in this Castle via durable Laravel Queue.
    let targets = db::query!(
        "SELECT m.member_host, p.inbox_url
         FROM fed_members m
         JOIN fed_peers p ON p.host = m.member_host
         WHERE m.castle_id = {castle_id}
           AND m.status = 'active'
           AND m.member_host != {sender_host}"
    )
    .select()
    .await
    .map_err(|e| e.to_string())?;

    let envelope_json = serde_json::to_string(&env).map_err(|e| e.to_string())?;
    for row in targets {
        let target_host: String = row.try_get("member_host").unwrap_or_default();
        let inbox_url: String = row.try_get("inbox_url").unwrap_or_default();
        db::query!(
            "INSERT INTO fed_deliveries (envelope_id, target_host, state, attempts, last_error, updated_at)
             VALUES ({env_id}, {target_host}, 'queued', 0, '', {now})
             ON CONFLICT(envelope_id, target_host) DO NOTHING"
        )
        .insert()
        .await
        .map_err(|e| e.to_string())?;

        let job = FedDeliverJob {
            envelope_id: env_id.clone(),
            target_host,
            inbox_url,
            envelope_json: envelope_json.clone(),
        };
        job.dispatch().await.map_err(|e| e.to_string())?;
    }

    Ok(env)
}

async fn load_castle_log_in_scope(castle_id: &str, after_seq: i64) -> Result<Vec<FedEnvelope>, String> {
    let rows = db::query!(
        "SELECT envelope_id, castle_id, seq, prev_hash, sender_host, sender_person_id, kind, payload_json, sent_at, signature_json
         FROM fed_envelopes
         WHERE castle_id = {castle_id} AND seq > {after_seq}
         ORDER BY seq ASC, received_at ASC"
    )
    .select()
    .await
    .map_err(|e| e.to_string())?;

    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let sig_raw: String = row.try_get("signature_json").unwrap_or_default();
        let signature: HybridSignature = serde_json::from_str(&sig_raw)
            .map_err(|e| format!("corrupt hybrid signature in fed_envelopes: {e}"))?;
        out.push(FedEnvelope {
            envelope_id: row.try_get("envelope_id").unwrap_or_default(),
            castle_id: row.try_get("castle_id").unwrap_or_default(),
            seq: row.try_get("seq").unwrap_or(0),
            prev_hash: row.try_get("prev_hash").unwrap_or_default(),
            sender_host: row.try_get("sender_host").unwrap_or_default(),
            sender_person_id: row.try_get("sender_person_id").unwrap_or_default(),
            kind: row.try_get("kind").unwrap_or_default(),
            payload_json: row.try_get("payload_json").unwrap_or_default(),
            sent_at: row.try_get("sent_at").unwrap_or(0),
            signature,
        });
    }
    Ok(out)
}

// ── Production SQLite DB Queue Worker & Cron Scheduler ──────────────────────

async fn push_db_job_in_scope(
    queue: &str,
    job_kind: &str,
    job_key: &str,
    payload: &str,
    max_attempts: i64,
) -> Result<i64, String> {
    let now = unix_ms();
    let max_a = max_attempts.max(1);
    let conn = db::default_connection_for::<Sqlite>().map_err(|e| e.to_string())?;
    let res = conn
        .query(
            "INSERT INTO nina_jobs (queue, job_kind, job_key, payload, status, attempts, max_attempts, available_at, created_at, updated_at)
             VALUES (?, ?, ?, ?, 'pending', 0, ?, ?, ?, ?)",
        )
        .bind(queue.to_owned())
        .bind(job_kind.to_owned())
        .bind(job_key.to_owned())
        .bind(payload.to_owned())
        .bind(max_a)
        .bind(now)
        .bind(now)
        .bind(now)
        .statement()
        .await
        .map_err(|e| e.to_string())?;
    Ok(res.last_insert_rowid())
}

fn spawn_db_queue_worker(
    app: Application,
    state: HostState,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            if *shutdown.borrow() {
                break;
            }
            let state_c = state.clone();
            let worked = app
                .scope(async move || process_one_queued_job_in_scope(&state_c).await)
                .await
                .unwrap_or(false);
            if worked {
                // Immediately check for another ready job before sleeping.
                continue;
            }
            tokio::select! {
                _ = shutdown.changed() => break,
                _ = state.queue_notify.notified() => {}
                _ = tokio::time::sleep(std::time::Duration::from_millis(30)) => {}
            }
        }
    })
}

fn next_job_lease_token(now: i64) -> String {
    static LEASE_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = LEASE_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("lease-{now}-{seq}-{}", generate_random_hex_16())
}

async fn process_one_queued_job_in_scope(state: &HostState) -> Result<bool, String> {
    let now = unix_ms();
    let lease_ms = state.queue_lease_ms.max(50) as i64;
    let stale_cutoff = now.saturating_sub(lease_ms);

    // 1. Dead-letter any expired `running` job that has already reached `max_attempts`,
    //    guarded by an atomic ownership check on `lease_token` so concurrent workers
    //    never duplicate dead-letter entries.
    let expired_exhausted = db::query!(
        "SELECT id, queue, job_kind, job_key, payload, attempts, lease_token
         FROM nina_jobs
         WHERE status = 'running'
           AND attempts >= max_attempts
           AND (
               (lease_expires_at IS NOT NULL AND lease_expires_at <= {now})
               OR (lease_expires_at IS NULL AND reserved_at IS NOT NULL AND reserved_at <= {stale_cutoff})
           )
         ORDER BY id ASC
         LIMIT 8"
    )
    .select()
    .await
    .map_err(|e| e.to_string())?;

    for row in expired_exhausted {
        let id: i64 = row.try_get("id").unwrap_or(0);
        let queue: String = row.try_get("queue").unwrap_or_default();
        let job_kind: String = row.try_get("job_kind").unwrap_or_default();
        let job_key: String = row.try_get("job_key").unwrap_or_default();
        let payload: String = row.try_get("payload").unwrap_or_default();
        let attempts: i64 = row.try_get("attempts").unwrap_or(1);
        let old_token: String = row.try_get("lease_token").unwrap_or_default();
        let err_msg = "worker lease expired after max attempts".to_owned();

        let transitioned = db::query!(
            "UPDATE nina_jobs
             SET status = 'failed', lease_token = '', lease_expires_at = NULL,
                 last_error = {err_msg}, updated_at = {now}
             WHERE id = {id} AND status = 'running' AND lease_token = {old_token}
             RETURNING id"
        )
        .select_one()
        .await
        .map_err(|e| e.to_string())?;

        if transitioned.is_some() {
            db::query!(
                "INSERT INTO nina_failed_jobs (original_job_id, queue, job_kind, job_key, payload, attempts, error, failed_at)
                 VALUES ({id}, {queue}, {job_kind}, {job_key}, {payload}, {attempts}, {err_msg}, {now})"
            )
            .insert()
            .await
            .map_err(|e| e.to_string())?;
        }
    }

    // 2. Select next ready `pending` job OR expired-lease `running` job eligible for reclaim.
    let candidate = db::query!(
        "SELECT id, queue, job_kind, job_key, payload, attempts, max_attempts, status, lease_token
         FROM nina_jobs
         WHERE (status = 'pending' AND available_at <= {now})
            OR (status = 'running' AND attempts < max_attempts
                AND (
                    (lease_expires_at IS NOT NULL AND lease_expires_at <= {now})
                    OR (lease_expires_at IS NULL AND reserved_at IS NOT NULL AND reserved_at <= {stale_cutoff})
                ))
         ORDER BY id ASC
         LIMIT 1"
    )
    .select_one()
    .await
    .map_err(|e| e.to_string())?;

    let Some(row) = candidate else {
        return Ok(false);
    };

    let id: i64 = row.try_get("id").unwrap_or(0);
    let queue: String = row.try_get("queue").unwrap_or_default();
    let job_kind: String = row.try_get("job_kind").unwrap_or_default();
    let job_key: String = row.try_get("job_key").unwrap_or_default();
    let payload: String = row.try_get("payload").unwrap_or_default();
    let prev_attempts: i64 = row.try_get("attempts").unwrap_or(0);
    let max_attempts: i64 = row.try_get("max_attempts").unwrap_or(3).max(1);
    let cand_status: String = row.try_get("status").unwrap_or_default();
    let old_lease_token: String = row.try_get("lease_token").unwrap_or_default();

    let new_lease_token = next_job_lease_token(now);
    let lease_expires_at = now.saturating_add(lease_ms);

    // 3. Atomically claim (or reclaim expired lease) with optimistic ownership check.
    let claimed = if cand_status == "pending" {
        db::query!(
            "UPDATE nina_jobs
             SET status = 'running', attempts = attempts + 1, reserved_at = {now},
                 lease_token = {new_lease_token}, lease_expires_at = {lease_expires_at},
                 updated_at = {now}
             WHERE id = {id} AND status = 'pending'
             RETURNING attempts"
        )
        .select_one()
        .await
        .map_err(|e| e.to_string())?
    } else {
        db::query!(
            "UPDATE nina_jobs
             SET status = 'running', attempts = attempts + 1, reserved_at = {now},
                 lease_token = {new_lease_token}, lease_expires_at = {lease_expires_at},
                 last_error = 'reclaimed after expired worker lease', updated_at = {now}
             WHERE id = {id}
               AND status = 'running'
               AND lease_token = {old_lease_token}
               AND attempts < max_attempts
               AND (
                   (lease_expires_at IS NOT NULL AND lease_expires_at <= {now})
                   OR (lease_expires_at IS NULL AND reserved_at IS NOT NULL AND reserved_at <= {stale_cutoff})
               )
             RETURNING attempts"
        )
        .select_one()
        .await
        .map_err(|e| e.to_string())?
    };

    let Some(claimed_row) = claimed else {
        return Ok(false);
    };
    let attempt: i64 = claimed_row.try_get("attempts").unwrap_or(prev_attempts + 1);

    let has_handler = state
        .page_info
        .read()
        .map(|g| g.capabilities.has_handle_job)
        .unwrap_or(false);

    let outcome: Result<(), String> = if has_handler {
        run_page_job_trampoline(
            state,
            id,
            &queue,
            &job_kind,
            &job_key,
            &payload,
            attempt,
            max_attempts,
            &new_lease_token,
        )
        .await
    } else {
        Ok(())
    };

    // 4. Write outcome ONLY if this worker still owns `lease_token` (atomic fencing).
    //    If our lease expired and another worker reclaimed the row, we do not clobber
    //    their state or write duplicate job log / dead-letter entries.
    let done_at = unix_ms();
    match outcome {
        Ok(()) => {
            let owned = db::query!(
                "UPDATE nina_jobs
                 SET status = 'done', lease_token = '', lease_expires_at = NULL,
                     last_error = '', updated_at = {done_at}
                 WHERE id = {id} AND status = 'running' AND lease_token = {new_lease_token}
                 RETURNING id"
            )
            .select_one()
            .await
            .map_err(|e| e.to_string())?;
            if owned.is_some() {
                db::query!(
                    "INSERT INTO nina_job_log (job_kind, job_key, payload, ran_at)
                     VALUES ({job_kind}, {job_key}, {payload}, {done_at})"
                )
                .insert()
                .await
                .map_err(|e| e.to_string())?;
            }
        }
        Err(err_msg) => {
            if attempt < max_attempts {
                let next_at = done_at + (25 * attempt).min(2_000);
                let _ = db::query!(
                    "UPDATE nina_jobs
                     SET status = 'pending', lease_token = '', lease_expires_at = NULL,
                         available_at = {next_at}, last_error = {err_msg}, updated_at = {done_at}
                     WHERE id = {id} AND status = 'running' AND lease_token = {new_lease_token}
                     RETURNING id"
                )
                .select_one()
                .await
                .map_err(|e| e.to_string())?;
            } else {
                let owned = db::query!(
                    "UPDATE nina_jobs
                     SET status = 'failed', lease_token = '', lease_expires_at = NULL,
                         last_error = {err_msg}, updated_at = {done_at}
                     WHERE id = {id} AND status = 'running' AND lease_token = {new_lease_token}
                     RETURNING id"
                )
                .select_one()
                .await
                .map_err(|e| e.to_string())?;
                if owned.is_some() {
                    db::query!(
                        "INSERT INTO nina_failed_jobs (original_job_id, queue, job_kind, job_key, payload, attempts, error, failed_at)
                         VALUES ({id}, {queue}, {job_kind}, {job_key}, {payload}, {attempt}, {err_msg}, {done_at})"
                    )
                    .insert()
                    .await
                    .map_err(|e| e.to_string())?;
                }
            }
        }
    }

    Ok(true)
}

#[allow(clippy::too_many_arguments)]
async fn run_page_job_trampoline(
    state: &HostState,
    id: i64,
    queue: &str,
    job_kind: &str,
    job_key: &str,
    payload: &str,
    attempts: i64,
    max_attempts: i64,
    lease_token: &str,
) -> Result<(), String> {
    let mut resume_state = String::new();
    let mut results = serde_json::Map::new();
    let mut session = SessionState::default();
    let mut session_dirty = false;
    let mut extra_headers = Vec::new();
    let mut extra_cookies = Vec::new();
    let idempotency_key = if !job_key.is_empty() {
        format!("job:{id}:{job_key}")
    } else {
        format!("job:{id}:{job_kind}")
    };

    for step in 0..MAX_HOST_ROUNDS {
        let job_json = serde_json::json!({
            "id": id,
            "queue": queue,
            "kind": job_kind,
            "key": job_key,
            "payload": payload,
            "attempts": attempts,
            "max_attempts": max_attempts,
            "lease_token": lease_token,
            "idempotency_key": idempotency_key,
            "step": step,
            "state": resume_state,
            "results": results,
        });
        let turn = state.engine.handle_job_json(job_json.to_string()).await?;
        if turn.resp.status == STATUS_NEED_HOST {
            resume_state = turn.resp.body;
            results.clear();
            for eff in turn.effects {
                let handle = eff.a.clone();
                let outcome = execute_effect_or_op(
                    state,
                    "127.0.0.1",
                    &mut session,
                    &mut session_dirty,
                    &mut extra_headers,
                    &mut extra_cookies,
                    eff,
                )
                .await;
                if let Some(val) = outcome.op_result {
                    if !handle.is_empty() {
                        results.insert(handle, val);
                    }
                }
            }
            continue;
        }
        if turn.resp.status >= 400 {
            let msg = if turn.resp.body.trim().is_empty() {
                format!("job returned status {}", turn.resp.status)
            } else {
                turn.resp.body
            };
            return Err(msg);
        }
        for eff in turn.effects {
            let _ = execute_effect_or_op(
                state,
                "127.0.0.1",
                &mut session,
                &mut session_dirty,
                &mut extra_headers,
                &mut extra_cookies,
                eff,
            )
            .await;
        }
        return Ok(());
    }

    Err("job handler exceeded MAX_HOST_ROUNDS".into())
}

fn spawn_cron_scheduler(
    app: Application,
    state: HostState,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut last_interval: BTreeMap<String, tokio::time::Instant> = BTreeMap::new();
        let mut last_cron_minute: BTreeMap<String, i64> = BTreeMap::new();

        loop {
            if *shutdown.borrow() {
                break;
            }
            let (has_cron, schedules) = state
                .page_info
                .read()
                .map(|g| (g.capabilities.has_handle_cron, g.manifest.schedules.clone()))
                .unwrap_or_default();

            if has_cron && !schedules.is_empty() {
                let now_inst = tokio::time::Instant::now();
                let now_min = UtcMinute::now();

                for sched in schedules {
                    let Ok(parsed) = CronSchedule::parse(&sched.cron) else {
                        continue;
                    };
                    let due = match parsed {
                        CronSchedule::Interval(dur) => match last_interval.get(&sched.name) {
                            Some(prev) => now_inst.duration_since(*prev) >= dur,
                            None => true,
                        },
                        CronSchedule::Cron { .. } => {
                            parsed.matches_minute(now_min)
                                && last_cron_minute.get(&sched.name).copied()
                                    != Some(now_min.epoch_minute)
                        }
                    };
                    if due {
                        match parsed {
                            CronSchedule::Interval(_) => {
                                last_interval.insert(sched.name.clone(), now_inst);
                            }
                            CronSchedule::Cron { .. } => {
                                last_cron_minute.insert(sched.name.clone(), now_min.epoch_minute);
                            }
                        }
                        let state_c = state.clone();
                        let name = sched.name.clone();
                        let handler = if sched.handler.is_empty() {
                            sched.name.clone()
                        } else {
                            sched.handler.clone()
                        };
                        let cron_expr = sched.cron.clone();
                        let _ = app
                            .scope(async move || {
                                run_cron_task_in_scope(&state_c, &name, &handler, &cron_expr).await
                            })
                            .await;
                    }
                }
            }

            tokio::select! {
                _ = shutdown.changed() => break,
                _ = tokio::time::sleep(std::time::Duration::from_millis(25)) => {}
            }
        }
    })
}

async fn run_cron_task_in_scope(
    state: &HostState,
    task_name: &str,
    handler: &str,
    cron_expr: &str,
) -> Result<(), String> {
    let started = unix_ms();
    let effective_handler = if handler.is_empty() {
        task_name
    } else {
        handler
    };

    let mut resume_state = String::new();
    let mut results = serde_json::Map::new();
    let mut session = SessionState::default();
    let mut session_dirty = false;
    let mut extra_headers = Vec::new();
    let mut extra_cookies = Vec::new();
    let mut outcome: Result<String, String> = Err("cron exceeded MAX_HOST_ROUNDS".into());

    for step in 0..MAX_HOST_ROUNDS {
        let payload = serde_json::json!({
            "name": task_name,
            "handler": effective_handler,
            "cron": cron_expr,
            "ran_at": started,
            "step": step,
            "state": resume_state,
            "results": results,
        });
        let turn = match state.engine.handle_cron_json(payload.to_string()).await {
            Ok(t) => t,
            Err(e) => {
                outcome = Err(e);
                break;
            }
        };
        if turn.resp.status == STATUS_NEED_HOST {
            resume_state = turn.resp.body;
            results.clear();
            for eff in turn.effects {
                let handle = eff.a.clone();
                let res = execute_effect_or_op(
                    state,
                    "127.0.0.1",
                    &mut session,
                    &mut session_dirty,
                    &mut extra_headers,
                    &mut extra_cookies,
                    eff,
                )
                .await;
                if let Some(val) = res.op_result {
                    if !handle.is_empty() {
                        results.insert(handle, val);
                    }
                }
            }
            continue;
        }
        if turn.resp.status >= 400 {
            outcome = Err(turn.resp.body);
            break;
        }
        for eff in turn.effects {
            let _ = execute_effect_or_op(
                state,
                "127.0.0.1",
                &mut session,
                &mut session_dirty,
                &mut extra_headers,
                &mut extra_cookies,
                eff,
            )
            .await;
        }
        outcome = Ok(turn.resp.body);
        break;
    }

    let elapsed = (unix_ms() - started).max(0);
    let (status_s, output_s, error_s) = match &outcome {
        Ok(out) => ("ok".to_owned(), out.clone(), String::new()),
        Err(err) => ("failed".to_owned(), String::new(), err.clone()),
    };
    let tn = task_name.to_owned();
    let hd = effective_handler.to_owned();
    db::query!(
        "INSERT INTO nina_cron_runs (task_name, handler, status, output, error, ran_at, duration_ms)
         VALUES ({tn}, {hd}, {status_s}, {output_s}, {error_s}, {started}, {elapsed})"
    )
    .insert()
    .await
    .map_err(|e| e.to_string())?;

    outcome.map(|_| ())
}

mod clip;
