//! Ephemeral per-session HTTPS/HTTP/WebSocket/TCP tunnel registry for live Memex pages.
//!
//! Zero new crates, permissive-only dependencies, zero root `--tun` or `/etc/resolver/`:
//! - Reuses `literate_seal::keycard` directly to verify `vcap_1` Keycards
//!   (`+net` effect in every block, `read` on the target page, no unexecuted
//!   Lina guards, revocation & expiry enforced).
//! - Supports reverse pre-naming invites (`invite --as <name>` issued before a
//!   worker/session boots, auto-rebinding across sleep/wake) and one-time
//!   5-minute (`300s`) `--qr` invite tokens.
//! - Routes inbound webhook POSTs, mobile HTML preview GETs, and WebSocket/stream
//!   frames (`/t/<slug>[/<path>]`) directly to live Memex page sessions, and
//!   automatically tears down sessions on close, expiry, Keycard revocation, or
//!   `iroh` peer disconnect.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use literate_seal::keycard::{self, Keycard};
use serde::{Deserialize, Serialize};

use crate::http::ct_eq;

/// One-time QR invite token ceiling: 5 minutes in milliseconds.
pub const ONE_TIME_QR_TTL_MS: u64 = 5 * 60 * 1000;

/// Default ephemeral session TTL: 30 minutes in milliseconds.
pub const DEFAULT_SESSION_TTL_MS: u64 = 30 * 60 * 1000;

/// Maximum ephemeral session TTL: 24 hours in milliseconds.
pub const MAX_SESSION_TTL_MS: u64 = 24 * 60 * 60 * 1000;

/// Maximum buffered inbound deliveries retained per ephemeral session.
pub const MAX_DELIVERIES_PER_SESSION: usize = 128;

/// Maximum concurrent active ephemeral sessions per keeper instance.
pub const MAX_ACTIVE_SESSIONS: usize = 64;

/// Maximum live preview HTML payload size (64 KiB).
pub const MAX_PREVIEW_BYTES: usize = 64 * 1024;

/// Maximum inbound webhook/frame body size (64 KiB).
pub const MAX_DELIVERY_BODY_BYTES: usize = 64 * 1024;

/// Sandbox CSP attached to live HTML previews served at `/t/<slug>`.
pub const PREVIEW_SANDBOX_CSP: &str =
    "default-src 'none'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; form-action 'none'";

/// Wire prefix for one-time 5-minute QR invite tokens.
pub const INVITE_PREFIX: &str = "vti_1";

/// Required Keycard effect for opening or inviting an ephemeral tunnel.
pub const REQUIRED_EFFECT: &str = "net";

/// Required Keycard power on the target page.
pub const REQUIRED_POWER: &str = "read";

/// Validates a DNS-label tunnel slug (`1..=63` lowercase ASCII `[a-z0-9-]`,
/// no leading or trailing hyphen).
pub fn is_valid_slug(slug: &str) -> bool {
    let bytes = slug.as_bytes();
    if bytes.is_empty() || bytes.len() > 63 {
        return false;
    }
    if bytes[0] == b'-' || bytes[bytes.len() - 1] == b'-' {
        return false;
    }
    bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// Validates a Memex page path (`shelf/page` or plain slug without traversal).
pub fn is_valid_page(page: &str) -> bool {
    let trimmed = page.trim();
    if trimmed.is_empty() || trimmed.len() > 200 {
        return false;
    }
    if trimmed.starts_with('/') || trimmed.ends_with('/') || trimmed.contains("..") {
        return false;
    }
    trimmed
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.'))
}

/// Supported live tunnel modes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TunnelMode {
    Webhook,
    Preview,
    Websocket,
    Tcp,
}

impl TunnelMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Webhook => "webhook",
            Self::Preview => "preview",
            Self::Websocket => "websocket",
            Self::Tcp => "tcp",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "preview" => Self::Preview,
            "ws" | "websocket" => Self::Websocket,
            "tcp" => Self::Tcp,
            _ => Self::Webhook,
        }
    }
}

/// One inbound HTTP/webhook/preview/WebSocket request captured on a live tunnel.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelDelivery {
    pub id: String,
    pub seq: u64,
    pub slug: String,
    pub method: String,
    pub path: String,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub content_type: String,
    #[serde(default)]
    pub headers: Vec<(String, String)>,
    #[serde(default)]
    pub body: String,
    pub kind: String,
    pub received_at_ms: u64,
}

/// Public summary of a live ephemeral tunnel session (never carries Keycard tokens).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelSessionSummary {
    pub session_id: String,
    pub slug: String,
    pub page: String,
    pub mode: TunnelMode,
    pub path_prefix: String,
    pub owner_peer: String,
    pub keycard_id: String,
    pub created_at_ms: u64,
    pub expires_at_ms: u64,
    pub rebind_count: u32,
    pub delivery_count: usize,
    pub last_seq: u64,
}

/// Registration receipt including the one-session `rebind_secret` used to survive
/// sleep/wake reconnects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterReceipt {
    pub session: TunnelSessionSummary,
    pub rebind_secret: String,
}

/// Reverse pre-named invite (`invite --as <name>`) with a 5-minute one-time QR token.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TunnelInvite {
    pub id: String,
    pub slug: String,
    pub page: String,
    pub keycard_id: String,
    pub token: String,
    pub qr_uri: String,
    pub issued_at_ms: u64,
    pub expires_at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub consumed_at_ms: Option<u64>,
    #[serde(default)]
    pub rebind_count: u32,
}

/// Structured error codes for HTTP and `iroh` tunnel frames.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TunnelError {
    Unconfigured,
    MissingKeycard,
    InvalidKeycard(String),
    UnsupportedGuard,
    NoNetEffect,
    Forbidden { page: String },
    BadSlug(String),
    BadPage(String),
    SlugInUse(String),
    CapacityFull,
    BodyTooLarge,
    NotFound(String),
    Closed(String),
    BadToken,
    InviteExpired(String),
    InviteUsed(String),
    BadRebindSecret,
    NotOwner,
}

