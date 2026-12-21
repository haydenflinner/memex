//! Signed QR pairing ticket generation, validation, and one-time redemption
//! for off-LAN encrypted `iroh` P2P daemon pairing (`memex.pair.v1`).
//!
//! Reuses the unpadded base64url `iroh` peer ticket string from
//! `host/prima-tunnel` and the `scan-qr-to-join` URL fragment pattern:
//! - Direct app URI: `memex-pair://v1#<b64url_payload>.<b64url_ed25519_sig>`
//! - Web link URI:   `https://app.vannevar.tech/#t=pair.<b64url_payload>.<b64url_ed25519_sig>`
//!
//! Zero new Cargo dependencies: signs and verifies via `literate-seal`'s
//! Ed25519 `IdentityKey` and hashes pairing commitments with `blake3`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use literate_seal::identity::{verify_sig, IdentityKey};
use literate_seal::{b64u, hex_lower, unb64u};
use serde::{Deserialize, Serialize};

pub const PAIR_PROTOCOL: &str = "memex.pair.v1";
pub const PAIR_URI_PREFIX: &str = "memex-pair://v1#";
pub const PAIR_FRAGMENT_MARKER: &str = "#t=pair.";
pub const DEFAULT_DAEMON_ALPN: &str = "lit/page-sync/1";
pub const DEFAULT_PAIR_TTL_MS: u64 = 10 * 60 * 1000;
pub const MIN_PAIR_TTL_MS: u64 = 1_000;
pub const MAX_PAIR_TTL_MS: u64 = 60 * 60 * 1000;
pub const MAX_CLOCK_SKEW_MS: u64 = 60_000;

/// Explicit typed error for QR pairing ticket generation and verification.
/// Never smuggles invalid states as empty strings or sentinel values.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[serde(tag = "code", rename_all = "snake_case")]
pub enum PairingTicketError {
    #[error("pairing ticket is empty")]
    Empty,
    #[error("invalid pairing ticket format: {message}")]
    InvalidFormat { message: String },
    #[error("unsupported pairing ticket version: {version}")]
    UnsupportedVersion { version: u8 },
    #[error("invalid pairing ticket encoding: {message}")]
    InvalidEncoding { message: String },
    #[error("pairing ticket signature verification failed")]
    InvalidSignature,
    #[error("pairing ticket expired at {expires_at_ms} (now {now_ms})")]
    Expired { expires_at_ms: u64, now_ms: u64 },
    #[error("pairing ticket issued in the future ({issued_at_ms} > {now_ms})")]
    NotYetValid { issued_at_ms: u64, now_ms: u64 },
    #[error("invalid peer iroh ticket: {message}")]
    InvalidPeerTicket { message: String },
    #[error("invalid relay URL: {message}")]
    InvalidRelayUrl { message: String },
    #[error("pairing secret must not be empty")]
    EmptyPairingSecret,
    #[error("pairing ticket '{ticket_id}' was already redeemed")]
    AlreadyRedeemed { ticket_id: String },
}

/// Signed payload embedded in a `memex.pair.v1` QR pairing ticket.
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

/// Output returned when minting a new signed QR pairing ticket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MintedPairingTicket {
    pub uri: String,
    pub share_url: String,
    pub signature_b64u: String,
    pub payload_b64u: String,
    pub secret_commitment: String,
    pub payload: PairingTicketPayload,
}

/// Verified pairing ticket produced after cryptographic and policy checks pass.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerifiedPairingTicket {
    pub payload: PairingTicketPayload,
    pub signature_b64u: String,
    pub secret_commitment: String,
}

/// Validate a peer `iroh` ticket (64-hex `EndpointId` or unpadded base64url
/// `EndpointAddr` as emitted by `prima-tunnel` and `literate-bridge`).
pub fn validate_peer_ticket(raw: &str) -> Result<String, PairingTicketError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(PairingTicketError::InvalidPeerTicket {
            message: "peer_ticket must not be empty".into(),
        });
    }
    if trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(trimmed.to_ascii_lowercase());
    }
    let decoded = unb64u(trimmed).map_err(|_| PairingTicketError::InvalidPeerTicket {
        message: "peer_ticket must be 64-char hex EndpointId or unpadded base64url EndpointAddr"
            .into(),
    })?;
    if decoded.len() < 16 {
        return Err(PairingTicketError::InvalidPeerTicket {
            message: "peer_ticket payload is too short".into(),
        });
    }
    Ok(trimmed.to_owned())
}

