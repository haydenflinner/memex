//! Ephemeral reverse pre-naming invites and one-time 5-minute QR tokens.
//!
//! Harvests two MIT-licensed UX patterns from `cablehead/pai-sho` onto Memex's
//! zero-root `iroh` / `memex/mesh/0` transport:
//!
//! 1. **Reverse pre-naming (`invite --as <name>`)**: an operator reserves a
//!    DNS-label slug before an ephemeral worker or page session boots. When
//!    the worker starts, or wakes after sleep with a new endpoint ID, it binds
//!    or rebinds `<name>` automatically without changing the route.
//! 2. **One-time 5-minute `--qr` invite tokens**: single-use tokens capped at
//!    300 seconds (`ONE_TIME_QR_TTL_MS`). The first valid claim consumes the
//!    token and returns a `rebind_secret`; any replay or expired claim fails
//!    closed.
//!
//! No part of this module installs a TUN device, VPN profile, route, or
//! `/etc/resolver/` entry.

use std::collections::{BTreeMap, BTreeSet};

/// One-time QR invite token ceiling: 5 minutes in milliseconds.
pub const ONE_TIME_QR_TTL_MS: u64 = 5 * 60 * 1000;

/// Default ephemeral session TTL: 30 minutes in milliseconds.
pub const DEFAULT_SESSION_TTL_MS: u64 = 30 * 60 * 1000;

/// Wire prefix for one-time tunnel invite tokens.
pub const INVITE_PREFIX: &str = "vti_1";

/// Constant-time byte comparison for invite and rebind secrets.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Validates a tunnel slug as a lowercase DNS label (`1..=63` ASCII `[a-z0-9-]`,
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

/// Validates a Memex page path (`shelf/page` or plain slug without whitespace
/// or traversal segments).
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

/// Why an ephemeral invite or rebind operation was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InviteError {
    BadSlug(String),
    BadPage(String),
    SlugReserved(String),
    BadToken,
    NotFound(String),
    Expired(String),
    AlreadyUsed(String),
    BadRebindSecret,
    Revoked(String),
}

impl InviteError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadSlug(_) => "bad_slug",
            Self::BadPage(_) => "bad_page",
            Self::SlugReserved(_) => "slug_reserved",
            Self::BadToken => "bad_token",
            Self::NotFound(_) => "not_found",
            Self::Expired(_) => "expired",
            Self::AlreadyUsed(_) => "already_used",
            Self::BadRebindSecret => "bad_rebind_secret",
            Self::Revoked(_) => "revoked",
        }
    }
}

impl std::fmt::Display for InviteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadSlug(s) => write!(f, "invalid tunnel slug {s:?}: use 1-63 lowercase letters, digits, or hyphens"),
            Self::BadPage(p) => write!(f, "invalid page path {p:?}"),
            Self::SlugReserved(s) => write!(f, "tunnel slug {s:?} is already active"),
            Self::BadToken => f.write_str("malformed one-time invite token"),
            Self::NotFound(s) => write!(f, "invite or slug {s:?} not found"),
            Self::Expired(s) => write!(f, "invite {s:?} expired"),
            Self::AlreadyUsed(s) => write!(f, "one-time invite {s:?} was already consumed"),
            Self::BadRebindSecret => f.write_str("rebind secret did not match"),
            Self::Revoked(s) => write!(f, "invite or slug {s:?} was revoked"),
        }
    }
}

/// A reverse pre-named invite (`invite --as <name>`) paired with a single-use
/// 5-minute QR token and sleep/wake rebind handle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReverseInvite {
    pub id: String,
    pub slug: String,
    pub page: String,
    pub issued_by: String,
    pub token: String,
    pub rebind_secret: String,
    pub issued_at_ms: u64,
    pub expires_at_ms: u64,
    pub consumed_at_ms: Option<u64>,
    pub bound_endpoint: Option<String>,
    pub rebind_count: u32,
    pub qr_uri: String,
}