impl TunnelError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unconfigured => "tunnel_unconfigured",
            Self::MissingKeycard => "missing_keycard",
            Self::InvalidKeycard(_) => "invalid_keycard",
            Self::UnsupportedGuard => "unsupported_guard",
            Self::NoNetEffect => "no_net_effect",
            Self::Forbidden { .. } => "forbidden",
            Self::BadSlug(_) => "bad_slug",
            Self::BadPage(_) => "bad_page",
            Self::SlugInUse(_) => "slug_in_use",
            Self::CapacityFull => "capacity_full",
            Self::BodyTooLarge => "body_too_large",
            Self::NotFound(_) => "not_found",
            Self::Closed(_) => "tunnel_closed",
            Self::BadToken => "bad_token",
            Self::InviteExpired(_) => "invite_expired",
            Self::InviteUsed(_) => "invite_already_used",
            Self::BadRebindSecret => "bad_rebind_secret",
            Self::NotOwner => "not_owner",
        }
    }

    pub fn http_status(&self) -> (u16, &'static str) {
        match self {
            Self::Unconfigured => (503, "Service Unavailable"),
            Self::MissingKeycard | Self::InvalidKeycard(_) | Self::BadToken => (401, "Unauthorized"),
            Self::UnsupportedGuard
            | Self::NoNetEffect
            | Self::Forbidden { .. }
            | Self::BadRebindSecret
            | Self::NotOwner => (403, "Forbidden"),
            Self::BadSlug(_) | Self::BadPage(_) => (400, "Bad Request"),
            Self::SlugInUse(_) | Self::InviteUsed(_) => (409, "Conflict"),
            Self::CapacityFull => (429, "Too Many Requests"),
            Self::BodyTooLarge => (413, "Payload Too Large"),
            Self::NotFound(_) => (404, "Not Found"),
            Self::Closed(_) | Self::InviteExpired(_) => (410, "Gone"),
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::Unconfigured => "tunnel keycard secret is not configured".into(),
            Self::MissingKeycard => "missing vcap_1 keycard".into(),
            Self::InvalidKeycard(e) => format!("invalid keycard: {e}"),
            Self::UnsupportedGuard => "keycard carries an unexecuted Lina guard".into(),
            Self::NoNetEffect => "keycard requires +net in every block".into(),
            Self::Forbidden { page } => format!("keycard lacks read access to {page}"),
            Self::BadSlug(s) => format!("invalid tunnel slug {s:?}"),
            Self::BadPage(p) => format!("invalid page path {p:?}"),
            Self::SlugInUse(s) => format!("tunnel slug {s:?} is already active"),
            Self::CapacityFull => "active ephemeral tunnel limit reached".into(),
            Self::BodyTooLarge => "payload exceeds 64 KiB limit".into(),
            Self::NotFound(s) => format!("tunnel {s:?} not found"),
            Self::Closed(s) => format!("tunnel {s:?} has closed"),
            Self::BadToken => "malformed one-time invite token".into(),
            Self::InviteExpired(id) => format!("invite {id:?} expired"),
            Self::InviteUsed(id) => format!("one-time invite {id:?} was already consumed"),
            Self::BadRebindSecret => "rebind secret mismatch".into(),
            Self::NotOwner => "caller does not own this tunnel session".into(),
        }
    }
}

#[derive(Clone, Debug)]
struct LiveSession {
    session_id: String,
    slug: String,
    page: String,
    owner_peer: String,
    mode: TunnelMode,
    keycard_id: String,
    created_at_ms: u64,
    expires_at_ms: u64,
    preview_html: String,
    rebind_secret: String,
    rebind_count: u32,
    delivery_seq: u64,
    deliveries: VecDeque<TunnelDelivery>,
}

impl LiveSession {
    fn summary(&self) -> TunnelSessionSummary {
        TunnelSessionSummary {
            session_id: self.session_id.clone(),
            slug: self.slug.clone(),
            page: self.page.clone(),
            mode: self.mode.clone(),
            path_prefix: format!("/t/{}", self.slug),
            owner_peer: self.owner_peer.clone(),
            keycard_id: self.keycard_id.clone(),
            created_at_ms: self.created_at_ms,
            expires_at_ms: self.expires_at_ms,
            rebind_count: self.rebind_count,
            delivery_count: self.deliveries.len(),
            last_seq: self.delivery_seq,
        }
    }
}

#[derive(Clone, Debug)]
struct PendingInvite {
    invite: TunnelInvite,
    rebind_secret: String,
    session_ttl_ms: u64,
    keycard_exp_ms: Option<u64>,
}

/// Bounded in-memory registry of live ephemeral page tunnels, reverse pre-named
/// invites, and closed-slug tombstones.
#[derive(Debug, Default)]
pub struct PageTunnelRegistry {
    keycard_secret: Option<String>,
    revoked_keycards: BTreeSet<String>,
    seq: u64,
    sessions: BTreeMap<String, LiveSession>,
    invites_by_slug: BTreeMap<String, PendingInvite>,
    slug_by_invite_id: BTreeMap<String, String>,
    closed_slugs: BTreeSet<String>,
}

