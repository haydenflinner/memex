//! Attenuated bearer-capability tokens.
//!
//! The shape is Biscuit's public-key chain, not a macaroon: the issuer
//! signs the authority block, every attenuation block is signed by the
//! ephemeral key the previous block named, and the token carries the
//! newest ephemeral secret as its proof. A holder can append a stricter
//! block offline. They cannot remove or reorder a block, because the
//! proof no longer matches the chain once one is missing.
//!
//! The caveats are deliberately plainer than Biscuit's Datalog. Rights
//! intersect, scope equality constraints unify, expiry takes the minimum,
//! and use count takes the minimum. Every operation is a meet in the
//! constraint lattice, so no caveat can widen the token it rides in.
//! That small closed algebra is the proof-friendly part: there is no
//! amplification rule to exclude case by case.
//!
//! Wire form (`lit/cap/1/ed25519`):
//!
//! ```text
//! lit/cap/1/ed25519.<root-json>.<root-sig>[.<block-json>.<block-sig>...].<proof>
//! ```
//!
//! Every `<…-json>` segment is base64url-no-pad canonical JSON (compact,
//! struct fields in declaration order, map keys sorted). Signatures are
//! base64url-no-pad Ed25519 signatures over the exact payload segment,
//! with a domain separator. The final proof is the base64url-no-pad
//! 32-byte secret seed of the ephemeral key the newest block names.

use crate::identity::{verify_key_of, IdentityKey};
use crate::{b64u, unb64u, Error, Result};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

pub const WIRE_PREFIX: &str = "lit/cap/1/ed25519";
const ROOT_TAG: &[u8] = b"lit/cap/1/root\0";
const BLOCK_TAG: &[u8] = b"lit/cap/1/block\0";
const NODE_TAG: &[u8] = b"lit/cap/1/node\0";
const MAX_BLOCKS: usize = 64;
const MAX_CAVEATS_PER_BLOCK: usize = 16;
const MAX_CAVEATS: usize = 256;
const MAX_SCOPE_ITEMS: usize = 16;
const MAX_RIGHTS: usize = 32;
const MAX_ATOM: usize = 32;
const MAX_SCOPE_VALUE: usize = 300;

pub type Rights = BTreeSet<String>;
pub type ScopeMap = BTreeMap<String, String>;

fn bad<T>(what: &'static str) -> Result<T> {
    Err(Error::BadFormat(what))
}

fn refused<T>(what: &'static str) -> Result<T> {
    Err(Error::Refused(what))
}

fn valid_atom(s: &str) -> bool {
    let mut cs = s.bytes();
    matches!(cs.next(), Some(b'a'..=b'z'))
        && s.len() <= MAX_ATOM
        && !s.ends_with(':')
        && !s.contains("::")
        && cs.all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b':'))
}

fn valid_scope_value(s: &str) -> bool {
    !s.is_empty() && s.len() <= MAX_SCOPE_VALUE && !s.bytes().any(|b| b < 0x20)
}

fn valid_rights(rights: &Rights) -> bool {
    rights.len() <= MAX_RIGHTS && rights.iter().all(|r| valid_atom(r))
}

fn valid_scope(scope: &ScopeMap) -> bool {
    scope.len() <= MAX_SCOPE_ITEMS
        && scope
            .iter()
            .all(|(k, v)| valid_atom(k) && valid_scope_value(v))
}

/// Rights as a set. `read_write` is the common delegatable write
/// capability: write here is not the blind-pen right of the doc-resident
/// caps ledger, so the write holder can narrow it to read-only.
pub fn rights<const N: usize>(atoms: [&str; N]) -> Rights {
    atoms.into_iter().map(str::to_string).collect()
}

pub fn read_write() -> Rights {
    rights(["read", "write"])
}

pub fn scope<const N: usize>(items: [(&str, &str); N]) -> ScopeMap {
    items
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// One narrowing. Serde's externally tagged form is intentional:
/// `{"rights":["read"]}`, `{"scope":{"page":"…"}}`, `{"exp":…}`,
/// `{"uses":…}`.
// r[impl cap.attenuate.kinds]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Caveat {
    Rights(Rights),
    Scope(ScopeMap),
    Exp(u64),
    Uses(u32),
}

