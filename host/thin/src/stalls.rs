//! Forked-page detection (🔗/orphan-relay). An import whose ops wait
//! on a peer's earlier ops parks them (`ImportStatus.pending`). When
//! the keeper never carried those earlier ops either, no resub heals
//! the binding: only an `orphans` export from a body that holds them,
//! sealed by the admin's `relay`. `self sync` reports such a binding as
//! `forked: true` and names the peers to relay.

use std::collections::BTreeMap;

use literate_page::Page;
use serde_json::{json, Value};

/// Parked ranges per local binding: peer → `(start, end)` counters,
/// the ops an import could not apply yet. Beside them, the ops those
/// parked writes build on that the doc lacked: peer → the highest such
/// counter. Loro reports only the parked ops' own ranges, so a write
/// whose first op waits on *another* peer's op reads `start 0` and
/// looks healable; the dependency names the peer it really waits on.
#[derive(Default)]
pub struct Stalls {
    ranges: BTreeMap<String, BTreeMap<u64, (i32, i32)>>,
    deps: BTreeMap<String, BTreeMap<u64, i32>>,
}

impl Stalls {
    /// Record an import's pending ranges as `(peer, start, end)`. A
    /// range already held for the peer widens to cover both.
    // r[impl sync.fork.detect]
    pub fn note(&mut self, local: &str, pending: &[(u64, i32, i32)]) {
        if pending.is_empty() {
            return;
        }
        let held = self.ranges.entry(local.to_string()).or_default();
        for &(peer, start, end) in pending {
            held.entry(peer)
                .and_modify(|r| {
                    r.0 = r.0.min(start);
                    r.1 = r.1.max(end);
                })
                .or_insert((start, end));
        }
    }

    /// Record the op ids a parked write builds on that the doc lacks
    /// (`Page::blob_deps`, filtered against the doc). Per peer the
    /// highest counter stands: holding it means holding the rest.
    // r[impl sync.model.stuck]
    pub fn note_deps(&mut self, local: &str, deps: &[(u64, i32)]) {
        if deps.is_empty() {
            return;
        }
        let held = self.deps.entry(local.to_string()).or_default();
        for &(peer, ctr) in deps {
            held.entry(peer).and_modify(|c| *c = (*c).max(ctr)).or_insert(ctr);
        }
    }

