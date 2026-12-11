//! A transparency log for handle and name records: a prototype, not
//! wired into the keeper (privacy phase 2c, design in
//! `docs/devlog/privacy-fixes-2026-11-23.md`).
//!
//! The keeper answers `lookup` and `getnames` from its registry, and a
//! client checks each record's signature against the person's roster. A
//! signature proves a record is real. It does not prove the keeper
//! showed every record, or showed every client the same ones: a keeper
//! can hide a newer record (an unpublish, a moved name) or give one
//! reader a different, older answer. This log makes both visible.
//!
//! Shape (RFC 9162, Certificate Transparency 2.0, with BLAKE3):
//!
//!   leaf hash = H(0x00 ‖ record bytes)
//!   node hash = H(0x01 ‖ left ‖ right)
//!   tree head = { size, root, at } signed by the keeper's identity key
//!
//! The keeper appends every record it accepts, in order. An answer
//! carries the record, its leaf index, an inclusion proof and a signed
//! tree head. A client keeps the newest head it has seen and asks for a
//! consistency proof from it to each new head, so the log can only grow.
//! Two signed heads of one size with different roots are proof that the
//! keeper showed two histories (`equivocation`); clients find that by
//! comparing heads with each other (gossip), for example over a page
//! they share.
//!
//! This answers "was this record hidden or forked", not "is this the
//! newest record for @alice": that needs a map keyed by handle, verified
//! the same way (a sparse Merkle tree over the log, as in CONIKS or
//! key transparency), a later step.

use literate_seal::identity::{verify_sig, IdentityKey};

pub type Hash = [u8; 32];

fn h(parts: &[&[u8]]) -> Hash {
    let mut x = blake3::Hasher::new();
    for p in parts {
        x.update(p);
    }
    *x.finalize().as_bytes()
}

/// The leaf hash of one record's canonical bytes.
pub fn leaf_hash(record: &[u8]) -> Hash {
    h(&[&[0u8], record])
}

fn node(l: &Hash, r: &Hash) -> Hash {
    h(&[&[1u8], l, r])
}

/// The largest power of two strictly below `n` (n ≥ 2).
fn split(n: usize) -> usize {
    let mut k = 1;
    while k << 1 < n {
        k <<= 1;
    }
    k
}

/// The tree hash of `leaves` (RFC 9162 §2.1.1). The empty tree hashes
/// the empty string.
fn mth(leaves: &[Hash]) -> Hash {
    match leaves.len() {
        0 => h(&[]),
        1 => leaves[0],
        n => {
            let k = split(n);
            node(&mth(&leaves[..k]), &mth(&leaves[k..]))
        }
    }
}

/// An append-only log of leaf hashes. The keeper would persist it next
/// to the registry; this prototype keeps it in memory.
#[derive(Default, Clone)]
pub struct Log {
    leaves: Vec<Hash>,
}

impl Log {
    pub fn len(&self) -> usize {
        self.leaves.len()
    }
    pub fn is_empty(&self) -> bool {
        self.leaves.is_empty()
    }

    /// Append one record; answers its leaf index.
    pub fn append(&mut self, record: &[u8]) -> usize {
        self.leaves.push(leaf_hash(record));
        self.leaves.len() - 1
    }

    /// The root over the first `n` leaves.
    pub fn root(&self, n: usize) -> Hash {
        mth(&self.leaves[..n])
    }

    /// The audit path for leaf `i` in the tree of size `n` (§2.1.3.1).
    pub fn inclusion(&self, i: usize, n: usize) -> Vec<Hash> {
        fn path(i: usize, d: &[Hash]) -> Vec<Hash> {
            if d.len() <= 1 {
                return vec![];
            }
            let k = split(d.len());
            if i < k {
                let mut p = path(i, &d[..k]);
                p.push(mth(&d[k..]));
                p
            } else {
                let mut p = path(i - k, &d[k..]);
                p.push(mth(&d[..k]));
                p
            }
        }
        path(i, &self.leaves[..n])
    }

    /// The consistency proof from size `m` to size `n` (§2.1.4.1).
    pub fn consistency(&self, m: usize, n: usize) -> Vec<Hash> {
        fn sub(m: usize, d: &[Hash], whole: bool) -> Vec<Hash> {
            let n = d.len();
            if m == n {
                return if whole { vec![] } else { vec![mth(d)] };
            }
            let k = split(n);
            if m <= k {
                let mut p = sub(m, &d[..k], whole);
                p.push(mth(&d[k..]));
                p
            } else {
                let mut p = sub(m - k, &d[k..], false);
                p.push(mth(&d[..k]));
                p
            }
        }
        if m == 0 || m > n {
            return vec![];
        }
        sub(m, &self.leaves[..n], true)
    }
}

/// Check leaf `leaf` sits at `i` in the tree of size `n` with `root`
/// (RFC 9162 §2.1.3.2).
pub fn verify_inclusion(leaf: &Hash, i: usize, n: usize, proof: &[Hash], root: &Hash) -> bool {
    if i >= n {
        return false;
    }
    let (mut fnn, mut sn) = (i, n - 1);
    let mut r = *leaf;
    for p in proof {
        if sn == 0 {
            return false;
        }
        if fnn & 1 == 1 || fnn == sn {
            r = node(p, &r);
            if fnn & 1 == 0 {
                while fnn & 1 == 0 && fnn != 0 {
                    fnn >>= 1;
                    sn >>= 1;
                }
            }
        } else {
            r = node(&r, p);
        }
        fnn >>= 1;
        sn >>= 1;
    }
    sn == 0 && &r == root
}