/// Receipt returned once a booting worker claims a 5-minute one-time QR token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimReceipt {
    pub invite_id: String,
    pub slug: String,
    pub page: String,
    pub endpoint_id: String,
    pub rebind_secret: String,
    pub claimed_at_ms: u64,
    pub expires_at_ms: u64,
}

/// Receipt returned when a pre-named session rebinds across sleep/wake.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RebindReceipt {
    pub invite_id: String,
    pub slug: String,
    pub previous_endpoint: Option<String>,
    pub endpoint_id: String,
    pub rebind_count: u32,
    pub rebound_at_ms: u64,
}

/// Formats the compact URI encoded inside a `--qr` invite code.
pub fn format_qr_uri(slug: &str, page: &str, token: &str, expires_at_ms: u64) -> String {
    format!("memex+tunnel://invite?as={slug}&page={page}&tok={token}&exp={expires_at_ms}")
}

/// Deterministic compact ASCII QR-style block card for CLI `--qr` output.
/// Uses an FNV-1a-seeded 21x21 module matrix with standard finder corners so
/// terminals and tests get a visual, zero-dependency preview alongside the URI.
pub fn render_ascii_qr_card(uri: &str) -> String {
    const N: usize = 21;
    let mut grid = [[false; N]; N];
    let stamp_finder = |g: &mut [[bool; N]; N], r0: usize, c0: usize| {
        for r in 0..7 {
            for c in 0..7 {
                let edge = r == 0 || r == 6 || c == 0 || c == 6;
                let core = (2..=4).contains(&r) && (2..=4).contains(&c);
                g[r0 + r][c0 + c] = edge || core;
            }
        }
    };
    stamp_finder(&mut grid, 0, 0);
    stamp_finder(&mut grid, 0, N - 7);
    stamp_finder(&mut grid, N - 7, 0);

    let mut hash: u64 = 0xcbf29ce484222325;
    for b in uri.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let mut state = hash ^ 0x9e3779b97f4a7c15;
    for (r, row) in grid.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            let in_finder = (r < 8 && c < 8)
                || (r < 8 && c >= N - 8)
                || (r >= N - 8 && c < 8);
            if in_finder {
                continue;
            }
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            *cell = (state & 1) == 1;
        }
    }

    let mut out = String::new();
    for r in 0..N {
        for c in 0..N {
            out.push_str(if grid[r][c] { "##" } else { "  " });
        }
        out.push('\n');
    }
    out
}

/// Deterministic, non-predictable-with-nonce token helper that requires zero
/// extra crates and works identically in pure unit tests and native binaries.
fn derive_hex(domain: &str, seed: &str, seq: u64, now_ms: u64) -> String {
    // 128-bit Sip-style dual-lane mixing over domain + seed + seq + timestamp.
    let mut h1: u64 = 0xcbf29ce484222325 ^ seq.wrapping_mul(0x9e3779b97f4a7c15);
    let mut h2: u64 = 0x84222325cbf29ce4 ^ now_ms.wrapping_mul(0xbf58476d1ce4e5b9);
    for (i, b) in domain
        .as_bytes()
        .iter()
        .chain(b"|")
        .chain(seed.as_bytes())
        .enumerate()
    {
        h1 ^= (*b as u64).wrapping_add(i as u64);
        h1 = h1.wrapping_mul(0x100000001b3).rotate_left(13);
        h2 ^= (*b as u64).wrapping_mul(0x94d049bb133111eb);
        h2 = h2.wrapping_mul(0x100000001b3).rotate_right(17);
    }
    h1 ^= h2.rotate_left(29);
    h2 ^= h1.rotate_right(31);
    format!("{h1:016x}{h2:016x}")
}

/// In-memory store for reverse pre-named invites, one-time 5-minute QR tokens,
/// and sleep/wake endpoint bindings.
#[derive(Clone, Debug, Default)]
pub struct ReverseInviteStore {
    seq: u64,
    nonce_salt: String,
    invites_by_slug: BTreeMap<String, ReverseInvite>,
    slug_by_id: BTreeMap<String, String>,
    revoked_slugs: BTreeSet<String>,
}