/// Enforce secure relay URLs: empty (direct), `https://`, or loopback `http://`.
pub fn validate_relay_url(raw: &str) -> Result<String, PairingTicketError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    if let Some(rest) = trimmed.strip_prefix("https://") {
        let host = rest.split(['/', ':', '?']).next().unwrap_or("");
        if host.is_empty() || trimmed.chars().any(char::is_whitespace) {
            return Err(PairingTicketError::InvalidRelayUrl {
                message: "https relay URL missing host".into(),
            });
        }
        return Ok(trimmed.to_owned());
    }
    if let Some(rest) = trimmed.strip_prefix("http://") {
        let host_part = if rest.starts_with('[') {
            rest.split(']')
                .next()
                .map(|h| format!("{h}]"))
                .unwrap_or_default()
        } else {
            rest.split(['/', ':', '?']).next().unwrap_or("").to_owned()
        };
        let lower = host_part.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "127.0.0.1" | "localhost" | "[::1]" | "10.0.2.2"
        ) && !trimmed.chars().any(char::is_whitespace)
        {
            return Ok(trimmed.to_owned());
        }
        return Err(PairingTicketError::InvalidRelayUrl {
            message: format!("plain http relay is restricted to loopback, got '{host_part}'"),
        });
    }
    Err(PairingTicketError::InvalidRelayUrl {
        message: "relay_url must use https:// or loopback http://".into(),
    })
}

/// Derive a non-secret BLAKE3 commitment over the pairing secret for logs/status.
pub fn pairing_secret_commitment(secret: &str) -> String {
    let digest = blake3::hash(format!("memex.pair.v1/commit/{secret}").as_bytes());
    hex_lower(&digest.as_bytes()[..12])
}

/// Extract `(payload_b64u, sig_b64u)` from any supported pairing QR string:
/// - `memex-pair://v1#<payload>.<sig>`
/// - `https://.../#t=pair.<payload>.<sig>`
/// - `pair.<payload>.<sig>`
fn extract_signed_parts(raw: &str) -> Result<(&str, &str), PairingTicketError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(PairingTicketError::Empty);
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err(PairingTicketError::InvalidFormat {
            message: "pairing ticket must not contain whitespace".into(),
        });
    }
    let body = if let Some(rest) = trimmed.strip_prefix(PAIR_URI_PREFIX) {
        rest
    } else if let Some(idx) = trimmed.find(PAIR_FRAGMENT_MARKER) {
        let prefix = &trimmed[..idx];
        if !(prefix.starts_with("https://") || prefix.starts_with("http://")) {
            return Err(PairingTicketError::InvalidFormat {
                message: "web pairing link must start with https:// or http://".into(),
            });
        }
        &trimmed[idx + PAIR_FRAGMENT_MARKER.len()..]
    } else if let Some(rest) = trimmed.strip_prefix("pair.") {
        rest
    } else {
        return Err(PairingTicketError::InvalidFormat {
            message: "expected memex-pair://v1# or #t=pair. prefix".into(),
        });
    };

    let (payload_b64u, sig_b64u) =
        body.split_once('.')
            .ok_or_else(|| PairingTicketError::InvalidFormat {
                message: "missing '.' separator between payload and signature".into(),
            })?;
    if payload_b64u.is_empty() || sig_b64u.is_empty() || sig_b64u.contains('.') {
        return Err(PairingTicketError::InvalidFormat {
            message: "malformed signed pairing envelope".into(),
        });
    }
    Ok((payload_b64u, sig_b64u))
}

