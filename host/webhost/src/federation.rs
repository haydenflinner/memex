//! Open Castle Federation Protocol (`nina-fed/2-pq`).
//!
//! Pure, `laravel`-free wire types and hybrid post-quantum cryptography built
//! on [`literate_seal::pqhybrid`] so both `literate-webhost` and independent
//! third-party Nina implementations can federate over plain HTTPS (directly,
//! through a tunnel, or pull-only from behind NAT).
//!
//! Cryptographic contract (post-quantum before persistence or transmission):
//! - **Authentication:** Every persisted or transmitted invite, join request,
//!   envelope, and pull auth token carries a dual [`HybridSignature`]
//!   (`Ed25519 + FIPS 204 ML-DSA-65`). Verification requires BOTH signatures
//!   to pass.
//! - **Confidentiality (HNDL defense):** Private Castle envelopes are sealed
//!   end-to-end with [`PqSealedBox`] (`X-Wing draft-06`: `X25519 + FIPS 203
//!   ML-KEM-768`, combined into `AES-256-GCM`) before persisting to SQLite or
//!   leaving the host. Hosts and relays stay blind to plaintext.
//! - **Separation from keepers (`spec/chapters/11-remotes.typ`):** Castles
//!   federate signed announcements and sealed envelopes between web hosts;
//!   keepers still never replicate objects to each other (`remote.client-mediated`).
//! - **Canonical names:** Envelopes carry immutable `sender_person_id` and
//!   host-qualified `host/person_id/name` addresses, never bare `@handles`.

use literate_seal::{
    b64u,
    hybrid::PUBLIC_KEY_LEN as XWING_PUBLIC_KEY_LEN,
    pqhybrid::{
        HybridIdentity, HybridSignature, HybridVerifyingKey, PqSealedBox, HYBRID_BOX_SUITE,
        HYBRID_SIGN_SUITE,
    },
    unb64, unb64u,
};
use serde::{Deserialize, Serialize};

/// Protocol version identifier advertised in `/.well-known/nina-federation.json`.
pub const FED_PROTOCOL: &str = "nina-fed/2-pq";

/// Hybrid post-quantum cipher suite id advertised in manifests.
pub const FED_SUITE: &str = HYBRID_BOX_SUITE;

/// Maximum clock skew / replay window for signed pull requests (5 minutes).
pub const PULL_AUTH_WINDOW_MS: i64 = 5 * 60 * 1000;

/// Host-level hybrid post-quantum identity (`Ed25519 + ML-DSA-65` signing and
/// `X-Wing X25519 + ML-KEM-768` key encapsulation) for one federated Castle host.
#[derive(Clone)]
pub struct FedIdentity {
    /// Canonical host name (e.g. `nina.family`, `vannevar.tech`).
    pub host: String,
    /// Human-readable display name (e.g. `Nina`, `Vannevar`).
    pub display_name: String,
    /// Public HTTP(S) base URL where this host's `/_fed/v1/*` routes are reachable
    /// (may be a direct origin or a tunnel URL; empty for pull-only NAT nodes).
    pub base_url: String,
    /// Optional iroh keeper endpoint ID for direct peer-assisted sync.
    pub keeper_endpoint: Option<String>,
    /// Hybrid PQ signing + KEM identity derived from one 32-byte master seed.
    hybrid: HybridIdentity,
}

impl std::fmt::Debug for FedIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FedIdentity")
            .field("host", &self.host)
            .field("display_name", &self.display_name)
            .field("base_url", &self.base_url)
            .field("fingerprint", &self.fingerprint())
            .finish()
    }
}

impl FedIdentity {
    /// Build a deterministic hybrid PQ identity from one 32-byte master seed
    /// (e.g. from `/etc/nina/webhost-fed.key` or test fixtures).
    pub fn from_seed(
        host: impl Into<String>,
        display_name: impl Into<String>,
        base_url: impl Into<String>,
        seed: [u8; 32],
    ) -> Self {
        let hybrid = HybridIdentity::from_master_seed(seed).expect("valid master seed");
        Self {
            host: host.into(),
            display_name: display_name.into(),
            base_url: base_url.into(),
            keeper_endpoint: None,
            hybrid,
        }
    }

    /// Generate a fresh random hybrid PQ identity using OS randomness.
    pub fn generate(
        host: impl Into<String>,
        display_name: impl Into<String>,
        base_url: impl Into<String>,
    ) -> Result<Self, String> {
        let hybrid = HybridIdentity::generate().map_err(|e| format!("keygen failed: {e}"))?;
        Ok(Self {
            host: host.into(),
            display_name: display_name.into(),
            base_url: base_url.into(),
            keeper_endpoint: None,
            hybrid,
        })
    }