impl ReverseInviteStore {
    pub fn new(nonce_salt: impl Into<String>) -> Self {
        Self {
            seq: 0,
            nonce_salt: nonce_salt.into(),
            invites_by_slug: BTreeMap::new(),
            slug_by_id: BTreeMap::new(),
            revoked_slugs: BTreeSet::new(),
        }
    }

    /// Issue a reverse pre-named invite (`invite --as <slug>`) with a
    /// single-use 5-minute (`<= 300_000 ms`) QR token.
    // r[impl tunnel.ephemeral.invite]
    pub fn issue_invite(
        &mut self,
        slug: &str,
        page: &str,
        issued_by: &str,
        ttl_ms: Option<u64>,
        now_ms: u64,
    ) -> Result<ReverseInvite, InviteError> {
        let slug = slug.trim();
        if !is_valid_slug(slug) {
            return Err(InviteError::BadSlug(slug.to_string()));
        }
        let page = page.trim();
        if !is_valid_page(page) {
            return Err(InviteError::BadPage(page.to_string()));
        }
        self.prune_expired(now_ms);
        if let Some(existing) = self.invites_by_slug.get(slug) {
            if existing.bound_endpoint.is_some() || now_ms < existing.expires_at_ms {
                return Err(InviteError::SlugReserved(slug.to_string()));
            }
        }
        self.revoked_slugs.remove(slug);
        self.seq += 1;
        let clamped_ttl = ttl_ms
            .unwrap_or(ONE_TIME_QR_TTL_MS)
            .clamp(1_000, ONE_TIME_QR_TTL_MS);
        let id = format!(
            "inv_{}",
            &derive_hex("invite-id", &format!("{}:{slug}:{page}", self.nonce_salt), self.seq, now_ms)
                [..12]
        );
        let secret = derive_hex(
            "invite-tok",
            &format!("{}:{id}:{slug}:{issued_by}", self.nonce_salt),
            self.seq,
            now_ms,
        );
        let rebind_secret = derive_hex(
            "rebind-sec",
            &format!("{}:{id}:{slug}:{page}", self.nonce_salt),
            self.seq,
            now_ms,
        );
        let token = format!("{INVITE_PREFIX}.{id}.{secret}");
        let expires_at_ms = now_ms.saturating_add(clamped_ttl);
        let qr_uri = format_qr_uri(slug, page, &token, expires_at_ms);
        let invite = ReverseInvite {
            id: id.clone(),
            slug: slug.to_string(),
            page: page.to_string(),
            issued_by: issued_by.to_string(),
            token,
            rebind_secret,
            issued_at_ms: now_ms,
            expires_at_ms,
            consumed_at_ms: None,
            bound_endpoint: None,
            rebind_count: 0,
            qr_uri,
        };
        self.slug_by_id.insert(id, slug.to_string());
        self.invites_by_slug.insert(slug.to_string(), invite.clone());
        Ok(invite)
    }