impl PageTunnelRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_keycard_secret(&mut self, secret: impl Into<String>) {
        let trimmed = secret.into().trim().to_string();
        self.keycard_secret = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        };
    }

    pub fn is_configured(&self) -> bool {
        self.keycard_secret.is_some()
    }

    fn next_hex(&mut self, domain: &str, seed: &str, now_ms: u64) -> String {
        self.seq += 1;
        let mut h = blake3::Hasher::new();
        h.update(domain.as_bytes());
        h.update(b"|");
        h.update(self.keycard_secret.as_deref().unwrap_or("tunnel").as_bytes());
        h.update(b"|");
        h.update(seed.as_bytes());
        h.update(&self.seq.to_le_bytes());
        h.update(&now_ms.to_le_bytes());
        h.finalize().to_hex().to_string()
    }

    /// Verify a `vcap_1` Keycard grants `+net` in every block and `read` on `page`,
    /// with no unexecuted Lina guards and no revocation/expiry.
    // r[impl tunnel.ephemeral.keycard]
    pub fn authorize_keycard(
        &self,
        token: &str,
        page: &str,
        now_ms: u64,
    ) -> Result<(Keycard, Option<u64>), TunnelError> {
        let Some(secret) = self.keycard_secret.as_deref() else {
            return Err(TunnelError::Unconfigured);
        };
        let trimmed = token.trim();
        if trimmed.is_empty() {
            return Err(TunnelError::MissingKeycard);
        }
        let kc = keycard::verify(trimmed, secret, &self.revoked_keycards, now_ms)
            .map_err(|e| TunnelError::InvalidKeycard(e.0))?;
        if !kc.guards().is_empty() {
            return Err(TunnelError::UnsupportedGuard);
        }
        let net_everywhere = kc
            .chain
            .iter()
            .all(|g| g.fx.split(',').any(|f| f.trim() == REQUIRED_EFFECT));
        if !net_everywhere {
            return Err(TunnelError::NoNetEffect);
        }
        if !keycard::allows(&kc, REQUIRED_POWER, page) {
            return Err(TunnelError::Forbidden {
                page: page.to_string(),
            });
        }
        let min_exp = kc.chain.iter().map(|g| g.exp).filter(|e| *e != 0).min();
        Ok((kc, min_exp))
    }

    /// Register a Keycard-gated ephemeral tunnel session for a live Memex page.
    // r[impl tunnel.ephemeral.keycard]
    // r[impl tunnel.ephemeral.routing]
    #[allow(clippy::too_many_arguments)]
    pub fn register_session(
        &mut self,
        keycard_tok: &str,
        page: &str,
        requested_slug: Option<&str>,
        mode: TunnelMode,
        owner_peer: &str,
        ttl_ms: Option<u64>,
        preview_html: Option<String>,
        now_ms: u64,
    ) -> Result<RegisterReceipt, TunnelError> {
        let page = page.trim();
        if !is_valid_page(page) {
            return Err(TunnelError::BadPage(page.to_string()));
        }
        let (kc, min_exp) = self.authorize_keycard(keycard_tok, page, now_ms)?;
        self.prune_expired(now_ms);
        if self.sessions.len() >= MAX_ACTIVE_SESSIONS {
            return Err(TunnelError::CapacityFull);
        }
        let preview = preview_html.unwrap_or_default();
        if preview.len() > MAX_PREVIEW_BYTES {
            return Err(TunnelError::BodyTooLarge);
        }

        let slug = match requested_slug.map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => {
                if !is_valid_slug(s) {
                    return Err(TunnelError::BadSlug(s.to_string()));
                }
                if self.sessions.contains_key(s) {
                    return Err(TunnelError::SlugInUse(s.to_string()));
                }
                s.to_string()
            }
            None => {
                let h = self.next_hex("ephemeral-slug", page, now_ms);
                format!("ep-{}", &h[..10])
            }
        };

        let req_ttl = ttl_ms
            .unwrap_or(DEFAULT_SESSION_TTL_MS)
            .clamp(5_000, MAX_SESSION_TTL_MS);
        let desired_exp = now_ms.saturating_add(req_ttl);
        let expires_at_ms = match min_exp {
            Some(k_exp) => desired_exp.min(k_exp),
            None => desired_exp,
        };
        let session_id = format!("ts_{}", &self.next_hex("session-id", &slug, now_ms)[..12]);
        let rebind_secret = self.next_hex("rebind-secret", &format!("{session_id}:{slug}"), now_ms);
        let keycard_id = kc
            .chain
            .last()
            .map(|g| g.id.clone())
            .unwrap_or_else(|| "kc".into());

        self.closed_slugs.remove(&slug);
        let sess = LiveSession {
            session_id,
            slug: slug.clone(),
            page: page.to_string(),
            owner_peer: owner_peer.to_string(),
            mode,
            keycard_id,
            created_at_ms: now_ms,
            expires_at_ms,
            preview_html: preview,
            rebind_secret: rebind_secret.clone(),
            rebind_count: 0,
            delivery_seq: 0,
            deliveries: VecDeque::new(),
        };
        let summary = sess.summary();
        self.sessions.insert(slug, sess);
        Ok(RegisterReceipt {
            session: summary,
            rebind_secret,
        })
    }

    /// Create a Keycard-gated reverse pre-named invite (`invite --as <slug>`)
    /// carrying a single-use 5-minute (`<= 300s`) `--qr` token.
    // r[impl tunnel.ephemeral.invite]
    pub fn create_invite(
        &mut self,
        keycard_tok: &str,
        slug: &str,
        page: &str,
        ttl_ms: Option<u64>,
        now_ms: u64,
    ) -> Result<TunnelInvite, TunnelError> {
        let slug = slug.trim();
        if !is_valid_slug(slug) {
            return Err(TunnelError::BadSlug(slug.to_string()));
        }
        let page = page.trim();
        if !is_valid_page(page) {
            return Err(TunnelError::BadPage(page.to_string()));
        }
        let (kc, min_exp) = self.authorize_keycard(keycard_tok, page, now_ms)?;
        self.prune_expired(now_ms);
        if self.sessions.contains_key(slug) || self.invites_by_slug.contains_key(slug) {
            return Err(TunnelError::SlugInUse(slug.to_string()));
        }

        let qr_ttl = ttl_ms
            .unwrap_or(ONE_TIME_QR_TTL_MS)
            .clamp(1_000, ONE_TIME_QR_TTL_MS);
        let desired_exp = now_ms.saturating_add(qr_ttl);
        let expires_at_ms = match min_exp {
            Some(k_exp) => desired_exp.min(k_exp),
            None => desired_exp,
        };
        let id = format!("inv_{}", &self.next_hex("inv-id", slug, now_ms)[..12]);
        let secret = self.next_hex("inv-tok", &format!("{id}:{slug}:{page}"), now_ms);
        let rebind_secret = self.next_hex("inv-rebind", &format!("{id}:{slug}"), now_ms);
        let token = format!("{INVITE_PREFIX}.{id}.{}", &secret[..32]);
        let qr_uri = format!(
            "memex+tunnel://invite?as={slug}&page={page}&tok={token}&exp={expires_at_ms}"
        );
        let keycard_id = kc
            .chain
            .last()
            .map(|g| g.id.clone())
            .unwrap_or_else(|| "kc".into());
        let invite = TunnelInvite {
            id: id.clone(),
            slug: slug.to_string(),
            page: page.to_string(),
            keycard_id,
            token,
            qr_uri,
            issued_at_ms: now_ms,
            expires_at_ms,
            consumed_at_ms: None,
            rebind_count: 0,
        };
        self.slug_by_invite_id.insert(id, slug.to_string());
        self.invites_by_slug.insert(
            slug.to_string(),
            PendingInvite {
                invite: invite.clone(),
                rebind_secret,
                session_ttl_ms: DEFAULT_SESSION_TTL_MS,
                keycard_exp_ms: min_exp,
            },
        );
        Ok(invite)
    }

    /// Claim a 5-minute one-time QR invite token and bind its reverse pre-named
    /// slug to a booting worker/session.
    // r[impl tunnel.ephemeral.invite]
    pub fn claim_invite(
        &mut self,
        token: &str,
        owner_peer: &str,
        mode: TunnelMode,
        preview_html: Option<String>,
        now_ms: u64,
    ) -> Result<RegisterReceipt, TunnelError> {
        let trimmed = token.trim();
        let mut parts = trimmed.split('.');
        let prefix = parts.next().unwrap_or("");
        let id = parts.next().unwrap_or("");
        let sec = parts.next().unwrap_or("");
        if prefix != INVITE_PREFIX || id.is_empty() || sec.is_empty() || parts.next().is_some() {
            return Err(TunnelError::BadToken);
        }
        let preview = preview_html.unwrap_or_default();
        if preview.len() > MAX_PREVIEW_BYTES {
            return Err(TunnelError::BodyTooLarge);
        }
        let Some(slug) = self.slug_by_invite_id.get(id).cloned() else {
            return Err(TunnelError::NotFound(id.to_string()));
        };
        let Some(pending) = self.invites_by_slug.get_mut(&slug) else {
            return Err(TunnelError::NotFound(slug));
        };
        if !ct_eq(pending.invite.token.as_bytes(), trimmed.as_bytes()) {
            return Err(TunnelError::BadToken);
        }
        if pending.invite.consumed_at_ms.is_some() {
            return Err(TunnelError::InviteUsed(pending.invite.id.clone()));
        }
        if now_ms >= pending.invite.expires_at_ms {
            return Err(TunnelError::InviteExpired(pending.invite.id.clone()));
        }
        if self.revoked_keycards.contains(&pending.invite.keycard_id) {
            return Err(TunnelError::Closed(slug));
        }

        pending.invite.consumed_at_ms = Some(now_ms);
        let page = pending.invite.page.clone();
        let keycard_id = pending.invite.keycard_id.clone();
        let rebind_secret = pending.rebind_secret.clone();
        let desired_exp = now_ms.saturating_add(pending.session_ttl_ms);
        let expires_at_ms = match pending.keycard_exp_ms {
            Some(k_exp) => desired_exp.min(k_exp),
            None => desired_exp,
        };

        let session_id = format!("ts_{}", &self.next_hex("claimed-session", &slug, now_ms)[..12]);
        self.closed_slugs.remove(&slug);
        let sess = LiveSession {
            session_id,
            slug: slug.clone(),
            page,
            owner_peer: owner_peer.to_string(),
            mode,
            keycard_id,
            created_at_ms: now_ms,
            expires_at_ms,
            preview_html: preview,
            rebind_secret: rebind_secret.clone(),
            rebind_count: 0,
            delivery_seq: 0,
            deliveries: VecDeque::new(),
        };
        let summary = sess.summary();
        self.sessions.insert(slug, sess);
        Ok(RegisterReceipt {
            session: summary,
            rebind_secret,
        })
    }

    /// Rebind an active ephemeral session after laptop sleep/wake using its
    /// `rebind_secret`, keeping the public `/t/<slug>` URL and delivery stream.
    // r[impl tunnel.ephemeral.invite]
    pub fn rebind_session(
        &mut self,
        slug: &str,
        rebind_secret: &str,
        new_owner_peer: &str,
        now_ms: u64,
    ) -> Result<TunnelSessionSummary, TunnelError> {
        let slug = slug.trim();
        self.prune_expired(now_ms);
        if self.closed_slugs.contains(slug) {
            return Err(TunnelError::Closed(slug.to_string()));
        }
        let Some(sess) = self.sessions.get_mut(slug) else {
            return Err(TunnelError::NotFound(slug.to_string()));
        };
        if !ct_eq(sess.rebind_secret.as_bytes(), rebind_secret.trim().as_bytes()) {
            return Err(TunnelError::BadRebindSecret);
        }
        sess.owner_peer = new_owner_peer.to_string();
        sess.rebind_count += 1;
        if let Some(inv) = self.invites_by_slug.get_mut(slug) {
            inv.invite.rebind_count = sess.rebind_count;
        }
        Ok(sess.summary())
    }

    /// Update the live mobile HTML preview served at `GET /t/<slug>`.
    pub fn update_preview(
        &mut self,
        slug: &str,
        keycard_tok: &str,
        html: String,
        now_ms: u64,
    ) -> Result<TunnelSessionSummary, TunnelError> {
        if html.len() > MAX_PREVIEW_BYTES {
            return Err(TunnelError::BodyTooLarge);
        }
        self.prune_expired(now_ms);
        let page = self
            .sessions
            .get(slug)
            .map(|s| s.page.clone())
            .ok_or_else(|| {
                if self.closed_slugs.contains(slug) {
                    TunnelError::Closed(slug.to_string())
                } else {
                    TunnelError::NotFound(slug.to_string())
                }
            })?;
        self.authorize_keycard(keycard_tok, &page, now_ms)?;
        let sess = self
            .sessions
            .get_mut(slug)
            .ok_or_else(|| TunnelError::NotFound(slug.to_string()))?;
        sess.preview_html = html;
        Ok(sess.summary())
    }

    /// Route an inbound webhook POST, mobile HTML preview GET, or WebSocket/stream
    /// frame into the live ephemeral session for `slug`.
    // r[impl tunnel.ephemeral.routing]
    #[allow(clippy::too_many_arguments)]
    pub fn deliver_inbound(
        &mut self,
        slug: &str,
        method: &str,
        path: &str,
        query: &str,
        content_type: &str,
        headers: Vec<(String, String)>,
        body: String,
        kind: &str,
        now_ms: u64,
    ) -> Result<(TunnelDelivery, Option<String>), TunnelError> {
        if body.len() > MAX_DELIVERY_BODY_BYTES {
            return Err(TunnelError::BodyTooLarge);
        }
        self.prune_expired(now_ms);
        if self.closed_slugs.contains(slug) {
            return Err(TunnelError::Closed(slug.to_string()));
        }
        let Some(sess) = self.sessions.get_mut(slug) else {
            return Err(TunnelError::NotFound(slug.to_string()));
        };
        if now_ms >= sess.expires_at_ms || self.revoked_keycards.contains(&sess.keycard_id) {
            self.sessions.remove(slug);
            self.closed_slugs.insert(slug.to_string());
            return Err(TunnelError::Closed(slug.to_string()));
        }

        sess.delivery_seq += 1;
        let seq = sess.delivery_seq;
        let delivery = TunnelDelivery {
            id: format!("dlv_{slug}_{seq}"),
            seq,
            slug: slug.to_string(),
            method: method.to_string(),
            path: path.to_string(),
            query: query.to_string(),
            content_type: content_type.to_string(),
            headers,
            body,
            kind: kind.to_string(),
            received_at_ms: now_ms,
        };
        sess.deliveries.push_back(delivery.clone());
        while sess.deliveries.len() > MAX_DELIVERIES_PER_SESSION {
            sess.deliveries.pop_front();
        }
        let preview_html = if method.eq_ignore_ascii_case("GET") && !sess.preview_html.is_empty() {
            Some(sess.preview_html.clone())
        } else {
            None
        };
        Ok((delivery, preview_html))
    }

    /// Poll buffered deliveries for a live session since `since_seq`.
    pub fn poll_events(
        &mut self,
        slug: &str,
        since_seq: u64,
        now_ms: u64,
    ) -> Result<(TunnelSessionSummary, Vec<TunnelDelivery>), TunnelError> {
        self.prune_expired(now_ms);
        if self.closed_slugs.contains(slug) {
            return Err(TunnelError::Closed(slug.to_string()));
        }
        let Some(sess) = self.sessions.get(slug) else {
            return Err(TunnelError::NotFound(slug.to_string()));
        };
        let events = sess
            .deliveries
            .iter()
            .filter(|d| d.seq > since_seq)
            .cloned()
            .collect();
        Ok((sess.summary(), events))
    }

    /// List currently active ephemeral sessions (no bearer tokens or rebind secrets).
    pub fn list_sessions(&mut self, now_ms: u64) -> Vec<TunnelSessionSummary> {
        self.prune_expired(now_ms);
        self.sessions.values().map(LiveSession::summary).collect()
    }

    /// Close an ephemeral session immediately (1-click teardown).
    /// Requires either a valid Keycard for the session's page, the session's
    /// `rebind_secret`, or the owning `iroh` peer ID.
    // r[impl tunnel.ephemeral.teardown]
    pub fn close_session(
        &mut self,
        slug: &str,
        keycard_tok: Option<&str>,
        rebind_secret: Option<&str>,
        caller_peer: Option<&str>,
        now_ms: u64,
    ) -> Result<bool, TunnelError> {
        self.prune_expired(now_ms);
        let Some(sess) = self.sessions.get(slug).cloned() else {
            if self.closed_slugs.contains(slug) {
                return Ok(false);
            }
            return Err(TunnelError::NotFound(slug.to_string()));
        };
        let authorized_peer = caller_peer.is_some_and(|p| !p.is_empty() && p == sess.owner_peer);
        let authorized_rebind =
            rebind_secret.is_some_and(|s| ct_eq(sess.rebind_secret.as_bytes(), s.trim().as_bytes()));
        let authorized_kc = keycard_tok
            .filter(|k| !k.trim().is_empty())
            .is_some_and(|k| self.authorize_keycard(k, &sess.page, now_ms).is_ok());

        if !authorized_peer && !authorized_rebind && !authorized_kc {
            return Err(TunnelError::NotOwner);
        }
        self.sessions.remove(slug);
        if let Some(inv) = self.invites_by_slug.remove(slug) {
            self.slug_by_invite_id.remove(&inv.invite.id);
        }
        self.closed_slugs.insert(slug.to_string());
        Ok(true)
    }

    /// Automatic teardown of every ephemeral session owned by a disconnecting `iroh` peer.
    // r[impl tunnel.ephemeral.teardown]
    pub fn teardown_peer(&mut self, owner_peer: &str, now_ms: u64) -> Vec<String> {
        self.prune_expired(now_ms);
        let slugs: Vec<String> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.owner_peer == owner_peer)
            .map(|(slug, _)| slug.clone())
            .collect();
        for slug in &slugs {
            self.sessions.remove(slug);
            self.closed_slugs.insert(slug.clone());
        }
        slugs
    }

    /// Revoke a Keycard ID and immediately tear down any live sessions minted under it.
    // r[impl tunnel.ephemeral.teardown]
    pub fn revoke_keycard(&mut self, keycard_id: &str, now_ms: u64) -> Vec<String> {
        self.revoked_keycards.insert(keycard_id.to_string());
        self.prune_expired(now_ms);
        let slugs: Vec<String> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.keycard_id == keycard_id)
            .map(|(slug, _)| slug.clone())
            .collect();
        for slug in &slugs {
            self.sessions.remove(slug);
            self.closed_slugs.insert(slug.clone());
        }
        let inv_slugs: Vec<(String, String)> = self
            .invites_by_slug
            .iter()
            .filter(|(_, p)| p.invite.keycard_id == keycard_id)
            .map(|(slug, p)| (slug.clone(), p.invite.id.clone()))
            .collect();
        for (slug, id) in inv_slugs {
            self.invites_by_slug.remove(&slug);
            self.slug_by_invite_id.remove(&id);
        }
        slugs
    }

    /// Prune expired sessions and expired unclaimed invites.
    // r[impl tunnel.ephemeral.teardown]
    pub fn prune_expired(&mut self, now_ms: u64) {
        let expired_sessions: Vec<String> = self
            .sessions
            .iter()
            .filter(|(_, s)| now_ms >= s.expires_at_ms)
            .map(|(slug, _)| slug.clone())
            .collect();
        for slug in expired_sessions {
            self.sessions.remove(&slug);
            self.closed_slugs.insert(slug);
        }
        let expired_invites: Vec<(String, String)> = self
            .invites_by_slug
            .iter()
            .filter(|(_, p)| p.invite.consumed_at_ms.is_none() && now_ms >= p.invite.expires_at_ms)
            .map(|(slug, p)| (slug.clone(), p.invite.id.clone()))
            .collect();
        for (slug, id) in expired_invites {
            self.invites_by_slug.remove(&slug);
            self.slug_by_invite_id.remove(&id);
        }
    }
}