    pub fn with_keeper_endpoint(mut self, endpoint: impl Into<String>) -> Self {
        self.keeper_endpoint = Some(endpoint.into());
        self
    }

    pub fn verifying_key(&self) -> HybridVerifyingKey {
        self.hybrid.verifying_key()
    }

    pub fn fingerprint(&self) -> String {
        self.hybrid.fingerprint()
    }

    pub fn kem_public_b64(&self) -> String {
        self.hybrid.kem_public_b64()
    }

    pub fn kem_public_bytes(&self) -> &[u8; XWING_PUBLIC_KEY_LEN] {
        self.hybrid.kem_public_bytes()
    }

    pub fn sign(&self, domain: &[u8], msg: &[u8]) -> HybridSignature {
        self.hybrid.sign(domain, msg)
    }

    /// Seal a private payload for one or more recipient hosts (`(host, xwing_pub_bytes)`)
    /// bound to `(castle_id, sender_host, sender_person_id)` AAD using X-Wing + AES-256-GCM.
    pub fn seal_payload(
        &self,
        castle_id: &str,
        sender_person_id: &str,
        plaintext: &[u8],
        recipients: &[(&str, &[u8])],
    ) -> Result<PqSealedBox, String> {
        let aad = sealed_payload_aad(castle_id, &self.host, sender_person_id);
        PqSealedBox::seal(&aad, plaintext, recipients).map_err(|e| e.to_string())
    }

    /// Open a received `PqSealedBox` envelope payload addressed to this host.
    pub fn open_payload(
        &self,
        castle_id: &str,
        sender_host: &str,
        sender_person_id: &str,
        boxed: &PqSealedBox,
    ) -> Result<Vec<u8>, String> {
        let aad = sealed_payload_aad(castle_id, sender_host, sender_person_id);
        boxed
            .open(&self.host, self.hybrid.kem_key(), &aad)
            .map_err(|e| e.to_string())
    }

    /// Build the public discovery document served at `/.well-known/nina-federation.json`.
    pub fn manifest(&self) -> FedManifest {
        let base = self.base_url.trim_end_matches('/');
        FedManifest {
            protocol: FED_PROTOCOL.to_owned(),
            suite: FED_SUITE.to_owned(),
            host: self.host.clone(),
            display_name: self.display_name.clone(),
            signing_key: self.verifying_key(),
            kem_xwing_b64: self.kem_public_b64(),
            fingerprint: self.fingerprint(),
            keeper_endpoint: self.keeper_endpoint.clone(),
            inbox_url: if base.is_empty() {
                String::new()
            } else {
                format!("{base}/_fed/v1/inbox")
            },
            castles_url: if base.is_empty() {
                String::new()
            } else {
                format!("{base}/_fed/v1/castles")
            },
        }
    }
}

pub fn sealed_payload_aad(castle_id: &str, sender_host: &str, sender_person_id: &str) -> Vec<u8> {
    format!("nina-fed/2-pq/box\0{castle_id}\0{sender_host}\0{sender_person_id}").into_bytes()
}

/// Public discovery manifest served at `GET /.well-known/nina-federation.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FedManifest {
    pub protocol: String,
    pub suite: String,
    pub host: String,
    pub display_name: String,
    pub signing_key: HybridVerifyingKey,
    pub kem_xwing_b64: String,
    pub fingerprint: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keeper_endpoint: Option<String>,
    pub inbox_url: String,
    pub castles_url: String,
}

impl FedManifest {
    pub fn validate(&self) -> Result<(), String> {
        if self.protocol != FED_PROTOCOL {
            return Err(format!("unsupported federation protocol `{}`", self.protocol));
        }
        if self.suite != FED_SUITE {
            return Err(format!("unsupported federation suite `{}`", self.suite));
        }
        let fp = self
            .signing_key
            .fingerprint()
            .map_err(|e| format!("invalid manifest signing key: {e}"))?;
        if fp != self.fingerprint {
            return Err("manifest fingerprint does not match hybrid signing key".into());
        }
        let kem = unb64(&self.kem_xwing_b64).map_err(|e| format!("invalid kem_xwing_b64: {e}"))?;
        if kem.len() != XWING_PUBLIC_KEY_LEN {
            return Err("manifest X-Wing KEM public key has invalid length".into());
        }
        Ok(())
    }