    /// Claim a one-time 5-minute QR token when an ephemeral worker boots.
    /// Consumes the token permanently; replay or expiry fails closed.
    // r[impl tunnel.ephemeral.invite]
    pub fn claim_qr(
        &mut self,
        token: &str,
        endpoint_id: &str,
        now_ms: u64,
    ) -> Result<ClaimReceipt, InviteError> {
        let mut parts = token.trim().split('.');
        let prefix = parts.next().unwrap_or("");
        let id = parts.next().unwrap_or("");
        let provided_secret = parts.next().unwrap_or("");
        if prefix != INVITE_PREFIX || id.is_empty() || provided_secret.is_empty() || parts.next().is_some() {
            return Err(InviteError::BadToken);
        }
        let Some(slug) = self.slug_by_id.get(id).cloned() else {
            return Err(InviteError::NotFound(id.to_string()));
        };
        if self.revoked_slugs.contains(&slug) {
            return Err(InviteError::Revoked(slug));
        }
        let Some(inv) = self.invites_by_slug.get_mut(&slug) else {
            return Err(InviteError::NotFound(slug));
        };
        if !ct_eq(inv.token.as_bytes(), token.trim().as_bytes()) {
            return Err(InviteError::BadToken);
        }
        if inv.consumed_at_ms.is_some() {
            return Err(InviteError::AlreadyUsed(inv.id.clone()));
        }
        if now_ms >= inv.expires_at_ms {
            return Err(InviteError::Expired(inv.id.clone()));
        }
        inv.consumed_at_ms = Some(now_ms);
        inv.bound_endpoint = Some(endpoint_id.to_string());
        Ok(ClaimReceipt {
            invite_id: inv.id.clone(),
            slug: inv.slug.clone(),
            page: inv.page.clone(),
            endpoint_id: endpoint_id.to_string(),
            rebind_secret: inv.rebind_secret.clone(),
            claimed_at_ms: now_ms,
            expires_at_ms: inv.expires_at_ms,
        })
    }

    /// Rebind an already-claimed reverse pre-named slug to a new endpoint ID
    /// across laptop sleep/wake without breaking the `<name>` route.
    // r[impl tunnel.ephemeral.invite]
    pub fn rebind(
        &mut self,
        slug: &str,
        new_endpoint_id: &str,
        rebind_secret: &str,
        now_ms: u64,
    ) -> Result<RebindReceipt, InviteError> {
        let slug = slug.trim();
        if self.revoked_slugs.contains(slug) {
            return Err(InviteError::Revoked(slug.to_string()));
        }
        let Some(inv) = self.invites_by_slug.get_mut(slug) else {
            return Err(InviteError::NotFound(slug.to_string()));
        };
        if !ct_eq(inv.rebind_secret.as_bytes(), rebind_secret.trim().as_bytes()) {
            return Err(InviteError::BadRebindSecret);
        }
        let previous = inv.bound_endpoint.replace(new_endpoint_id.to_string());
        inv.rebind_count += 1;
        Ok(RebindReceipt {
            invite_id: inv.id.clone(),
            slug: inv.slug.clone(),
            previous_endpoint: previous,
            endpoint_id: new_endpoint_id.to_string(),
            rebind_count: inv.rebind_count,
            rebound_at_ms: now_ms,
        })
    }

    /// Resolve a pre-named slug to its currently bound endpoint ID.
    pub fn resolve(&self, slug: &str) -> Option<&str> {
        if self.revoked_slugs.contains(slug) {
            return None;
        }
        self.invites_by_slug
            .get(slug)
            .and_then(|inv| inv.bound_endpoint.as_deref())
    }

    /// Revoke and tear down a pre-named slug immediately.
    // r[impl tunnel.ephemeral.teardown]
    pub fn revoke(&mut self, slug: &str) -> bool {
        self.revoked_slugs.insert(slug.to_string());
        if let Some(inv) = self.invites_by_slug.remove(slug) {
            self.slug_by_id.remove(&inv.id);
            return true;
        }
        false
    }

    /// Remove unclaimed invites past their 5-minute TTL.
    pub fn prune_expired(&mut self, now_ms: u64) {
        let expired: Vec<(String, String)> = self
            .invites_by_slug
            .iter()
            .filter(|(_, inv)| inv.bound_endpoint.is_none() && now_ms >= inv.expires_at_ms)
            .map(|(slug, inv)| (slug.clone(), inv.id.clone()))
            .collect();
        for (slug, id) in expired {
            self.invites_by_slug.remove(&slug);
            self.slug_by_id.remove(&id);
        }
    }