    /// Open stall ranges across all bindings — the inspect tree's
    /// fork-debt gauge (📡/inspect-tree). Cheap: it counts what `note`
    /// parked without the per-page vv scan `report` pays.
    pub fn len(&self) -> usize {
        self.ranges.values().map(|m| m.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    /// The binding's open stalls, or `None` when it has none. A range
    /// the doc now holds up to its end has healed and is dropped, and
    /// so is a dependency the doc now holds. The binding is `forked`
    /// when the host's `known` vv also lacks what a stall waits on:
    /// the keeper's log never carried it, so no resub heals it. That
    /// is a parked peer's own earlier ops (`keeper < start`), or a
    /// dependency on another peer's op that neither the doc nor
    /// `known` holds (`waits_on`).
    // r[impl sync.fork.detect]
    // r[impl sync.model.stuck]
    pub fn report(&mut self, local: &str, page: &mut Page, known: &[u8]) -> Option<Value> {
        if !self.ranges.contains_key(local) && !self.deps.contains_key(local) {
            return None;
        }
        let vv = page.oplog_vv();
        let have = |p: &u64| vv.get(p).copied().unwrap_or(0);
        let held = self.ranges.entry(local.to_string()).or_default();
        held.retain(|peer, r| have(peer) < r.1);
        let deps = self.deps.entry(local.to_string()).or_default();
        deps.retain(|peer, c| have(peer) <= *c);
        if held.is_empty() {
            // Nothing parked any more: whatever it waited on landed.
            self.ranges.remove(local);
            self.deps.remove(local);
            return None;
        }
        let kv = Page::vv_from_bytes(known);
        let keeper_of = |p: &u64| kv.as_ref().and_then(|k| k.get(p).copied()).unwrap_or(0);
        let mut forked = false;
        let mut peers = Vec::new();
        let mut rows = Vec::new();
        for (peer, &(start, end)) in held.iter() {
            let keeper = keeper_of(peer);
            // The missing span is `have..start`. A keeper that holds it
            // will serve it on resub; one that does not never will.
            let orphan = keeper < start;
            forked |= orphan;
            if orphan {
                peers.push(peer.to_string());
            }
            rows.push(json!({
                "peer": peer.to_string(), "have": have(peer), "start": start,
                "end": end, "keeper": keeper, "orphan": orphan,
            }));
        }
        let mut waits = Vec::new();
        for (peer, &ctr) in deps.iter() {
            // A parked peer's own gap is its row's business.
            if held.contains_key(peer) || keeper_of(peer) > ctr {
                continue;
            }
            forked = true;
            peers.push(peer.to_string());
            waits.push(json!({"peer": peer.to_string(), "counter": ctr, "have": have(peer), "keeper": keeper_of(peer)}));
        }
        Some(json!({"forked": forked, "orphan_peers": peers, "stalled": rows, "waits_on": waits}))
    }

    /// Accepted losses (`sync.lost.drop`): `lost` maps a peer to the
    /// first counter of its that is gone for good. When every reason
    /// the binding reads forked waits on a lost op (a parked peer's own
    /// gap reaching a lost counter, or a dependency on one), the parked
    /// ops can never apply: drop the binding's stalls, and answer the
    /// known version with each parked peer clamped to what the doc holds
    /// and each lost peer to its `from`. `None` when nothing is excused
    /// or a fork reason stands that no loss covers.
    // r[impl sync.lost.drop]
    pub fn excuse(&mut self, local: &str, page: &mut Page, known: &[u8], lost: &BTreeMap<u64, i32>) -> Option<Vec<u8>> {
        if lost.is_empty() || (!self.ranges.contains_key(local) && !self.deps.contains_key(local)) {
            return None;
        }
        let vv = page.oplog_vv();
        let have = |p: &u64| vv.get(p).copied().unwrap_or(0);
        let kv = Page::vv_from_bytes(known)?;
        let keeper_of = |p: &u64| kv.get(p).copied().unwrap_or(0);
        let held = self.ranges.get(local).cloned().unwrap_or_default();
        let held: BTreeMap<u64, (i32, i32)> = held.into_iter().filter(|(p, r)| have(p) < r.1).collect();
        let deps: BTreeMap<u64, i32> = self
            .deps
            .get(local)
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|(p, c)| have(p) <= *c)
            .collect();
        let is_lost = |p: &u64, c: i32| lost.get(p).is_some_and(|f| c >= *f);
        let mut excused = false;
        for (peer, &(start, _)) in &held {
            if keeper_of(peer) < start {
                if !is_lost(peer, start - 1) {
                    return None;
                }
                excused = true;
            }
        }
        for (peer, &ctr) in &deps {
            if held.contains_key(peer) || keeper_of(peer) > ctr {
                continue;
            }
            if !is_lost(peer, ctr) {
                return None;
            }
            excused = true;
        }
        if !excused {
            return None;
        }
        self.ranges.remove(local);
        self.deps.remove(local);
        let mut out = kv.clone();
        for peer in held.keys() {
            if let Some(k) = out.get_mut(peer) {
                *k = (*k).min(have(peer));
            }
        }
        for (peer, from) in lost {
            if let Some(k) = out.get_mut(peer) {
                *k = (*k).min((*from).max(have(peer)));
            }
        }
        Some(out.encode())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ImportStatus.pending` flattened to `(peer, start, end)`, the
    /// way the import path in `main.rs` flattens it.
    fn import(page: &mut Page, bytes: &[u8]) -> Vec<(u64, i32, i32)> {
        let st = page.import_update_status(bytes).expect("import");
        st.pending
            .map(|p| p.iter().map(|(peer, (s, e))| (*peer, *s, *e)).collect())
            .unwrap_or_default()
    }

    /// The 2026-11-20 market fork in miniature. A writer's early ops
    /// reach no replica (the keeper never carried them); its later ops
    /// do, and park on the reader. `self sync` must call that binding
    /// forked and name the writer's peer. An `orphans` export of that
    /// peer from the writer's own copy, imported on the reader (the
    /// half `relay {bytes}` does before it seals), heals it.
    // r[verify sync.fork.detect]
    // r[verify sync.fork.relay]
    #[test]
    fn a_fork_is_reported_then_healed_by_an_orphans_export() {
        const P: u64 = 17225276133342644732;
        let mut writer = Page::bare();
        writer.set_peer_id(P).unwrap();
        let mut reader = Page::bare();
        reader.set_peer_id(7).unwrap();

        // The early ops: never sent anywhere.
        for i in 0..20 {
            writer.add_card(0.0, i as f64 * 10.0, 100.0, "md", &format!("early {i}")).unwrap();
        }
        let gap = writer.vv_bytes();
        // The later ops: sent, but they depend on the early ones.
        for i in 0..5 {
            writer.add_card(200.0, i as f64 * 10.0, 100.0, "md", &format!("late {i}")).unwrap();
        }
        let tail = writer.export_since(Page::vv_from_bytes(&gap)).unwrap();

        let pending = import(&mut reader, &tail);
        assert!(pending.iter().any(|(p, _, _)| *p == P), "the tail parks: {pending:?}");
        assert_eq!(reader.cards().len(), 0, "nothing parked is visible");

        let mut stalls = Stalls::default();
        stalls.note("m", &pending);
        // The keeper holds only what it relayed: the reader's own vv.
        let known = reader.vv_bytes();
        let rep = stalls.report("m", &mut reader, &known).expect("a stall is open");
        assert_eq!(rep["forked"], json!(true));
        assert_eq!(rep["orphan_peers"], json!([P.to_string()]));

        // A keeper that does hold the early ops makes it plain lag.
        let rep = stalls.report("m", &mut reader, &writer.vv_bytes()).unwrap();
        assert_eq!(rep["forked"], json!(false), "keeper can serve it: behind, not forked");

        // `orphans {peers:[P]}` on the writer's body, imported on the reader.
        let orphans = writer.export_own_since(&[], &[P]).unwrap();
        reader.import_update(&orphans).unwrap();
        assert_eq!(reader.cards().len(), 25, "early and parked late cards all land");
        assert!(stalls.report("m", &mut reader, &known).is_none(), "healed stalls drop");
    }

    #[test]
    fn note_widens_and_ignores_empty() {
        let mut s = Stalls::default();
        s.note("a", &[]);
        assert!(s.ranges.is_empty());
        s.note("a", &[(1, 10, 20)]);
        s.note("a", &[(1, 5, 15), (2, 0, 3)]);
        assert_eq!(s.ranges["a"][&1], (5, 20));
        assert_eq!(s.ranges["a"][&2], (0, 3));
    }

    /// Finding 2 (model tape `w2 12 z` with `born_new`, switch
    /// `detect_cross`): the foreman's stuck market. A page born
    /// through `Page::new` holds birth ops under a peer no body owns.
    /// Every writer's first op builds on them, and nobody pushes them.
    /// A fresh replica parks every write from counter 0, so each row
    /// reads `have 0, start 0` and `keeper < start` never holds. The
    /// report must name the birth peer and call the binding forked.
    // r[verify sync.model.stuck]
    #[test]
    fn a_stall_on_another_peers_op_is_a_fork() {
        let mut born = Page::new().unwrap();
        let birth = born.peer_id();
        const DEVON: u64 = 11;
        const GEORGIE: u64 = 22;
        born.set_peer_id(DEVON).unwrap();
        born.add_card(0.0, 0.0, 100.0, "md", "devon's card").unwrap();
        let mut georgie = Page::bare();
        georgie.import_update(&born.export_since(None).unwrap()).unwrap();
        georgie.set_peer_id(GEORGIE).unwrap();
        georgie.add_card(0.0, 50.0, 100.0, "md", "georgie's card").unwrap();
        // Each writer pushes only its own ops (`export_own_since`).
        let writes = [
            born.export_own_since(&[], &[DEVON]).unwrap(),
            georgie.export_own_since(&[], &[GEORGIE]).unwrap(),
        ];
        let mut reader = Page::bare();
        let mut stalls = Stalls::default();
        let mut known: Vec<u8> = Vec::new();
        for w in &writes {
            let pending = import(&mut reader, w);
            stalls.note("m", &pending);
            let vv = reader.oplog_vv();
            let lacking: Vec<(u64, i32)> = Page::blob_deps(w)
                .unwrap()
                .into_iter()
                .filter(|(p, c)| vv.get(p).copied().unwrap_or(0) <= *c)
                .collect();
            if !pending.is_empty() {
                stalls.note_deps("m", &lacking);
            }
            known = Page::vv_merge(&known, &Page::update_end_vv(w).unwrap()).unwrap();
        }
        let rep = stalls.report("m", &mut reader, &known).expect("a stall is open");
        let rows = rep["stalled"].as_array().unwrap();
        assert_eq!(rows.len(), 2, "{rep}");
        assert!(rows.iter().all(|r| r["have"] == json!(0) && r["start"] == json!(0)), "{rep}");
        assert_eq!(rep["forked"], json!(true), "{rep}");
        assert_eq!(rep["orphan_peers"], json!([birth.to_string()]), "{rep}");
        // The owner's own copy holds the birth ops: an `orphans` export
        // of that peer heals the reader, and the stall drops.
        reader.import_update(&born.export_own_since(&[], &[birth]).unwrap()).unwrap();
        assert_eq!(reader.cards().len(), 3, "the birth cell and both cards land");
        assert!(stalls.report("m", &mut reader, &known).is_none());
    }
}