    pub fn kem_public_bytes(&self) -> Result<[u8; XWING_PUBLIC_KEY_LEN], String> {
        let raw = unb64(&self.kem_xwing_b64).map_err(|e| format!("invalid kem_xwing_b64: {e}"))?;
        raw.try_into()
            .map_err(|_| "manifest X-Wing KEM public key must be 1216 bytes".to_owned())
    }
}

/// Role a federated host holds inside a Castle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CastleRole {
    Read,
    Write,
    Relay,
}

impl CastleRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::Relay => "relay",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "read" => Some(Self::Read),
            "write" => Some(Self::Write),
            "relay" => Some(Self::Relay),
            _ => None,
        }
    }

    pub fn can_write(self) -> bool {
        matches!(self, Self::Write | Self::Relay)
    }
}

/// Hybrid PQ signed capability token minted by a Castle's origin host to admit one peer host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastleInvite {
    pub invite_id: String,
    /// Canonical Castle address `<origin_host>/<slug>`.
    pub castle_id: String,
    pub origin_host: String,
    pub origin_base_url: String,
    pub origin_fingerprint: String,
    pub member_host: String,
    pub role: CastleRole,
    pub issued_at: i64,
    pub expires_at: i64,
    pub signature: HybridSignature,
}

impl CastleInvite {
    pub fn sign(
        origin: &FedIdentity,
        slug: &str,
        member_host: impl Into<String>,
        role: CastleRole,
        issued_at: i64,
        expires_at: i64,
    ) -> Result<Self, String> {
        if !valid_slug(slug) {
            return Err(format!("invalid castle slug `{slug}`"));
        }
        let member_host = member_host.into();
        if !valid_host(&member_host) {
            return Err(format!("invalid member host `{member_host}`"));
        }
        let castle_id = format!("{}/{slug}", origin.host);
        let invite_id = blake3::hash(
            format!("inv:{castle_id}:{member_host}:{issued_at}:{expires_at}").as_bytes(),
        )
        .to_hex()[..24]
            .to_owned();

        let mut invite = Self {
            invite_id,
            castle_id,
            origin_host: origin.host.clone(),
            origin_base_url: origin.base_url.clone(),
            origin_fingerprint: origin.fingerprint(),
            member_host,
            role,
            issued_at,
            expires_at,
            signature: HybridSignature {
                suite: HYBRID_SIGN_SUITE.to_owned(),
                ed25519_b64: String::new(),
                ml_dsa_65_b64: String::new(),
            },
        };
        let bytes = invite.signing_bytes();
        invite.signature = origin.sign(b"nina-fed/2-pq/invite", &bytes);
        Ok(invite)
    }

    pub fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "nina-fed/2-pq/invite\0{}\0{}\0{}\0{}\0{}\0{}\0{}\0{}\0{}",
            self.invite_id,
            self.castle_id,
            self.origin_host,
            self.origin_base_url,
            self.origin_fingerprint,
            self.member_host,
            self.role.as_str(),
            self.issued_at,
            self.expires_at,
        )
        .into_bytes()
    }

    pub fn verify(
        &self,
        expected_origin_key: &HybridVerifyingKey,
        now_ms: i64,
    ) -> Result<(), String> {
        let expected_fp = expected_origin_key
            .fingerprint()
            .map_err(|e| format!("invalid origin key: {e}"))?;
        if self.origin_fingerprint != expected_fp {
            return Err("invite origin key fingerprint does not match pinned origin key".into());
        }
        if now_ms > self.expires_at {
            return Err("castle invite expired".into());
        }
        let expected_prefix = format!("{}/", self.origin_host);
        if !self.castle_id.starts_with(&expected_prefix) {
            return Err("castle_id does not match origin_host".into());
        }
        expected_origin_key
            .verify(b"nina-fed/2-pq/invite", &self.signing_bytes(), &self.signature)
            .map_err(|e| format!("invite hybrid signature verification failed: {e}"))
    }
}

/// Request body sent to `POST /_fed/v1/castles/join` by a joining host.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CastleJoinRequest {
    pub invite: CastleInvite,
    pub member_manifest: FedManifest,
    pub joined_at: i64,
    /// Hybrid `Ed25519 + ML-DSA-65` signature by `member_manifest.signing_key`.
    pub member_signature: HybridSignature,
}

impl CastleJoinRequest {
    pub fn sign(member: &FedIdentity, invite: CastleInvite, joined_at: i64) -> Self {
        let member_manifest = member.manifest();
        let mut req = Self {
            invite,
            member_manifest,
            joined_at,
            member_signature: HybridSignature {
                suite: HYBRID_SIGN_SUITE.to_owned(),
                ed25519_b64: String::new(),
                ml_dsa_65_b64: String::new(),
            },
        };
        let bytes = req.member_signing_bytes();
        req.member_signature = member.sign(b"nina-fed/2-pq/join", &bytes);
        req
    }

