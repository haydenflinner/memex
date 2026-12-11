//! Peer authorship (`host/web/src/page.ts`): a Loro peer id derives
//! from the device id and a nonce `n = tabNonce + docSalt(local)`,
//! hex. Claims on a write name `(peer, n)` so readers can verify the
//! ops are the writer's own (docs/crdt-trust.md).

/// FNV-1a 64 of the doc id, hex — `docSalt`.
pub fn doc_salt(id: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in id.as_bytes() {
        h = (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}