/// Complete HTTP response produced by [`handle_http_route`].
#[derive(Clone, Debug)]
pub struct TunnelHttpResponse {
    pub status: u16,
    pub reason: &'static str,
    pub content_type: &'static str,
    pub extra_headers: String,
    pub body: Vec<u8>,
}

impl TunnelHttpResponse {
    pub fn json(status: u16, reason: &'static str, val: &serde_json::Value) -> Self {
        Self {
            status,
            reason,
            content_type: "application/json",
            extra_headers: String::new(),
            body: serde_json::to_vec(val).unwrap_or_default(),
        }
    }

    pub fn err(e: &TunnelError) -> Self {
        let (status, reason) = e.http_status();
        Self::json(
            status,
            reason,
            &serde_json::json!({
                "ok": false,
                "code": e.code(),
                "error": e.message(),
            }),
        )
    }

    pub fn to_wire_bytes(&self) -> Vec<u8> {
        let mut head = format!(
            "HTTP/1.1 {} {}\r\ncontent-type: {}\r\ncontent-length: {}\r\n\
             access-control-allow-origin: *\r\n\
             access-control-allow-methods: GET, POST, PUT, DELETE, OPTIONS\r\n\
             access-control-allow-headers: content-type, authorization, x-memex-keycard, x-tunnel-kind\r\n\
             {}connection: close\r\n\r\n",
            self.status,
            self.reason,
            self.content_type,
            self.body.len(),
            self.extra_headers
        )
        .into_bytes();
        head.extend_from_slice(&self.body);
        head
    }
}