    pub fn member_signing_bytes(&self) -> Vec<u8> {
        format!(
            "nina-fed/2-pq/join\0{}\0{}\0{}\0{}\0{}\0{}",
            self.invite.invite_id,
            self.invite.castle_id,
            self.member_manifest.host,
            self.member_manifest.fingerprint,
            self.member_manifest.kem_xwing_b64,
            self.joined_at,
        )
        .into_bytes()
    }

    pub fn verify(
        &self,
        origin_key: &HybridVerifyingKey,
        now_ms: i64,
    ) -> Result<HybridVerifyingKey, String> {
        self.invite.verify(origin_key, now_ms)?;
        self.member_manifest.validate()?;
        if self.member_manifest.host != self.invite.member_host {
            return Err("joining manifest host does not match invite member_host".into());
        }
        self.member_manifest
            .signing_key
            .verify(
                b"nina-fed/2-pq/join",
                &self.member_signing_bytes(),
                &self.member_signature,
            )
            .map_err(|e| format!("member hybrid signature verification failed: {e}"))?;
        Ok(self.member_manifest.signing_key.clone())
    }
}

/// One hybrid-PQ-signed, hash-chained federation envelope delivered to
/// `POST /_fed/v1/inbox` or pulled from `GET /_fed/v1/castles/{slug}/log`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FedEnvelope {
    /// Unique idempotency ID for deduplication across retries.
    pub envelope_id: String,
    /// Canonical Castle ID `<origin_host>/<slug>`.
    pub castle_id: String,
    /// Originating host that signed this envelope.
    pub sender_host: String,
    /// Immutable person ID (never a bare host-local `@handle`).
    pub sender_person_id: String,
    /// Envelope kind: `page_announce` | `sealed_envelope` | `note` | `castle_revoke`.
    pub kind: String,
    /// JSON payload (for `sealed_envelope`, carries a `PqSealedBox`).
    pub payload_json: String,
    /// Monotonic sequence number in the Castle log.
    pub seq: i64,
    /// Blake3 content hash of the previous envelope in this Castle (or `""` for seq 1).
    pub prev_hash: String,
    /// Unix timestamp in ms when signed.
    pub sent_at: i64,
    /// Dual `Ed25519 + FIPS 204 ML-DSA-65` signature by `sender_host`.
    pub signature: HybridSignature,
}

impl FedEnvelope {
    pub fn sign(
        sender: &FedIdentity,
        castle_id: impl Into<String>,
        sender_person_id: impl Into<String>,
        kind: impl Into<String>,
        payload_json: impl Into<String>,
        seq: i64,
        prev_hash: impl Into<String>,
        sent_at: i64,
    ) -> Result<Self, String> {
        let sender_person_id = sender_person_id.into();
        if sender_person_id.is_empty() || sender_person_id.starts_with('@') {
            return Err("sender_person_id must be an immutable person ID, never a bare @handle".into());
        }
        let castle_id = castle_id.into();
        let kind = kind.into();
        let payload_json = payload_json.into();
        let prev_hash = prev_hash.into();
        let envelope_id = blake3::hash(
            format!(
                "env:{castle_id}:{}:{sender_person_id}:{kind}:{seq}:{sent_at}:{payload_json}",
                sender.host
            )
            .as_bytes(),
        )
        .to_hex()[..32]
            .to_owned();

        let mut env = Self {
            envelope_id,
            castle_id,
            sender_host: sender.host.clone(),
            sender_person_id,
            kind,
            payload_json,
            seq,
            prev_hash,
            sent_at,
            signature: HybridSignature {
                suite: HYBRID_SIGN_SUITE.to_owned(),
                ed25519_b64: String::new(),
                ml_dsa_65_b64: String::new(),
            },
        };
        let bytes = env.signing_bytes();
        env.signature = sender.sign(b"nina-fed/2-pq/env", &bytes);
        Ok(env)
    }

    pub fn signing_bytes(&self) -> Vec<u8> {
        format!(
            "nina-fed/2-pq/env\0{}\0{}\0{}\0{}\0{}\0{}\0{}\0{}\0{}",
            self.envelope_id,
            self.castle_id,
            self.sender_host,
            self.sender_person_id,
            self.kind,
            self.payload_json,
            self.seq,
            self.prev_hash,
            self.sent_at,
        )
        .into_bytes()
    }