/// Sign a `PairingTicketPayload` with `identity` and emit QR URIs.
// r[impl android.iroh.qr-pairing]
pub fn mint_signed_ticket(
    identity: &IdentityKey,
    host_id: &str,
    peer_ticket: &str,
    relay_url: &str,
    pairing_secret: &str,
    ttl_ms: u64,
    now_ms: u64,
) -> Result<MintedPairingTicket, PairingTicketError> {
    let valid_peer = validate_peer_ticket(peer_ticket)?;
    let valid_relay = validate_relay_url(relay_url)?;
    let trimmed_secret = pairing_secret.trim();
    if trimmed_secret.len() < 16 {
        return Err(PairingTicketError::EmptyPairingSecret);
    }
    let clamped_ttl = ttl_ms.clamp(MIN_PAIR_TTL_MS, MAX_PAIR_TTL_MS);
    let ticket_id = format!("pair-{}", uuid::Uuid::new_v4().simple());
    let payload = PairingTicketPayload {
        v: 1,
        protocol: PAIR_PROTOCOL.to_owned(),
        ticket_id,
        host_id: if host_id.trim().is_empty() {
            "local-host".to_owned()
        } else {
            host_id.trim().to_owned()
        },
        device_id: identity.device_id(),
        peer_ticket: valid_peer,
        relay_url: valid_relay,
        daemon_alpn: DEFAULT_DAEMON_ALPN.to_owned(),
        pairing_secret: trimmed_secret.to_owned(),
        issued_at_ms: now_ms,
        expires_at_ms: now_ms.saturating_add(clamped_ttl),
    };
    let payload_json =
        serde_json::to_vec(&payload).map_err(|e| PairingTicketError::InvalidEncoding {
            message: e.to_string(),
        })?;
    let payload_b64u = b64u(&payload_json);
    let sig_bytes = identity.sign(payload_b64u.as_bytes()).to_bytes();
    let signature_b64u = b64u(&sig_bytes);
    let uri = format!("{PAIR_URI_PREFIX}{payload_b64u}.{signature_b64u}");
    let share_url = format!("https://app.vannevar.tech/#t=pair.{payload_b64u}.{signature_b64u}");
    let secret_commitment = pairing_secret_commitment(&payload.pairing_secret);
    Ok(MintedPairingTicket {
        uri,
        share_url,
        signature_b64u,
        payload_b64u,
        secret_commitment,
        payload,
    })
}

/// Parse and cryptographically verify a `memex.pair.v1` QR pairing ticket.
/// Fails closed on tamper, bad encoding, invalid relay/peer ticket, or expiry.
// r[impl android.iroh.qr-pairing]
pub fn parse_and_verify_ticket(
    raw: &str,
    now_ms: u64,
) -> Result<VerifiedPairingTicket, PairingTicketError> {
    let (payload_b64u, sig_b64u) = extract_signed_parts(raw)?;
    let payload_bytes = unb64u(payload_b64u).map_err(|e| PairingTicketError::InvalidEncoding {
        message: format!("payload base64url decode failed: {e}"),
    })?;
    let sig_bytes = unb64u(sig_b64u).map_err(|e| PairingTicketError::InvalidEncoding {
        message: format!("signature base64url decode failed: {e}"),
    })?;
    if sig_bytes.len() != 64 {
        return Err(PairingTicketError::InvalidSignature);
    }

    let payload: PairingTicketPayload = serde_json::from_slice(&payload_bytes).map_err(|e| {
        PairingTicketError::InvalidEncoding {
            message: format!("payload JSON decode failed: {e}"),
        }
    })?;

    if payload.v != 1 {
        return Err(PairingTicketError::UnsupportedVersion { version: payload.v });
    }
    if payload.protocol != PAIR_PROTOCOL {
        return Err(PairingTicketError::InvalidFormat {
            message: format!("unexpected protocol '{}'", payload.protocol),
        });
    }
    if payload.ticket_id.trim().is_empty() {
        return Err(PairingTicketError::InvalidFormat {
            message: "ticket_id must not be empty".into(),
        });
    }

    verify_sig(&payload.device_id, payload_b64u.as_bytes(), &sig_bytes)
        .map_err(|_| PairingTicketError::InvalidSignature)?;

    if now_ms > payload.expires_at_ms {
        return Err(PairingTicketError::Expired {
            expires_at_ms: payload.expires_at_ms,
            now_ms,
        });
    }
    if payload.issued_at_ms > now_ms.saturating_add(MAX_CLOCK_SKEW_MS) {
        return Err(PairingTicketError::NotYetValid {
            issued_at_ms: payload.issued_at_ms,
            now_ms,
        });
    }
    validate_peer_ticket(&payload.peer_ticket)?;
    validate_relay_url(&payload.relay_url)?;
    if payload.pairing_secret.trim().len() < 16 {
        return Err(PairingTicketError::EmptyPairingSecret);
    }

    let secret_commitment = pairing_secret_commitment(&payload.pairing_secret);
    Ok(VerifiedPairingTicket {
        payload,
        signature_b64u: sig_b64u.to_owned(),
        secret_commitment,
    })
}