impl Caveat {
    pub fn rights_only<const N: usize>(atoms: [&str; N]) -> Caveat {
        Caveat::Rights(rights(atoms))
    }
    pub fn scope<const N: usize>(items: [(&str, &str); N]) -> Caveat {
        Caveat::Scope(scope(items))
    }
    pub fn exp(at_ms: u64) -> Caveat {
        Caveat::Exp(at_ms)
    }
    pub fn uses(n: u32) -> Caveat {
        Caveat::Uses(n)
    }

    fn valid(&self) -> bool {
        match self {
            Caveat::Rights(r) => valid_rights(r),
            Caveat::Scope(s) => valid_scope(s),
            Caveat::Exp(_) => true,
            Caveat::Uses(n) => *n > 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct RootBlock {
    iat: u64,
    iss: String,
    next: String,
    nonce: String,
    rights: Rights,
    scope: ScopeMap,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct AttenuationBlock {
    caveats: Vec<Caveat>,
    next: String,
}

#[derive(Clone, Debug)]
struct SignedBlock {
    payload: String,
    block: AttenuationBlock,
    sig: [u8; 64],
}

/// A parsed token. The proof is bearer secret material: it is what lets
/// the holder attenuate. Verification never needs the issuer's secret.
#[derive(Clone, Debug)]
pub struct Token {
    root_payload: String,
    root: RootBlock,
    root_sig: [u8; 64],
    blocks: Vec<SignedBlock>,
    proof: [u8; 32],
}

/// The constraints after walking every block in order. `scope: None` is
/// the empty scope: a holder can narrow a token into uselessness, but
/// never back out of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Verified {
    pub issuer: String,
    pub rights: Rights,
    pub scope: Option<ScopeMap>,
    pub exp: Option<u64>,
    pub uses: Option<u32>,
    /// Stable identifier of the first block that bounded uses. Every
    /// descendant carries that block, so verifier-local spends cannot be
    /// multiplied by attenuating one bounded token into many children.
    pub use_key: Option<String>,
    /// Every caveat, in chain order. Keeping it here makes the walk
    /// inspectable instead of a silent summary.
    pub caveats: Vec<Caveat>,
}

impl Verified {
    pub fn grants(&self, right: &str) -> bool {
        self.rights.contains(right)
    }

    /// The exact constraint for one scope dimension, if the token has one.
    pub fn scope_exact(&self, dimension: &str) -> Option<&str> {
        self.scope.as_ref()?.get(dimension).map(String::as_str)
    }

    /// Whether the scope permits `dimension=value`. An unconstrained
    /// dimension permits every value; a contradictory scope permits none.
    pub fn scope_allows(&self, dimension: &str, value: &str) -> bool {
        match &self.scope {
            None => false,
            Some(s) => s.get(dimension).is_none_or(|v| v == value),
        }
    }

    /// Whether a verifier that has already counted `spent` uses under
    /// `use_key` may admit one more. Use-count enforcement is necessarily
    /// verifier-local: copies presented to independent verifiers cannot
    /// share a punch card without a synchronization channel.
    pub fn use_open(&self, spent: u32) -> bool {
        self.uses.is_none_or(|limit| spent < limit)
    }

    /// Return any scope dimension keys present on this verified grant that are
    /// not in `known_dimensions`. Returns `None` if the merged scope is empty
    /// (contradictory constraints).
    // r[impl cap.attenuate.kinds]
    pub fn unknown_scope_dimensions<'a>(&'a self, known_dimensions: &[&str]) -> Option<Vec<&'a str>> {
        let scope = self.scope.as_ref()?;
        Some(
            scope
                .keys()
                .map(String::as_str)
                .filter(|k| !known_dimensions.contains(k))
                .collect(),
        )
    }

    /// Fail closed if the scope is contradictory (empty) or carries any scope
    /// dimension not in `known_dimensions` that this verifier cannot enforce.
    // r[impl cap.attenuate.kinds]
    pub fn ensure_known_scope_dimensions(&self, known_dimensions: &[&str]) -> Result<()> {
        let Some(unknown) = self.unknown_scope_dimensions(known_dimensions) else {
            return refused("capability scope is empty");
        };
        if !unknown.is_empty() {
            return refused("capability carries unsupported scope dimension");
        }
        Ok(())
    }
}

fn signing_bytes(tag: &[u8], payload_segment: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(tag.len() + payload_segment.len());
    out.extend_from_slice(tag);
    out.extend_from_slice(payload_segment.as_bytes());
    out
}

fn node_hash(payload_segment: &str, sig_segment: &str) -> String {
    let mut h = Sha256::new();
    h.update(NODE_TAG);
    h.update(payload_segment.as_bytes());
    h.update(b".");
    h.update(sig_segment.as_bytes());
    b64u(&h.finalize())
}

fn keypair() -> SigningKey {
    SigningKey::from_bytes(&crate::rand32())
}

fn pub_b64(key: &SigningKey) -> String {
    b64u(&key.verifying_key().to_bytes())
}

fn sig_array(sig: Signature) -> [u8; 64] {
    sig.to_bytes()
}

fn parse_sig(segment: &str) -> Result<[u8; 64]> {
    let raw = unb64u(segment)?;
    raw.try_into()
        .map_err(|_| Error::BadFormat("signature must be 64-byte ed25519 output"))
}

fn parse_key(segment: &str) -> Result<VerifyingKey> {
    let raw = unb64u(segment)?;
    let bytes: [u8; 32] = raw
        .try_into()
        .map_err(|_| Error::BadFormat("ed25519 public key must be 32 bytes"))?;
    VerifyingKey::from_bytes(&bytes).map_err(|_| Error::BadFormat("ed25519 public key"))
}

fn decode_segment<T>(segment: &str, what: &'static str) -> Result<T>
where
    T: for<'de> Deserialize<'de> + Serialize,
{
    let raw = unb64u(segment)?;
    let value: T = serde_json::from_slice(&raw).map_err(|_| Error::BadFormat(what))?;
    let canon = serde_json::to_vec(&value).map_err(|e| Error::Decode(e.to_string()))?;
    if canon != raw {
        return bad("non-canonical capability JSON");
    }
    Ok(value)
}

fn encode_segment<T: Serialize>(value: &T) -> Result<String> {
    serde_json::to_vec(value)
        .map(|v| b64u(&v))
        .map_err(|e| Error::Decode(e.to_string()))
}

fn valid_root(root: &RootBlock) -> Result<()> {
    verify_key_of(&root.iss)?;
    parse_key(&root.next)?;
    if unb64u(&root.nonce)?.len() != 16 {
        return bad("capability nonce must be 16 bytes");
    }
    if !valid_rights(&root.rights) {
        return bad("bad capability rights");
    }
    if !valid_scope(&root.scope) {
        return bad("bad capability scope");
    }
    Ok(())
}

fn valid_block(block: &AttenuationBlock) -> Result<()> {
    parse_key(&block.next)?;
    if block.caveats.is_empty() || block.caveats.len() > MAX_CAVEATS_PER_BLOCK {
        return bad("bad caveat count");
    }
    if !block.caveats.iter().all(Caveat::valid) {
        return bad("bad caveat");
    }
    Ok(())
}

/// Mint a root capability. `issuer` stays off every later attenuation:
/// attenuation blocks are signed only by ephemeral chain keys.
// r[impl cap.bearer]
pub fn mint(
    issuer: &IdentityKey,
    scope: ScopeMap,
    rights: Rights,
    issued_at_ms: u64,
) -> Result<Token> {
    let next_key = keypair();
    let root = RootBlock {
        iat: issued_at_ms,
        iss: issuer.device_id(),
        next: pub_b64(&next_key),
        nonce: b64u(&crate::rand_n::<16>()),
        rights,
        scope,
    };
    valid_root(&root)?;
    let payload = encode_segment(&root)?;
    let sig = sig_array(issuer.sign(&signing_bytes(ROOT_TAG, &payload)));
    Ok(Token {
        root_payload: payload,
        root,
        root_sig: sig,
        blocks: Vec::new(),
        proof: next_key.to_bytes(),
    })
}

fn eval_parts(root: &RootBlock, blocks: &[SignedBlock]) -> Verified {
    let mut rights = root.rights.clone();
    let mut scope = Some(root.scope.clone());
    let mut exp = None;
    let mut uses = None;
    let mut use_key = None;
    let mut caveats = Vec::new();

    for signed in blocks {
        let mut block_has_uses = false;
        for caveat in &signed.block.caveats {
            match caveat {
                Caveat::Rights(r) => rights = rights.intersection(r).cloned().collect(),
                Caveat::Scope(add) => {
                    scope = merge_scope(scope.as_ref(), add);
                }
                Caveat::Exp(at) => exp = Some(exp.map_or(*at, |old: u64| old.min(*at))),
                Caveat::Uses(n) => {
                    block_has_uses = true;
                    uses = Some(uses.map_or(*n, |old: u32| old.min(*n)));
                }
            }
            caveats.push(caveat.clone());
        }
        if block_has_uses && use_key.is_none() {
            use_key = Some(node_hash(&signed.payload, &b64u(&signed.sig)));
        }
    }

    Verified {
        issuer: root.iss.clone(),
        rights,
        scope,
        exp,
        uses,
        use_key,
        caveats,
    }
}

fn merge_scope(current: Option<&ScopeMap>, add: &ScopeMap) -> Option<ScopeMap> {
    let mut out = current?.clone();
    for (k, v) in add {
        if let Some(old) = out.get(k) {
            if old != v {
                return None;
            }
        } else {
            out.insert(k.clone(), v.clone());
        }
    }
    Some(out)
}

fn strictly_narrower(before: &Verified, after: &Verified) -> bool {
    before.rights != after.rights
        || before.scope != after.scope
        || before.exp != after.exp
        || before.uses != after.uses
}

impl Token {
    /// Append caveats offline. The new block is signed by the current
    /// ephemeral proof key, then that key is replaced in the derived
    /// token. The method refuses a no-op: the spec's attenuation is a
    /// strict narrowing, not a re-encode.
    // r[impl cap.attenuate]
    pub fn attenuate(&self, caveats: Vec<Caveat>) -> Result<Token> {
        if caveats.is_empty() || caveats.len() > MAX_CAVEATS_PER_BLOCK {
            return bad("bad caveat count");
        }
        if !caveats.iter().all(Caveat::valid) {
            return bad("bad caveat");
        }
        if self.blocks.len() >= MAX_BLOCKS {
            return refused("capability chain is full");
        }
        if self
            .blocks
            .iter()
            .map(|b| b.block.caveats.len())
            .sum::<usize>()
            + caveats.len()
            > MAX_CAVEATS
        {
            return refused("capability has too many caveats");
        }

        let before = eval_parts(&self.root, &self.blocks);
        let next_key = keypair();
        let block = AttenuationBlock {
            caveats,
            next: pub_b64(&next_key),
        };
        valid_block(&block)?;
        let payload = encode_segment(&block)?;
        let old_proof = SigningKey::from_bytes(&self.proof);
        let sig = sig_array(old_proof.sign(&signing_bytes(BLOCK_TAG, &payload)));
        let mut blocks = self.blocks.clone();
        blocks.push(SignedBlock {
            payload,
            block,
            sig,
        });
        let after = eval_parts(&self.root, &blocks);
        if !strictly_narrower(&before, &after) {
            return refused("attenuation must narrow the capability");
        }
        Ok(Token {
            root_payload: self.root_payload.clone(),
            root: self.root.clone(),
            root_sig: self.root_sig,
            blocks,
            proof: next_key.to_bytes(),
        })
    }

    pub fn wire(&self) -> String {
        let mut parts = vec![
            WIRE_PREFIX.to_string(),
            self.root_payload.clone(),
            b64u(&self.root_sig),
        ];
        for block in &self.blocks {
            parts.push(block.payload.clone());
            parts.push(b64u(&block.sig));
        }
        parts.push(b64u(&self.proof));
        parts.join(".")
    }

    /// Verify the chain and evaluate every caveat at verifier clock
    /// `now_ms`. Authority policy (whether the issuer may speak for the
    /// protected object at all) belongs to the caller; this proves the
    /// bearer chain and its constraints.
    // r[impl cap.attenuate.chain]
    pub fn verify(&self, now_ms: u64) -> Result<Verified> {
        let root_key = verify_key_of(&self.root.iss)?;
        let root_sig = Signature::from_bytes(&self.root_sig);
        root_key
            .verify(&signing_bytes(ROOT_TAG, &self.root_payload), &root_sig)
            .map_err(|_| Error::BadSig)?;

        let mut next = parse_key(&self.root.next)?;
        for block in &self.blocks {
            let sig = Signature::from_bytes(&block.sig);
            next.verify(&signing_bytes(BLOCK_TAG, &block.payload), &sig)
                .map_err(|_| Error::BadSig)?;
            next = parse_key(&block.block.next)?;
        }
        let proof = SigningKey::from_bytes(&self.proof).verifying_key();
        if proof.to_bytes() != next.to_bytes() {
            return bad("capability proof does not match its chain");
        }

        let out = eval_parts(&self.root, &self.blocks);
        // r[impl cap.expiry]
        if out.exp.is_some_and(|exp| now_ms > exp) {
            return refused("capability expired");
        }
        Ok(out)
    }

    pub fn parse(wire: &str) -> Result<Token> {
        let mut parts = wire.split('.');
        if parts.next() != Some(WIRE_PREFIX) {
            return bad("capability wire prefix");
        }
        let segments: Vec<&str> = parts.collect();
        if segments.len() < 3 || segments.len() % 2 == 0 || segments.len() > 3 + 2 * MAX_BLOCKS {
            return bad("capability segment count");
        }
        if segments.iter().any(|s| s.is_empty()) {
            return bad("empty capability segment");
        }
        let root_payload = segments[0].to_string();
        let root: RootBlock = decode_segment(&root_payload, "capability root JSON")?;
        valid_root(&root)?;
        let root_sig = parse_sig(segments[1])?;
        let proof_raw = unb64u(segments[segments.len() - 1])?;
        let proof: [u8; 32] = proof_raw
            .try_into()
            .map_err(|_| Error::BadFormat("capability proof must be 32 bytes"))?;
        let mut blocks = Vec::new();
        for pair in segments[2..segments.len() - 1].chunks_exact(2) {
            let payload = pair[0].to_string();
            let block: AttenuationBlock = decode_segment(&payload, "capability block JSON")?;
            valid_block(&block)?;
            blocks.push(SignedBlock {
                payload,
                block,
                sig: parse_sig(pair[1])?,
            });
        }
        Ok(Token {
            root_payload,
            root,
            root_sig,
            blocks,
            proof,
        })
    }
}


/// The stable receipt id of a capability chain exactly as it rode the
/// frames. This commits to every block and the proof encoding, so a push
/// manifest can name the authorizing chain without copying it again.
pub fn chain_id(wire: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"lit/cap/1/id ");
    h.update(wire.as_bytes());
    crate::hex_lower(&h.finalize())
}

/// Parse and verify a wire token. Unknown versions and suites fail here,
/// never by guessing: the only accepted prefix is `lit/cap/1/ed25519`.
pub fn verify_wire(wire: &str, now_ms: u64) -> Result<Verified> {
    Token::parse(wire)?.verify(now_ms)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn issuer() -> IdentityKey {
        IdentityKey::generate()
    }

    fn root(issuer: &IdentityKey) -> Token {
        mint(
            issuer,
            scope([("venture", "meals")]),
            read_write(),
            1_700_000_000_000,
        )
        .unwrap()
    }

    // r[verify cap.attenuate.kinds]
    #[test]
    fn every_caveat_kind_verifies() {
        let issuer = issuer();
        let token = root(&issuer)
            .attenuate(vec![
                Caveat::rights_only(["read"]),
                Caveat::scope([("page", "page-1")]),
                Caveat::exp(1_800_000_000_000),
                Caveat::uses(2),
            ])
            .unwrap();
        let v = token.verify(1_700_000_100_000).unwrap();
        assert!(v.grants("read"));
        assert!(!v.grants("write"));
        assert_eq!(v.scope_exact("venture"), Some("meals"));
        assert_eq!(v.scope_exact("page"), Some("page-1"));
        assert_eq!(v.exp, Some(1_800_000_000_000));
        assert_eq!(v.uses, Some(2));
        assert!(v.use_key.is_some());
        assert!(v.use_open(1));
        assert!(!v.use_open(2));
        assert_eq!(v.caveats.len(), 4);
    }

    // r[verify cap.attenuate]
    #[test]
    fn attenuation_is_offline_and_round_trips() {
        let issuer = issuer();
        let root = root(&issuer);
        let narrowed = root.attenuate(vec![Caveat::rights_only(["read"])]).unwrap();
        let wire = narrowed.wire();
        assert!(wire.starts_with("lit/cap/1/ed25519."));
        let parsed = Token::parse(&wire).unwrap();
        let v = parsed.verify(1_700_000_100_000).unwrap();
        assert!(v.grants("read"));
        assert!(!v.grants("write"));
    }

    // r[verify cap.attenuate.chain]
    #[test]
    fn narrowing_composes_in_order() {
        let issuer = issuer();
        let token = root(&issuer)
            .attenuate(vec![Caveat::scope([("page", "page-1")])])
            .unwrap()
            .attenuate(vec![
                Caveat::rights_only(["read"]),
                Caveat::scope([("order", "order-7")]),
            ])
            .unwrap();
        let v = Token::parse(&token.wire())
            .unwrap()
            .verify(1_700_000_100_000)
            .unwrap();
        assert_eq!(v.scope_exact("venture"), Some("meals"));
        assert_eq!(v.scope_exact("page"), Some("page-1"));
        assert_eq!(v.scope_exact("order"), Some("order-7"));
        assert_eq!(v.caveats.len(), 3);
        assert!(matches!(v.caveats[0], Caveat::Scope(_)));
        assert!(matches!(v.caveats[1], Caveat::Rights(_)));
    }

    // r[verify cap.expiry]
    #[test]
    fn expiry_uses_the_verifier_clock() {
        let issuer = issuer();
        let token = root(&issuer)
            .attenuate(vec![Caveat::exp(1_700_000_100_000)])
            .unwrap();
        assert!(token.verify(1_700_000_100_000).is_ok());
        assert!(token.verify(1_700_000_100_001).is_err());
    }

    // r[verify cap.no-amplify]
    #[test]
    fn broader_caveats_cannot_amplify() {
        let issuer = issuer();
        let read_only = root(&issuer)
            .attenuate(vec![
                Caveat::rights_only(["read"]),
                Caveat::scope([("page", "page-1")]),
                Caveat::exp(1_700_000_200_000),
                Caveat::uses(1),
            ])
            .unwrap();
        let still_narrow = read_only
            .attenuate(vec![
                Caveat::rights_only(["read", "write"]),
                Caveat::scope([("venture", "meals")]),
                Caveat::exp(1_900_000_000_000),
                Caveat::uses(99),
                Caveat::scope([("order", "order-7")]),
            ])
            .unwrap();
        let v = still_narrow.verify(1_700_000_100_000).unwrap();
        assert!(!v.grants("write"));
        assert_eq!(v.scope_exact("page"), Some("page-1"));
        assert_eq!(v.exp, Some(1_700_000_200_000));
        assert_eq!(v.uses, Some(1));
    }

    #[test]
    fn contradictory_scope_is_empty_never_negative() {
        let issuer = issuer();
        let token = root(&issuer)
            .attenuate(vec![Caveat::scope([("page", "one")])])
            .unwrap()
            .attenuate(vec![Caveat::scope([("page", "two")])])
            .unwrap();
        let v = token.verify(1_700_000_100_000).unwrap();
        assert_eq!(v.scope, None);
        assert!(!v.scope_allows("page", "one"));
    }

    #[test]
    fn noop_attenuation_is_refused() {
        let issuer = issuer();
        let token = root(&issuer);
        assert!(token
            .attenuate(vec![Caveat::rights_only(["read", "write"])])
            .is_err());
    }

    #[test]
    fn tampering_breaks_the_signature_chain() {
        let issuer = issuer();
        let token = root(&issuer)
            .attenuate(vec![Caveat::rights_only(["read"])])
            .unwrap();
        let wire = token.wire();
        let mut parts: Vec<String> = wire.split('.').map(str::to_string).collect();
        let root_raw = unb64u(&parts[1]).unwrap();
        let mut root: RootBlock = serde_json::from_slice(&root_raw).unwrap();
        root.rights = rights(["read", "write", "admin"]);
        parts[1] = encode_segment(&root).unwrap();
        let tampered = parts.join(".");
        assert!(verify_wire(&tampered, 1_700_000_100_000).is_err());
    }

    #[test]
    fn truncation_breaks_the_proof() {
        let issuer = issuer();
        let token = root(&issuer)
            .attenuate(vec![Caveat::rights_only(["read"])])
            .unwrap()
            .attenuate(vec![Caveat::uses(1)])
            .unwrap();
        let wire = token.wire();
        let parts: Vec<&str> = wire.split('.').collect();
        // Drop the last block but keep the newest proof. It cannot match
        // the public key named by the first attenuation block.
        let mut truncated_parts: Vec<&str> = parts[..5].to_vec();
        truncated_parts.push(parts[parts.len() - 1]);
        let truncated = truncated_parts.join(".");
        assert!(verify_wire(&truncated, 1_700_000_100_000).is_err());
    }

    #[test]
    fn use_key_survives_further_attenuation() {
        let issuer = issuer();
        let bounded = root(&issuer).attenuate(vec![Caveat::uses(1)]).unwrap();
        let narrower = bounded
            .attenuate(vec![Caveat::rights_only(["read"])])
            .unwrap();
        let a = bounded.verify(1_700_000_100_000).unwrap();
        let b = narrower.verify(1_700_000_100_000).unwrap();
        assert!(a.use_key.is_some());
        assert_eq!(a.use_key, b.use_key);
    }

    #[test]
    fn unknown_wire_version_is_refused() {
        assert!(Token::parse("lit/cap/9/ed25519.aaa").is_err());
    }

    #[test]
    fn namespaced_right_atoms_are_accepted_and_malformed_colons_rejected() {
        let issuer = issuer();
        let tok = mint(
            &issuer,
            scope([("device", "dev-1"), ("mount", "devin-sessions")]),
            rights(["sqlite:read"]),
            1_700_000_000_000,
        )
        .unwrap();
        let v = Token::parse(&tok.wire())
            .unwrap()
            .verify(1_700_000_000_100)
            .unwrap();
        assert!(v.grants("sqlite:read"));
        assert_eq!(v.scope_exact("device"), Some("dev-1"));
        assert_eq!(v.scope_exact("mount"), Some("devin-sessions"));

        for bad in [":read", "sqlite:", "sqlite::read", "SQLITE:read", "sqlite:read "] {
            assert!(
                mint(&issuer, scope([]), rights([bad]), 1_700_000_000_000).is_err(),
                "expected malformed right {bad:?} to be rejected"
            );
        }
    }

    #[test]
    fn ensure_known_scope_dimensions_rejects_unrecognized_and_contradictory_scopes() {
        let issuer = issuer();
        let tok = mint(
            &issuer,
            scope([("device", "dev-1"), ("mount", "m1")]),
            rights(["sqlite:read"]),
            1_700_000_000_000,
        )
        .unwrap();
        let v = tok.verify(1_700_000_000_100).unwrap();
        assert!(v.ensure_known_scope_dimensions(&["device", "mount"]).is_ok());
        assert!(v.unknown_scope_dimensions(&["device", "mount"]).unwrap().is_empty());

        let extra = tok
            .attenuate(vec![Caveat::scope([("table", "sessions")])])
            .unwrap()
            .verify(1_700_000_000_100)
            .unwrap();
        assert_eq!(
            extra.unknown_scope_dimensions(&["device", "mount"]),
            Some(vec!["table"])
        );
        assert!(extra.ensure_known_scope_dimensions(&["device", "mount"]).is_err());

        let contradictory = tok
            .attenuate(vec![Caveat::scope([("mount", "other")])])
            .unwrap()
            .verify(1_700_000_000_100)
            .unwrap();
        assert_eq!(contradictory.unknown_scope_dimensions(&["device", "mount"]), None);
        assert!(contradictory.ensure_known_scope_dimensions(&["device", "mount"]).is_err());
    }
}