fn extract_keycard<'a>(head: &'a str, json: &'a serde_json::Value) -> String {
    if let Some(kc) = json["keycard"].as_str().filter(|s| !s.trim().is_empty()) {
        return kc.trim().to_string();
    }
    if let Some(kc) = crate::http::header(head, "x-memex-keycard") {
        if !kc.trim().is_empty() {
            return kc.trim().to_string();
        }
    }
    if let Some(auth) = crate::http::header(head, "authorization") {
        if let Some(tok) = auth
            .strip_prefix("Bearer ")
            .or_else(|| auth.strip_prefix("bearer "))
        {
            return tok.trim().to_string();
        }
    }
    String::new()
}

fn collect_safe_headers(head: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for line in head.lines().skip(1) {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let kl = k.trim().to_ascii_lowercase();
        if matches!(kl.as_str(), "authorization" | "cookie" | "x-memex-keycard") {
            continue;
        }
        out.push((kl, v.trim().chars().take(256).collect()));
        if out.len() >= 24 {
            break;
        }
    }
    out
}

fn query_param<'a>(query: &'a str, key: &str) -> Option<&'a str> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then_some(v)
    })
}

/// Dispatch `/v1/tunnel/*` and `/t/<slug>[/<path>]` HTTP routes against a
/// [`PageTunnelRegistry`]. Returns `None` for any unrelated path.
// r[impl tunnel.ephemeral.routing]
// r[impl tunnel.ephemeral.keycard]
// r[impl tunnel.ephemeral.invite]
// r[impl tunnel.ephemeral.teardown]
pub fn handle_http_route(
    reg: &mut PageTunnelRegistry,
    method: &str,
    route: &str,
    query: &str,
    head: &str,
    body_bytes: &[u8],
    now_ms: u64,
) -> Option<TunnelHttpResponse> {
    if !route.starts_with("/v1/tunnel/") && !route.starts_with("/t/") {
        return None;
    }
    if method.eq_ignore_ascii_case("OPTIONS") {
        return Some(TunnelHttpResponse {
            status: 204,
            reason: "No Content",
            content_type: "text/plain",
            extra_headers: String::new(),
            body: Vec::new(),
        });
    }

    match (method, route) {
        ("GET", "/v1/tunnel/status") => {
            let sessions = reg.list_sessions(now_ms);
            Some(TunnelHttpResponse::json(
                200,
                "OK",
                &serde_json::json!({
                    "ok": true,
                    "configured": reg.is_configured(),
                    "active_sessions": sessions.len(),
                    "sessions": sessions,
                }),
            ))
        }
        ("POST", "/v1/tunnel/register") => {
            let v: serde_json::Value = match serde_json::from_slice(body_bytes) {
                Ok(v) => v,
                Err(e) => {
                    return Some(TunnelHttpResponse::json(
                        400,
                        "Bad Request",
                        &serde_json::json!({ "ok": false, "code": "bad_json", "error": format!("{e}") }),
                    ));
                }
            };
            let kc = extract_keycard(head, &v);
            let page = v["page"].as_str().unwrap_or("parts/tunnel");
            let slug = v["slug"].as_str();
            let mode = TunnelMode::from_str_lossy(v["mode"].as_str().unwrap_or("webhook"));
            let owner_peer = v["owner_peer"].as_str().unwrap_or("http-session");
            let ttl_ms = v["ttl_ms"]
                .as_u64()
                .or_else(|| v["ttl_sec"].as_u64().map(|s| s.saturating_mul(1000)));
            let preview_html = v["preview_html"].as_str().map(str::to_string);
            match reg.register_session(&kc, page, slug, mode, owner_peer, ttl_ms, preview_html, now_ms) {
                Ok(rec) => Some(TunnelHttpResponse::json(
                    200,
                    "OK",
                    &serde_json::json!({
                        "ok": true,
                        "session": rec.session,
                        "rebind_secret": rec.rebind_secret,
                    }),
                )),
                Err(e) => Some(TunnelHttpResponse::err(&e)),
            }
        }
        ("POST", "/v1/tunnel/preview") => {
            let v: serde_json::Value = serde_json::from_slice(body_bytes).unwrap_or_default();
            let kc = extract_keycard(head, &v);
            let slug = v["slug"].as_str().unwrap_or("");
            let html = v["html"].as_str().unwrap_or("").to_string();
            match reg.update_preview(slug, &kc, html, now_ms) {
                Ok(sess) => Some(TunnelHttpResponse::json(
                    200,
                    "OK",
                    &serde_json::json!({ "ok": true, "session": sess }),
                )),
                Err(e) => Some(TunnelHttpResponse::err(&e)),
            }
        }
        ("POST", "/v1/tunnel/invite") => {
            let v: serde_json::Value = serde_json::from_slice(body_bytes).unwrap_or_default();
            let kc = extract_keycard(head, &v);
            let slug = v["as"]
                .as_str()
                .or_else(|| v["slug"].as_str())
                .unwrap_or("");
            let page = v["page"].as_str().unwrap_or("parts/tunnel");
            let ttl_ms = v["ttl_ms"]
                .as_u64()
                .or_else(|| v["ttl_sec"].as_u64().map(|s| s.saturating_mul(1000)));
            match reg.create_invite(&kc, slug, page, ttl_ms, now_ms) {
                Ok(inv) => Some(TunnelHttpResponse::json(
                    200,
                    "OK",
                    &serde_json::json!({ "ok": true, "invite": inv }),
                )),
                Err(e) => Some(TunnelHttpResponse::err(&e)),
            }
        }
        ("POST", "/v1/tunnel/claim") => {
            let v: serde_json::Value = serde_json::from_slice(body_bytes).unwrap_or_default();
            let token = v["token"].as_str().unwrap_or("");
            let owner_peer = v["owner_peer"].as_str().unwrap_or("worker");
            let mode = TunnelMode::from_str_lossy(v["mode"].as_str().unwrap_or("webhook"));
            let preview_html = v["preview_html"].as_str().map(str::to_string);
            match reg.claim_invite(token, owner_peer, mode, preview_html, now_ms) {
                Ok(rec) => Some(TunnelHttpResponse::json(
                    200,
                    "OK",
                    &serde_json::json!({
                        "ok": true,
                        "session": rec.session,
                        "rebind_secret": rec.rebind_secret,
                    }),
                )),
                Err(e) => Some(TunnelHttpResponse::err(&e)),
            }
        }
        ("POST", "/v1/tunnel/rebind") => {
            let v: serde_json::Value = serde_json::from_slice(body_bytes).unwrap_or_default();
            let slug = v["slug"].as_str().unwrap_or("");
            let rebind_secret = v["rebind_secret"].as_str().unwrap_or("");
            let new_owner = v["owner_peer"].as_str().unwrap_or("rebound-peer");
            match reg.rebind_session(slug, rebind_secret, new_owner, now_ms) {
                Ok(sess) => Some(TunnelHttpResponse::json(
                    200,
                    "OK",
                    &serde_json::json!({ "ok": true, "session": sess }),
                )),
                Err(e) => Some(TunnelHttpResponse::err(&e)),
            }
        }
        ("GET", "/v1/tunnel/events") => {
            let slug = query_param(query, "slug").unwrap_or("");
            let since = query_param(query, "since")
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            match reg.poll_events(slug, since, now_ms) {
                Ok((sess, events)) => Some(TunnelHttpResponse::json(
                    200,
                    "OK",
                    &serde_json::json!({
                        "ok": true,
                        "session": sess,
                        "events": events,
                    }),
                )),
                Err(e) => Some(TunnelHttpResponse::err(&e)),
            }
        }
        ("POST", "/v1/tunnel/close") => {
            let v: serde_json::Value = serde_json::from_slice(body_bytes).unwrap_or_default();
            let slug = v["slug"].as_str().unwrap_or("");
            let kc = extract_keycard(head, &v);
            let rebind_secret = v["rebind_secret"].as_str();
            let owner_peer = v["owner_peer"].as_str();
            match reg.close_session(
                slug,
                (!kc.is_empty()).then_some(kc.as_str()),
                rebind_secret,
                owner_peer,
                now_ms,
            ) {
                Ok(closed) => Some(TunnelHttpResponse::json(
                    200,
                    "OK",
                    &serde_json::json!({ "ok": true, "slug": slug, "closed": closed }),
                )),
                Err(e) => Some(TunnelHttpResponse::err(&e)),
            }
        }
        ("POST", "/v1/tunnel/revoke") => {
            let v: serde_json::Value = serde_json::from_slice(body_bytes).unwrap_or_default();
            let kc = extract_keycard(head, &v);
            let page = v["page"].as_str().unwrap_or("parts/tunnel");
            let keycard_id = v["keycard_id"].as_str().unwrap_or("");
            if let Err(e) = reg.authorize_keycard(&kc, page, now_ms) {
                return Some(TunnelHttpResponse::err(&e));
            }
            let torn = reg.revoke_keycard(keycard_id, now_ms);
            Some(TunnelHttpResponse::json(
                200,
                "OK",
                &serde_json::json!({ "ok": true, "revoked": keycard_id, "closed_slugs": torn }),
            ))
        }
        (_, r) if r.starts_with("/t/") => {
            let rest = &r["/t/".len()..];
            let (slug, subpath) = match rest.split_once('/') {
                Some((s, sub)) => (s, format!("/{sub}")),
                None => (rest, "/".to_string()),
            };
            if !is_valid_slug(slug) {
                return Some(TunnelHttpResponse::err(&TunnelError::BadSlug(
                    slug.to_string(),
                )));
            }
            let content_type = crate::http::header(head, "content-type")
                .unwrap_or("application/octet-stream")
                .to_string();
            let headers = collect_safe_headers(head);
            let body = String::from_utf8_lossy(body_bytes).into_owned();
            let kind = if crate::http::header(head, "upgrade")
                .is_some_and(|u| u.eq_ignore_ascii_case("websocket"))
                || crate::http::header(head, "x-tunnel-kind") == Some("ws_frame")
            {
                "ws_frame"
            } else if method.eq_ignore_ascii_case("GET") {
                "preview"
            } else {
                "webhook"
            };
            match reg.deliver_inbound(
                slug,
                method,
                &subpath,
                query,
                &content_type,
                headers,
                body,
                kind,
                now_ms,
            ) {
                Ok((dlv, Some(html))) => Some(TunnelHttpResponse {
                    status: 200,
                    reason: "OK",
                    content_type: "text/html; charset=utf-8",
                    extra_headers: format!(
                        "content-security-policy: {PREVIEW_SANDBOX_CSP}\r\nx-tunnel-delivery-id: {}\r\n",
                        dlv.id
                    ),
                    body: html.into_bytes(),
                }),
                Ok((dlv, None)) => Some(TunnelHttpResponse::json(
                    200,
                    "OK",
                    &serde_json::json!({
                        "ok": true,
                        "slug": dlv.slug,
                        "delivery_id": dlv.id,
                        "seq": dlv.seq,
                        "kind": dlv.kind,
                    }),
                )),
                Err(e) => Some(TunnelHttpResponse::err(&e)),
            }
        }
        _ => Some(TunnelHttpResponse::json(
            404,
            "Not Found",
            &serde_json::json!({ "ok": false, "code": "not_found", "error": "unknown tunnel route" }),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use literate_seal::keycard::{mint, Grant};

    const SECRET: &str = "keeper-page-tunnel-test-secret";
    const NOW: u64 = 1_766_150_400_000;

    fn make_keycard(id: &str, scope: &str, fx: &str, exp: u64, guard: &str) -> String {
        mint(
            SECRET,
            &Grant {
                id: id.into(),
                parent: String::new(),
                label: "tunnel-test".into(),
                scope: scope.into(),
                powers: "read".into(),
                delegate: false,
                ttl: "24h".into(),
                exp,
                fx: fx.into(),
                budget: 0,
                guard: guard.into(),
                iat: NOW,
            },
        )
        .expect("mint keycard")
    }

    // r[verify tunnel.ephemeral.keycard]
    #[test]
    fn keycard_gate_enforces_net_scope_guards_and_expiry() {
        let mut reg = PageTunnelRegistry::new();
        reg.set_keycard_secret(SECRET);

        let no_net = make_keycard("k-nonet", "page:parts/tunnel", "", NOW + 60_000, "");
        assert!(matches!(
            reg.register_session(&no_net, "parts/tunnel", Some("s1"), TunnelMode::Webhook, "peer-1", None, None, NOW),
            Err(TunnelError::NoNetEffect)
        ));

        let wrong_scope = make_keycard("k-scope", "page:other/page", "net", NOW + 60_000, "");
        assert!(matches!(
            reg.register_session(&wrong_scope, "parts/tunnel", Some("s1"), TunnelMode::Webhook, "peer-1", None, None, NOW),
            Err(TunnelError::Forbidden { .. })
        ));

        let guarded = make_keycard("k-guard", "page:parts/tunnel", "net", NOW + 60_000, "fn guard(req: Req) -> bool { true }");
        assert!(matches!(
            reg.register_session(&guarded, "parts/tunnel", Some("s1"), TunnelMode::Webhook, "peer-1", None, None, NOW),
            Err(TunnelError::UnsupportedGuard)
        ));

        let expired = make_keycard("k-exp", "page:parts/tunnel", "net", NOW - 1, "");
        assert!(matches!(
            reg.register_session(&expired, "parts/tunnel", Some("s1"), TunnelMode::Webhook, "peer-1", None, None, NOW),
            Err(TunnelError::InvalidKeycard(_))
        ));

        let valid = make_keycard("k-ok", "page:parts/tunnel", "net", NOW + 120_000, "");
        let rec = reg
            .register_session(&valid, "parts/tunnel", Some("hook-1"), TunnelMode::Webhook, "peer-1", Some(900_000), None, NOW)
            .expect("valid keycard registers");
        // Session TTL is capped by the Keycard's expiry.
        assert_eq!(rec.session.expires_at_ms, NOW + 120_000);
        assert_eq!(rec.session.path_prefix, "/t/hook-1");
    }

    // r[verify tunnel.ephemeral.routing]
    // r[verify tunnel.ephemeral.teardown]
    #[test]
    fn webhook_preview_ws_delivery_and_teardown_return_closed() {
        let mut reg = PageTunnelRegistry::new();
        reg.set_keycard_secret(SECRET);
        let kc = make_keycard("k-live", "page:parts/tunnel", "net", NOW + 600_000, "");
        let rec = reg
            .register_session(
                &kc,
                "parts/tunnel",
                Some("demo-live"),
                TunnelMode::Preview,
                "peer-a",
                Some(300_000),
                Some("<h1>Mobile Preview</h1>".into()),
                NOW,
            )
            .expect("register");

        let (dlv_post, preview_none) = reg
            .deliver_inbound(
                "demo-live",
                "POST",
                "/t/demo-live/stripe",
                "env=test",
                "application/json",
                vec![("x-event".into(), "invoice.paid".into())],
                "{\"amount\":4200}".into(),
                "webhook",
                NOW + 1_000,
            )
            .expect("deliver webhook");
        assert_eq!(dlv_post.seq, 1);
        assert!(preview_none.is_none());

        let (dlv_get, preview_some) = reg
            .deliver_inbound(
                "demo-live",
                "GET",
                "/t/demo-live",
                "",
                "",
                vec![],
                String::new(),
                "preview",
                NOW + 2_000,
            )
            .expect("deliver preview GET");
        assert_eq!(dlv_get.seq, 2);
        assert_eq!(preview_some.as_deref(), Some("<h1>Mobile Preview</h1>"));

        let (_, events) = reg.poll_events("demo-live", 0, NOW + 3_000).expect("poll");
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].body, "{\"amount\":4200}");

        // Close session and confirm subsequent requests get TunnelError::Closed (HTTP 410).
        assert!(reg
            .close_session("demo-live", None, Some(&rec.rebind_secret), None, NOW + 4_000)
            .expect("close"));
        let err = reg
            .deliver_inbound(
                "demo-live",
                "POST",
                "/t/demo-live/after",
                "",
                "application/json",
                vec![],
                "{}".into(),
                "webhook",
                NOW + 5_000,
            )
            .expect_err("closed tunnel must refuse");
        assert_eq!(err, TunnelError::Closed("demo-live".into()));
        assert_eq!(err.http_status().0, 410);
    }

    // r[verify tunnel.ephemeral.invite]
    // r[verify tunnel.ephemeral.teardown]
    #[test]
    fn reverse_invite_five_minute_qr_rebind_and_peer_disconnect_teardown() {
        let mut reg = PageTunnelRegistry::new();
        reg.set_keycard_secret(SECRET);
        let kc = make_keycard("k-inv", "page:parts/tunnel", "net", NOW + 3_600_000, "");
        let inv = reg
            .create_invite(&kc, "worker-alpha", "parts/tunnel", Some(999_000), NOW)
            .expect("create invite");
        assert_eq!(inv.expires_at_ms, NOW + ONE_TIME_QR_TTL_MS);

        // Claim once succeeds; replay fails with InviteUsed.
        let claimed = reg
            .claim_invite(&inv.token, "peer-1", TunnelMode::Webhook, None, NOW + 30_000)
            .expect("claim");
        assert_eq!(claimed.session.slug, "worker-alpha");
        assert!(matches!(
            reg.claim_invite(&inv.token, "peer-2", TunnelMode::Webhook, None, NOW + 31_000),
            Err(TunnelError::InviteUsed(_))
        ));

        // Sleep/wake rebind keeps the same slug and owner transitions to peer-2.
        let rebound = reg
            .rebind_session("worker-alpha", &claimed.rebind_secret, "peer-2", NOW + 500_000)
            .expect("rebind");
        assert_eq!(rebound.owner_peer, "peer-2");
        assert_eq!(rebound.rebind_count, 1);

        // Peer-2 disconnecting tears down the ephemeral session automatically.
        let torn = reg.teardown_peer("peer-2", NOW + 510_000);
        assert_eq!(torn, vec!["worker-alpha".to_string()]);
        assert!(matches!(
            reg.poll_events("worker-alpha", 0, NOW + 511_000),
            Err(TunnelError::Closed(_))
        ));
    }
}