/// Check the tree of size `n` with `root_n` extends the tree of size `m`
/// with `root_m` (RFC 9162 §2.1.4.2): the log only grew.
pub fn verify_consistency(m: usize, n: usize, root_m: &Hash, root_n: &Hash, proof: &[Hash]) -> bool {
    if m == 0 || m > n {
        return false;
    }
    if m == n {
        return proof.is_empty() && root_m == root_n;
    }
    if proof.is_empty() {
        return false;
    }
    let mut p: Vec<Hash> = proof.to_vec();
    if m.is_power_of_two() {
        p.insert(0, *root_m);
    }
    let (mut fnn, mut sn) = (m - 1, n - 1);
    while fnn & 1 == 1 {
        fnn >>= 1;
        sn >>= 1;
    }
    let (mut fr, mut sr) = (p[0], p[0]);
    for c in &p[1..] {
        if sn == 0 {
            return false;
        }
        if fnn & 1 == 1 || fnn == sn {
            fr = node(c, &fr);
            sr = node(c, &sr);
            if fnn & 1 == 0 {
                while fnn & 1 == 0 && fnn != 0 {
                    fnn >>= 1;
                    sn >>= 1;
                }
            }
        } else {
            sr = node(&sr, c);
        }
        fnn >>= 1;
        sn >>= 1;
    }
    sn == 0 && &fr == root_m && &sr == root_n
}

/// A signed tree head: the keeper's word on the log at `size`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeHead {
    pub size: usize,
    pub root: Hash,
    pub at: u64,
    pub sig: Vec<u8>,
}

fn head_bytes(size: usize, root: &Hash, at: u64) -> Vec<u8> {
    let mut v = b"lit/sth/1\0".to_vec();
    v.extend_from_slice(size.to_string().as_bytes());
    v.push(0);
    v.extend_from_slice(root);
    v.push(0);
    v.extend_from_slice(at.to_string().as_bytes());
    v
}

impl TreeHead {
    pub fn sign(log: &Log, at: u64, key: &IdentityKey) -> TreeHead {
        let (size, root) = (log.len(), log.root(log.len()));
        let sig = key.sign(&head_bytes(size, &root, at)).to_bytes().to_vec();
        TreeHead { size, root, at, sig }
    }

    /// Signed by the keeper whose device id is `keeper`.
    pub fn verify(&self, keeper: &str) -> bool {
        verify_sig(keeper, &head_bytes(self.size, &self.root, self.at), &self.sig).is_ok()
    }
}

/// Two heads one keeper signed for the same size with different roots:
/// it showed two histories. Either head alone verifies, so this pair is
/// the evidence a client publishes.
pub fn equivocation(a: &TreeHead, b: &TreeHead, keeper: &str) -> bool {
    a.size == b.size && a.root != b.root && a.verify(keeper) && b.verify(keeper)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log_of(n: usize) -> Log {
        let mut l = Log::default();
        for i in 0..n {
            l.append(format!("name record {i}").as_bytes());
        }
        l
    }

    #[test]
    fn every_leaf_proves_into_every_size() {
        let l = log_of(33);
        for n in 1..=33 {
            let root = l.root(n);
            for i in 0..n {
                let p = l.inclusion(i, n);
                assert!(verify_inclusion(&l.leaves[i], i, n, &p, &root), "leaf {i} of {n}");
                assert!(!verify_inclusion(&leaf_hash(b"forged"), i, n, &p, &root));
            }
        }
    }

    #[test]
    fn every_size_extends_every_smaller_one() {
        let l = log_of(33);
        for n in 1..=33 {
            for m in 1..=n {
                let p = l.consistency(m, n);
                assert!(verify_consistency(m, n, &l.root(m), &l.root(n), &p), "{m} → {n}");
            }
        }
    }

    // A keeper that hides a record: it drops record 5 and re-signs. The
    // client holding the old head finds no consistency proof that works.
    #[test]
    fn a_hidden_record_breaks_consistency() {
        let honest = log_of(12);
        let mut rewritten = Log::default();
        for i in 0..12 {
            if i != 5 {
                rewritten.append(format!("name record {i}").as_bytes());
            }
        }
        rewritten.append(b"name record 12");
        rewritten.append(b"name record 13");
        let (m, n) = (8, rewritten.len());
        let p = rewritten.consistency(m, n);
        assert!(!verify_consistency(m, n, &honest.root(m), &rewritten.root(n), &p));
    }

    // A keeper that shows two readers two histories signs two heads of
    // one size; the pair is evidence anyone can check.
    #[test]
    fn a_split_view_is_evidence() {
        let keeper = IdentityKey::generate();
        let id = keeper.device_id();
        let a = log_of(10);
        let mut b = log_of(9);
        b.append(b"a different tenth record");
        let ha = TreeHead::sign(&a, 1, &keeper);
        let hb = TreeHead::sign(&b, 1, &keeper);
        assert!(ha.verify(&id) && hb.verify(&id));
        assert!(equivocation(&ha, &hb, &id));
        assert!(!equivocation(&ha, &ha, &id));
        let other = IdentityKey::generate().device_id();
        assert!(!ha.verify(&other));
    }
}