/// Thread-safe daemon pairing state tracking daemon identity, minted tickets,
/// active paired secrets, and one-time redemption nonces.
pub struct PairingManager {
    identity: IdentityKey,
    default_relay_url: String,
    default_peer_ticket: String,
    inner: Mutex<PairingInner>,
}

#[derive(Default)]
struct PairingInner {
    redeemed_ticket_ids: BTreeSet<String>,
    active_secrets: BTreeMap<String, String>,
}

impl PairingManager {
    pub fn new(
        identity: IdentityKey,
        peer_ticket: Option<String>,
        relay_url: Option<String>,
    ) -> Self {
        let default_peer_ticket = peer_ticket
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| identity.device_id());
        let default_relay_url = relay_url
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "https://relay.vannevar.tech".to_owned());
        Self {
            identity,
            default_relay_url,
            default_peer_ticket,
            inner: Mutex::new(PairingInner::default()),
        }
    }

    pub fn ephemeral() -> Self {
        Self::new(IdentityKey::generate(), None, None)
    }

    pub fn device_id(&self) -> String {
        self.identity.device_id()
    }

    /// Mint a fresh one-time pairing ticket with a newly generated pairing secret.
    pub fn mint(
        &self,
        host_id: &str,
        peer_ticket_override: Option<&str>,
        relay_url_override: Option<&str>,
        ttl_ms: Option<u64>,
        now_ms: u64,
    ) -> Result<MintedPairingTicket, PairingTicketError> {
        let secret = format!(
            "mpair_{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let peer_ticket = peer_ticket_override
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.default_peer_ticket);
        let relay_url = relay_url_override
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(&self.default_relay_url);
        let minted = mint_signed_ticket(
            &self.identity,
            host_id,
            peer_ticket,
            relay_url,
            &secret,
            ttl_ms.unwrap_or(DEFAULT_PAIR_TTL_MS),
            now_ms,
        )?;
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard
            .active_secrets
            .insert(minted.payload.ticket_id.clone(), secret);
        Ok(minted)
    }

    /// Verify and redeem a one-time pairing ticket, rejecting replays and
    /// tickets signed by an unknown device identity.
    pub fn verify_and_redeem(
        &self,
        raw_ticket: &str,
        now_ms: u64,
    ) -> Result<VerifiedPairingTicket, PairingTicketError> {
        let verified = parse_and_verify_ticket(raw_ticket, now_ms)?;
        if verified.payload.device_id != self.identity.device_id() {
            return Err(PairingTicketError::InvalidSignature);
        }
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if guard
            .redeemed_ticket_ids
            .contains(&verified.payload.ticket_id)
        {
            return Err(PairingTicketError::AlreadyRedeemed {
                ticket_id: verified.payload.ticket_id,
            });
        }
        guard
            .redeemed_ticket_ids
            .insert(verified.payload.ticket_id.clone());
        guard.active_secrets.insert(
            verified.payload.ticket_id.clone(),
            verified.payload.pairing_secret.clone(),
        );
        Ok(verified)
    }

    /// Constant-time check whether `candidate` matches any active paired secret.
    pub fn is_active_secret(&self, candidate: &str) -> bool {
        let got = candidate.trim().as_bytes();
        if got.is_empty() {
            return false;
        }
        let guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        for secret in guard.active_secrets.values() {
            let want = secret.as_bytes();
            if want.len() == got.len() {
                let mut diff = 0u8;
                for (a, b) in want.iter().zip(got.iter()) {
                    diff |= a ^ b;
                }
                if diff == 0 {
                    return true;
                }
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_780_000_000_000;

    fn test_identity() -> IdentityKey {
        IdentityKey::from_seed(&[0x42u8; 32])
    }

    fn test_secret() -> String {
        format!("test-pair-secret-{:016x}", 0x1234_5678_9abc_def0u64)
    }

    // r[verify android.iroh.qr-pairing]
    #[test]
    fn mint_and_verify_round_trips_both_uri_and_share_url() {
        let id = test_identity();
        let peer_ticket = id.device_id();
        let minted = mint_signed_ticket(
            &id,
            "mac-studio",
            &peer_ticket,
            "https://relay.vannevar.tech",
            &test_secret(),
            DEFAULT_PAIR_TTL_MS,
            NOW,
        )
        .expect("mint");

        assert!(minted.uri.starts_with(PAIR_URI_PREFIX));
        assert!(minted.share_url.contains(PAIR_FRAGMENT_MARKER));

        let v1 = parse_and_verify_ticket(&minted.uri, NOW + 5_000).expect("verify uri");
        let v2 = parse_and_verify_ticket(&minted.share_url, NOW + 5_000).expect("verify url");
        assert_eq!(v1.payload.host_id, "mac-studio");
        assert_eq!(v1.payload.peer_ticket, peer_ticket);
        assert_eq!(v1.payload, v2.payload);
        assert_eq!(v1.secret_commitment, minted.secret_commitment);
    }

    // r[verify android.iroh.qr-pairing]
    #[test]
    fn rejects_tampered_payload_and_signature() {
        let id = test_identity();
        let minted = mint_signed_ticket(
            &id,
            "mac-studio",
            &id.device_id(),
            "https://relay.vannevar.tech",
            &test_secret(),
            DEFAULT_PAIR_TTL_MS,
            NOW,
        )
        .expect("mint");

        // Flip one character in signature
        let mut sig_bytes = minted.signature_b64u.into_bytes();
        sig_bytes[0] = if sig_bytes[0] == b'A' { b'B' } else { b'A' };
        let bad_sig_uri = format!(
            "{PAIR_URI_PREFIX}{}.{}",
            minted.payload_b64u,
            String::from_utf8(sig_bytes).expect("utf8")
        );
        assert_eq!(
            parse_and_verify_ticket(&bad_sig_uri, NOW),
            Err(PairingTicketError::InvalidSignature)
        );

        // Tamper payload JSON while keeping original signature
        let mut altered_payload = minted.payload.clone();
        altered_payload.host_id = "evil-host".into();
        let altered_b64u = b64u(&serde_json::to_vec(&altered_payload).expect("json"));
        let (_, orig_sig) = minted
            .uri
            .strip_prefix(PAIR_URI_PREFIX)
            .expect("prefix")
            .split_once('.')
            .expect("dot");
        let bad_payload_uri = format!("{PAIR_URI_PREFIX}{altered_b64u}.{orig_sig}");
        assert_eq!(
            parse_and_verify_ticket(&bad_payload_uri, NOW),
            Err(PairingTicketError::InvalidSignature)
        );
    }

    // r[verify android.iroh.qr-pairing]
    #[test]
    fn rejects_expired_future_and_insecure_relay_tickets() {
        let id = test_identity();
        let minted = mint_signed_ticket(
            &id,
            "mac-studio",
            &id.device_id(),
            "https://relay.vannevar.tech",
            &test_secret(),
            5_000,
            NOW,
        )
        .expect("mint");

        assert!(matches!(
            parse_and_verify_ticket(&minted.uri, NOW + 6_000),
            Err(PairingTicketError::Expired { .. })
        ));
        assert!(matches!(
            parse_and_verify_ticket(&minted.uri, NOW - MAX_CLOCK_SKEW_MS - 1),
            Err(PairingTicketError::NotYetValid { .. })
        ));
        assert!(matches!(
            mint_signed_ticket(
                &id,
                "mac-studio",
                &id.device_id(),
                "http://public.example.com",
                &test_secret(),
                5_000,
                NOW,
            ),
            Err(PairingTicketError::InvalidRelayUrl { .. })
        ));
    }

    // r[verify android.iroh.qr-pairing]
    #[test]
    fn manager_enforces_one_time_redemption_and_tracks_active_secret() {
        let mgr = PairingManager::new(
            test_identity(),
            None,
            Some("https://relay.vannevar.tech".into()),
        );
        let minted = mgr.mint("mac-studio", None, None, None, NOW).expect("mint");
        assert!(mgr.is_active_secret(&minted.payload.pairing_secret));

        let redeemed = mgr
            .verify_and_redeem(&minted.uri, NOW + 1_000)
            .expect("first redeem");
        assert_eq!(redeemed.payload.ticket_id, minted.payload.ticket_id);

        assert!(matches!(
            mgr.verify_and_redeem(&minted.uri, NOW + 2_000),
            Err(PairingTicketError::AlreadyRedeemed { .. })
        ));
    }
}