    /// Content digest chained into the next envelope's `prev_hash`.
    pub fn content_hash(&self) -> String {
        let mut h = blake3::Hasher::new();
        h.update(&self.signing_bytes());
        h.update(b"\0");
        h.update(self.signature.ed25519_b64.as_bytes());
        h.update(b"\0");
        h.update(self.signature.ml_dsa_65_b64.as_bytes());
        h.finalize().to_hex().to_string()
    }

    pub fn verify(&self, sender_key: &HybridVerifyingKey) -> Result<(), String> {
        if self.sender_person_id.is_empty() || self.sender_person_id.starts_with('@') {
            return Err("sender_person_id must be an immutable person ID, not a @handle".into());
        }
        sender_key
            .verify(b"nina-fed/2-pq/env", &self.signing_bytes(), &self.signature)
            .map_err(|e| format!("envelope hybrid signature verification failed: {e}"))
    }
}

/// Hybrid-PQ-signed request header (`X-Nina-Fed-Auth`) authenticating an outbound
/// pull request `GET /_fed/v1/castles/{slug}/log?after={after}` from a member host.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PullAuth {
    pub member_host: String,
    pub timestamp_ms: i64,
    pub signature: HybridSignature,
}

impl PullAuth {
    pub fn sign(member: &FedIdentity, castle_id: &str, after: i64, timestamp_ms: i64) -> Self {
        let msg = pull_signing_bytes(&member.host, castle_id, after, timestamp_ms);
        Self {
            member_host: member.host.clone(),
            timestamp_ms,
            signature: member.sign(b"nina-fed/2-pq/pull", &msg),
        }
    }

    pub fn to_header_value(&self) -> String {
        let json = serde_json::to_vec(self).expect("PullAuth serializes");
        b64u(&json)
    }

    pub fn parse_header(raw: &str) -> Result<Self, String> {
        let bytes = unb64u(raw).map_err(|_| "invalid X-Nina-Fed-Auth base64url".to_owned())?;
        serde_json::from_slice(&bytes)
            .map_err(|e| format!("invalid X-Nina-Fed-Auth JSON payload: {e}"))
    }

    pub fn verify(
        &self,
        member_key: &HybridVerifyingKey,
        castle_id: &str,
        after: i64,
        now_ms: i64,
    ) -> Result<(), String> {
        if (now_ms - self.timestamp_ms).abs() > PULL_AUTH_WINDOW_MS {
            return Err("X-Nina-Fed-Auth timestamp outside replay window".into());
        }
        let msg = pull_signing_bytes(&self.member_host, castle_id, after, self.timestamp_ms);
        member_key
            .verify(b"nina-fed/2-pq/pull", &msg, &self.signature)
            .map_err(|e| format!("X-Nina-Fed-Auth hybrid signature verification failed: {e}"))
    }
}

fn pull_signing_bytes(member_host: &str, castle_id: &str, after: i64, ts: i64) -> Vec<u8> {
    format!("nina-fed/2-pq/pull\0{member_host}\0{castle_id}\0{after}\0{ts}").into_bytes()
}

/// Host-qualified canonical page address `host/person_id/name` (`spec/chapters/11-remotes.typ`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QualifiedPageName {
    pub host: String,
    pub person_id: String,
    pub name: String,
}

impl QualifiedPageName {
    pub fn parse(raw: &str) -> Result<Self, String> {
        let mut parts = raw.splitn(3, '/');
        let host = parts.next().unwrap_or("");
        let person_id = parts.next().unwrap_or("");
        let name = parts.next().unwrap_or("");
        if !valid_host(host) {
            return Err(format!("invalid host in qualified name `{raw}`"));
        }
        if person_id.is_empty() || person_id.starts_with('@') {
            return Err("qualified page name must carry immutable person_id, never @handle".into());
        }
        if name.is_empty() {
            return Err(format!("missing page name in `{raw}`"));
        }
        Ok(Self {
            host: host.to_owned(),
            person_id: person_id.to_owned(),
            name: name.to_owned(),
        })
    }
}

pub fn valid_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

pub fn valid_host(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 253
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-' | b':'))
}

pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn hex_decode(hex: &str) -> Result<Vec<u8>, String> {
    if hex.len() % 2 != 0 {
        return Err("odd hex length".into());
    }
    let b = hex.as_bytes();
    let mut out = Vec::with_capacity(b.len() / 2);
    for i in (0..b.len()).step_by(2) {
        let hi = nibble(b[i]).ok_or_else(|| "invalid hex".to_owned())?;
        let lo = nibble(b[i + 1]).ok_or_else(|| "invalid hex".to_owned())?;
        out.push((hi << 4) | lo);
    }
    Ok(out)
}

fn nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
