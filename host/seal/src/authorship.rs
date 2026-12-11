//! Whose Loro ops a write may carry (docs/crdt-trust.md).
//!
//! A Loro op id is `(peer, counter)`, and nothing in Loro proves the
//! peer. A member who could write ops under another member's peer at
//! counters that member hasn't sent yet would make replicas drop the
//! genuine ops as duplicates. A permanent split. So a peer id is bound
//! to a device by construction: `peer = H64("lit/peer/1" ‖ device ‖ n)`
//! for a nonce `n` the device picks. A write carries `(peer, n)` claims
//! for the peers it holds ops under, inside its sealed payload; a
//! receiver recomputes each claim against the device that signed the
//! envelope and refuses ops under any peer the writer can't claim.
//! Nothing to agree on, nothing to race: no one else can find an `n`
//! that lands on your peer.
//!
//! Admins are the page's trust root, they compact (one envelope
//! holding everyone's ops) and push pages that grew before their device
//! existed, so an admin's write may carry any peer.

use crate::roster::{Principal, Resolve, Role, Roster};
use crate::{Error, Result};

/// Longest nonce a claim may carry.
pub const MAX_NONCE: usize = 64;
/// Most claims one write may carry.
pub const MAX_CLAIMS: usize = 256;
const FRAME_V: u8 = 1;

/// The peer id `device` authors under for nonce `n`. Never `u64::MAX`
/// (Loro reserves it). `literate_page::peer_of` is the same function,
/// the page needs it synchronously; `PEER_VECTOR` pins both.
pub fn peer_of(device: &str, n: &[u8]) -> u64 {
    let mut h = blake3::Hasher::new();
    h.update(b"lit/peer/1\0");
    h.update(device.as_bytes());
    h.update(b"\0");
    h.update(n);
    let d = h.finalize();
    let p = u64::from_le_bytes(d.as_bytes()[..8].try_into().expect("8 bytes"));
    if p == u64::MAX {
        p - 1
    } else {
        p
    }
}

/// A claim: this write's ops under `peer` are the signer's, by `n`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    pub peer: u64,
    pub n: Vec<u8>,
}

/// `claims ‖ delta`, what an envelope seals.
pub fn frame(claims: &[Claim], delta: &[u8]) -> Result<Vec<u8>> {
    if claims.len() > MAX_CLAIMS {
        return Err(Error::BadFormat("too many claims"));
    }
    let mut out = vec![FRAME_V];
    out.extend_from_slice(&(claims.len() as u16).to_le_bytes());
    for c in claims {
        if c.n.len() > MAX_NONCE {
            return Err(Error::BadFormat("claim nonce too long"));
        }
        out.extend_from_slice(&c.peer.to_le_bytes());
        out.push(c.n.len() as u8);
        out.extend_from_slice(&c.n);
    }
    out.extend_from_slice(delta);
    Ok(out)
}

/// Split a sealed payload into its claims and the delta.
pub fn unframe(pt: &[u8]) -> Result<(Vec<Claim>, &[u8])> {
    let bad = || Error::BadFormat("claims frame");
    let (&v, rest) = pt.split_first().ok_or_else(bad)?;
    if v != FRAME_V || rest.len() < 2 {
        return Err(bad());
    }
    let count = u16::from_le_bytes([rest[0], rest[1]]) as usize;
    if count > MAX_CLAIMS {
        return Err(bad());
    }
    let mut at = 2;
    let mut claims = Vec::with_capacity(count);
    for _ in 0..count {
        let peer = rest.get(at..at + 8).ok_or_else(bad)?;
        let len = *rest.get(at + 8).ok_or_else(bad)? as usize;
        let n = rest.get(at + 9..at + 9 + len).ok_or_else(bad)?;
        claims.push(Claim {
            peer: u64::from_le_bytes(peer.try_into().expect("8")),
            n: n.to_vec(),
        });
        at += 9 + len;
    }
    Ok((claims, &rest[at..]))
}

/// The peers `device` may write under, from its claims. Any claim that
/// doesn't hash to its peer for this device refuses the whole write,
/// a writer that sends a bad claim sent a bad write.
pub fn claimed(device: &str, claims: &[Claim]) -> Result<Vec<u64>> {
    claims
        .iter()
        .map(|c| {
            if peer_of(device, &c.n) == c.peer {
                Ok(c.peer)
            } else {
                Err(Error::BadFormat("a claim isn't the writer's"))
            }
        })
        .collect()
}

/// Was `person` an admin of `page` at `seq`. Directly, or through the
/// cited group? Admins may write ops under any peer.
pub fn admin_at(
    page: &Roster,
    person: &str,
    seq: u64,
    via: Option<(&str, u64)>,
    r: &dyn Resolve,
) -> bool {
    if page.role_at(&Principal::Person(person.to_string()), seq) == Some(Role::Admin) {
        return true;
    }
    let Some((g, gseq)) = via else { return false };
    page.role_at(&Principal::Group(g.to_string()), seq) == Some(Role::Admin)
        && r.roster(g).is_some_and(|gr| {
            gseq <= gr.seq()
                && gr
                    .role_at(&Principal::Person(person.to_string()), gseq)
                    .is_some()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shared with `literate_page`'s copy of `peer_of`.
    #[test]
    fn peer_vector() {
        assert_eq!(peer_of("device", b"nonce"), PEER_VECTOR);
    }
    const PEER_VECTOR: u64 = 16550616655178471620;

    #[test]
    fn a_claim_binds_a_peer_to_one_device() {
        let n = b"tab-nonce-and-doc".to_vec();
        let p = peer_of("alice-device", &n);
        assert_eq!(
            claimed(
                "alice-device",
                &[Claim {
                    peer: p,
                    n: n.clone()
                }]
            )
            .unwrap(),
            vec![p]
        );
        // Mallory can copy the claim but it doesn't hash to the peer for him.
        assert!(claimed("mallory-device", &[Claim { peer: p, n }]).is_err());
        // Nor can he claim a peer with a made-up nonce.
        assert!(claimed(
            "mallory-device",
            &[Claim {
                peer: p,
                n: b"guess".to_vec()
            }]
        )
        .is_err());
    }

    #[test]
    fn frames_round_trip_and_refuse_garbage() {
        let claims = vec![
            Claim {
                peer: 7,
                n: vec![1, 2, 3],
            },
            Claim {
                peer: u64::MAX - 1,
                n: vec![],
            },
        ];
        let f = frame(&claims, b"delta bytes").unwrap();
        let (c, d) = unframe(&f).unwrap();
        assert_eq!((c, d), (claims, &b"delta bytes"[..]));
        let empty = frame(&[], b"").unwrap();
        let (c, d) = unframe(&empty).unwrap();
        assert!(c.is_empty() && d.is_empty());
        assert!(unframe(b"").is_err());
        assert!(unframe(&[2, 0, 0]).is_err());
        assert!(unframe(&[1, 1, 0, 9, 9]).is_err());
        assert!(frame(
            &[Claim {
                peer: 1,
                n: vec![0; MAX_NONCE + 1]
            }],
            b""
        )
        .is_err());
    }
}