    pub fn active_count(&self) -> usize {
        self.invites_by_slug.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_766_150_400_000;

    // r[verify tunnel.ephemeral.invite]
    #[test]
    fn reverse_invite_validates_slug_and_caps_qr_ttl_at_five_minutes() {
        let mut store = ReverseInviteStore::new("unit-salt");
        assert!(matches!(
            store.issue_invite("-bad", "ops/hooks", "owner", None, NOW),
            Err(InviteError::BadSlug(_))
        ));
        assert!(matches!(
            store.issue_invite("UPPER", "ops/hooks", "owner", None, NOW),
            Err(InviteError::BadSlug(_))
        ));
        assert!(matches!(
            store.issue_invite("webhook-1", "../escape", "owner", None, NOW),
            Err(InviteError::BadPage(_))
        ));

        let inv = store
            .issue_invite("webhook-1", "parts/tunnel", "owner", Some(999_999), NOW)
            .expect("issue invite");
        assert_eq!(inv.slug, "webhook-1");
        assert_eq!(inv.expires_at_ms, NOW + ONE_TIME_QR_TTL_MS);
        assert!(inv.token.starts_with("vti_1."));
        assert!(inv.qr_uri.starts_with("memex+tunnel://invite?as=webhook-1&"));
        let card = render_ascii_qr_card(&inv.qr_uri);
        assert_eq!(card.lines().count(), 21);
    }

    // r[verify tunnel.ephemeral.invite]
    #[test]
    fn one_time_qr_token_consumes_once_and_rejects_replay_and_expiry() {
        let mut store = ReverseInviteStore::new("replay-salt");
        let inv = store
            .issue_invite("preview-demo", "parts/tunnel", "owner", None, NOW)
            .expect("issue");
        assert_eq!(store.resolve("preview-demo"), None);

        let claim = store
            .claim_qr(&inv.token, "ep-boot-1", NOW + 15_000)
            .expect("first claim succeeds");
        assert_eq!(claim.slug, "preview-demo");
        assert_eq!(store.resolve("preview-demo"), Some("ep-boot-1"));

        // Replay must fail closed.
        assert!(matches!(
            store.claim_qr(&inv.token, "ep-boot-2", NOW + 16_000),
            Err(InviteError::AlreadyUsed(_))
        ));

        // Expiry at 5 minutes must fail closed.
        let inv2 = store
            .issue_invite("late-worker", "parts/tunnel", "owner", None, NOW)
            .expect("issue 2");
        assert!(matches!(
            store.claim_qr(&inv2.token, "ep-late", NOW + ONE_TIME_QR_TTL_MS),
            Err(InviteError::Expired(_))
        ));
    }

    // r[verify tunnel.ephemeral.invite]
    // r[verify tunnel.ephemeral.teardown]
    #[test]
    fn sleep_wake_rebind_updates_endpoint_and_revoke_tears_down() {
        let mut store = ReverseInviteStore::new("rebind-salt");
        let inv = store
            .issue_invite("laptop-hook", "parts/tunnel", "owner", None, NOW)
            .expect("issue");
        let claim = store
            .claim_qr(&inv.token, "ep-before-sleep", NOW + 5_000)
            .expect("claim");

        // Wrong rebind secret is rejected.
        assert!(matches!(
            store.rebind("laptop-hook", "ep-after-wake", "wrong-secret", NOW + 600_000),
            Err(InviteError::BadRebindSecret)
        ));

        // Valid rebind succeeds even after the 5-minute initial QR window elapsed.
        let reb = store
            .rebind("laptop-hook", "ep-after-wake", &claim.rebind_secret, NOW + 600_000)
            .expect("rebind after wake");
        assert_eq!(reb.previous_endpoint.as_deref(), Some("ep-before-sleep"));
        assert_eq!(reb.endpoint_id, "ep-after-wake");
        assert_eq!(reb.rebind_count, 1);
        assert_eq!(store.resolve("laptop-hook"), Some("ep-after-wake"));

        // Revoke removes the route immediately and refuses subsequent rebinds.
        assert!(store.revoke("laptop-hook"));
        assert_eq!(store.resolve("laptop-hook"), None);
        assert!(matches!(
            store.rebind("laptop-hook", "ep-after-revoke", &claim.rebind_secret, NOW + 610_000),
            Err(InviteError::Revoked(_))
        ));
    }
}
