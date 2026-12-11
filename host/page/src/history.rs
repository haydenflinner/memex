//! Undo as transitions, not snapshots.
//!
//! Each `Page` carries a Loro [`UndoManager`] bound to its doc: every commit
//! by this peer records a step whose undo applies *inverse ops*. A revert
//! is just another transition, so it merges to peers like any edit and
//! never discards remote work the way a wholesale snapshot restore did.
//! `checkpoint()` wraps gestures in an undo `group` so a gesture stays one
//! step no matter where intermediate commits land.
//!
//! Live sync imports (other tabs, peers, the library) are not steps:
//! undo only ever reverts this user's own work. A remote import that
//! touches the open gesture's containers makes Loro end its group, so a
//! gesture can span several manager items. Each item carries the
//! gesture's tag (`Page::set_undo_tag`) and undo pops them together.
//!
//! The manager only sees this peer's local ops, so two step kinds live
//! here instead, ordered against gesture steps in `steps`:
//! - `Transition`. Explicit merges (patchset merge, file import, a
//!   checkpoint restore): `spans` are the op ranges the merge imported;
//!   undo appends their op-level inverse (`undo_span`), so concurrent
//!   edits and later merges survive. Unlike `revert_to`, which would
//!   rewind state and eat them.
//! - `Swap`. Restores of arbitrary bytes (checkpoint ring, file loads):
//!   genuinely level-triggered, undone by swapping the snapshot back.

use loro::{IdSpan, LoroValue, VersionVector};

use super::{Page, Result};

const MAX_DEPTH: usize = 64;

/// One undoable thing, in order. `Gesture` replays through the doc's
/// UndoManager; the rest are transitions this stack applies itself.
#[derive(Debug)]
enum Step {
    /// A gesture recorded by the UndoManager, every manager item
    /// stamped with `tag`.
    Gesture { tag: i64 },
    /// An op-level transition, `spans` is always "the op set to invert
    /// next": undo replaces it with the inverse ops it emitted, redo
    /// does the same coming back.
    Transition { spans: Vec<IdSpan> },
    /// Wholesale replace, undo restores `undo` bytes, redo `redo` bytes.
    Swap { undo: Vec<u8>, redo: Vec<u8> },
}

#[derive(Debug, Default)]
pub struct History {
    steps: Vec<Step>,
    redo: Vec<Step>,
    /// The last gesture tag handed out.
    tag: i64,
}

impl History {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn can_undo(&self) -> bool {
        !self.steps.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo_len(&self) -> usize {
        self.steps.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    pub fn depth(&self) -> usize {
        self.undo_len() + self.redo_len()
    }

    pub fn is_empty(&self) -> bool {
        self.depth() == 0
    }

    pub fn counts_overlay(&self) -> String {
        format!(
            "undo      {}\nredo      {}\ndepth     {}\nempty     {}",
            self.undo_len(),
            self.redo_len(),
            self.depth(),
            self.is_empty()
        )
    }

    pub fn undo_status(&self) -> String {
        format!("undo  {} left", self.undo_len())
    }

    pub fn redo_status(&self) -> String {
        format!("redo  {} ahead", self.redo_len())
    }

    /// Start a new undo step: flush the previous gesture's pending ops into
    /// its group, then open a fresh group for what comes next. Called by the
    /// host's `gesture()` before each mutating gesture (typing bursts and
    /// card drags coalesce by not calling this).
    pub fn checkpoint(&mut self, page: &mut Page) {
        page.commit();
        page.undo_mgr().group_end();
        self.tag += 1;
        page.set_undo_tag(self.tag);
        let _ = page.undo_mgr().group_start();
        self.steps.push(Step::Gesture { tag: self.tag });
        self.redo.clear();
        if self.steps.len() > MAX_DEPTH {
            self.steps.remove(0);
        }
    }

    /// A merge, undo inverts exactly the op spans it imported, so peer
    /// edits that arrived after it survive. Capture `pre` as
    /// `page.oplog_vv()` *before* the merge; the step records the
    /// imported spans (`pre` → now). A merge that imported nothing is
    /// not a step.
    pub fn push_transition(&mut self, page: &mut Page, pre: &VersionVector) {
        self.close_group(page);
        let spans = page.spans_since(pre);
        if spans.is_empty() {
            return;
        }
        self.steps.push(Step::Transition { spans });
        self.redo.clear();
        if self.steps.len() > MAX_DEPTH {
            self.steps.remove(0);
        }
    }

    /// A live sync import just landed (`Page::import_update`). It is not
    /// an undo step. If it touched the open gesture's containers, Loro
    /// ended the gesture's group, open a fresh one, so the rest of the
    /// gesture (a stroke still being drawn, a typing run) records as one
    /// more item under the same tag instead of one item per commit.
    pub fn after_import(&mut self, page: &mut Page) {
        if matches!(self.steps.last(), Some(Step::Gesture { .. })) {
            // Err = the group is still open (the import was disjoint).
            let _ = page.undo_mgr().group_start();
        }
    }

    /// Undo every top manager item stamped `tag`; returns how many.
    /// The redo items this pushes carry `tag` too.
    fn undo_tagged(page: &mut Page, tag: i64) -> Result<usize> {
        let was = page.undo_tag();
        page.set_undo_tag(tag);
        let mut n = 0;
        let r = (|| {
            while page.undo_mgr().top_undo_value() == Some(LoroValue::I64(tag)) {
                if !page.undo_mgr().undo()? {
                    break;
                }
                n += 1;
            }
            Ok(n)
        })();
        page.set_undo_tag(was);
        r
    }

    fn redo_tagged(page: &mut Page, tag: i64) -> Result<usize> {
        let was = page.undo_tag();
        page.set_undo_tag(tag);
        let mut n = 0;
        let r = (|| {
            while page.undo_mgr().top_redo_value() == Some(LoroValue::I64(tag)) {
                if !page.undo_mgr().redo()? {
                    break;
                }
                n += 1;
            }
            Ok(n)
        })();
        page.set_undo_tag(was);
        r
    }

    fn tag_of(v: Option<LoroValue>) -> Option<i64> {
        match v {
            Some(LoroValue::I64(t)) => Some(t),
            _ => None,
        }
    }

    /// A wholesale page replace (`Page::restore`), checkpoint rings, file
    /// loads. Undo swaps the pre-restore snapshot back. The undo manager
    /// rebinds inside `restore`, so gesture steps recorded against the old
    /// doc are dead markers, dropping them keeps the stack honest.
    pub fn push_swap(&mut self, was: Vec<u8>, now: Vec<u8>) {
        self.steps.retain(|s| !matches!(s, Step::Gesture { .. }));
        self.steps.push(Step::Swap {
            undo: was,
            redo: now,
        });
        self.redo.clear();
        if self.steps.len() > MAX_DEPTH {
            self.steps.remove(0);
        }
    }

    /// Forget every undo and redo step, the page's own and the undo
    /// manager's. A page that was just made (a template, then its name
    /// and its blank source written over it) calls this, so undo cannot
    /// walk back into the template and give the new page the template's
    /// name and cards.
    // r[impl page.history.sealed-birth]
    pub fn seal(&mut self, page: &mut Page) {
        self.close_group(page);
        self.steps.clear();
        self.redo.clear();
        page.undo_mgr().clear();
    }

    /// Flush any pending ops and end the open gesture group.
    fn close_group(&mut self, page: &mut Page) {
        page.commit();
        page.undo_mgr().group_end();
    }

    /// Drop the most recent step without applying it, the gesture it
    /// guarded was cancelled (a stroke cut short). The cancelled gesture's
    /// recorded span is a net-zero inverse (insert, then delete), and
    /// UndoManager pops *through* no-op steps, so the next real undo lands
    /// on the gesture before it with no dead press. Just drop our marker.
    pub fn discard(&mut self, page: &mut Page) {
        if matches!(self.steps.last(), Some(Step::Gesture { .. })) {
            self.steps.pop();
        }
        self.close_group(page);
    }

    /// Undo the newest step. `Ok(false)` if there is nothing to undo.
    /// Dead `Gesture` markers (empty gestures, or steps wiped by a doc
    /// swap) fall through to the next step. When `steps` is exhausted the
    /// manager may still hold *orphan* spans, a non-disjoint merge splits
    /// an open gesture group, leaving its pre-merge half recorded with no
    /// marker. Those drain last, which is the right order anyway: they are
    /// always older than every remaining marker.
    pub fn undo(&mut self, page: &mut Page) -> Result<bool> {
        self.close_group(page);
        while let Some(mut step) = self.steps.pop() {
            match &mut step {
                Step::Gesture { tag } => {
                    // A cancelled gesture (`discard()`) can leave an
                    // undecidable net-zero item on top of Loro's undo stack
                    // with a newer tag (> *tag). Drain such dead items so
                    // they never shadow `*tag`; if Loro's dead-step skipping
                    // already reverted `*tag` in the same call, drain any
                    // remaining items of `*tag` and count the step undone.
                    let mut reverted = false;
                    while let Some(top) = Self::tag_of(page.undo_mgr().top_undo_value()) {
                        if top <= *tag {
                            break;
                        }
                        let before = page.undo_mgr().undo_count();
                        let was = page.undo_tag();
                        page.set_undo_tag(*tag);
                        let did = page.undo_mgr().undo();
                        page.set_undo_tag(was);
                        if did? {
                            reverted = true;
                            break;
                        }
                        if page.undo_mgr().undo_count() >= before {
                            break;
                        }
                    }
                    if Self::undo_tagged(page, *tag)? > 0 || reverted {
                        self.redo.push(step);
                        return Ok(true);
                    }
                }
                Step::Transition { spans } => {
                    let emitted = page.revert_spans(spans)?;
                    if emitted.is_empty() {
                        // The transition's ops are already dead, a dead
                        // marker, fall through to the next step.
                        continue;
                    }
                    *spans = emitted;
                    self.redo.push(step);
                    return Ok(true);
                }
                Step::Swap { undo, .. } => {
                    page.restore(undo)?;
                    self.steps.retain(|s| !matches!(s, Step::Gesture { .. }));
                    self.redo.push(step);
                    return Ok(true);
                }
            }
        }
        while let Some(tag) = Self::tag_of(page.undo_mgr().top_undo_value()) {
            let before = page.undo_mgr().undo_count();
            if Self::undo_tagged(page, tag)? > 0 {
                self.redo.push(Step::Gesture { tag });
                return Ok(true);
            }
            if page.undo_mgr().undo_count() >= before {
                break;
            }
        }
        Ok(false)
    }

    /// Redo the most recently undone step. `Ok(false)` if empty.
    /// Orphan spans mirrored onto the manager's redo stack drain after the
    /// marked steps, symmetric with `undo`.
    pub fn redo(&mut self, page: &mut Page) -> Result<bool> {
        self.close_group(page);
        while let Some(mut step) = self.redo.pop() {
            match &mut step {
                Step::Gesture { tag } => {
                    if Self::redo_tagged(page, *tag)? > 0 {
                        self.steps.push(step);
                        return Ok(true);
                    }
                }
                Step::Transition { spans } => {
                    let emitted = page.revert_spans(spans)?;
                    if emitted.is_empty() {
                        continue;
                    }
                    *spans = emitted;
                    self.steps.push(step);
                    return Ok(true);
                }
                Step::Swap { redo, .. } => {
                    page.restore(redo)?;
                    self.steps.retain(|s| !matches!(s, Step::Gesture { .. }));
                    self.steps.push(step);
                    return Ok(true);
                }
            }
        }
        if let Some(tag) = Self::tag_of(page.undo_mgr().top_redo_value()) {
            if Self::redo_tagged(page, tag)? > 0 {
                self.steps.push(Step::Gesture { tag });
                return Ok(true);
            }
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Pen;

    fn append(page: &mut Page, text: &str) {
        let len = page.source_len().unwrap();
        page.splice_source(len, 0, text).unwrap();
    }

    #[test]
    fn undo_restores_source() {
        let mut page = Page::new().unwrap();
        let mut hist = History::new();
        assert!(hist.is_empty());
        let original = page.source().unwrap();
        hist.checkpoint(&mut page);
        append(&mut page, "\n// gone\n");
        assert!(page.source().unwrap().contains("// gone"));
        assert!(hist.undo(&mut page).unwrap());
        assert_eq!(page.source().unwrap(), original);
        assert!(!page.source().unwrap().contains("// gone"));
    }

    // r[verify page.history.sealed-birth]
    #[test]
    fn a_sealed_page_cannot_undo_into_its_template() {
        let mut page = Page::new().unwrap();
        let mut hist = History::new();
        let template = page.name().unwrap();
        hist.checkpoint(&mut page);
        page.set_name("zz-new").unwrap();
        hist.checkpoint(&mut page);
        page.replace_source("").unwrap();
        hist.seal(&mut page);
        assert_eq!(hist.undo_len(), 0);
        assert!(!hist.undo(&mut page).unwrap(), "nothing before the page's birth to undo");
        assert_eq!(page.name().unwrap(), "zz-new", "the template was {template:?}");
        assert_eq!(page.source().unwrap(), "");
        // Edits after the seal still undo, one at a time.
        hist.checkpoint(&mut page);
        append(&mut page, "let a = 1\n");
        assert!(hist.undo(&mut page).unwrap());
        assert_eq!(page.source().unwrap(), "");
        assert!(!hist.undo(&mut page).unwrap());
        assert_eq!(page.name().unwrap(), "zz-new");
    }

    #[test]
    fn redo_brings_edit_back() {
        let mut page = Page::new().unwrap();
        let mut hist = History::new();
        hist.checkpoint(&mut page);
        assert_eq!(hist.undo_len(), 1);
        append(&mut page, "\n// x\n");
        hist.undo(&mut page).unwrap();
        assert_eq!(hist.redo_len(), 1);
        assert_eq!(hist.undo_len(), 0);
        assert!(hist.counts_overlay().contains("redo      1"));
        assert!(hist.redo_status().contains("1 ahead"));
        hist.redo(&mut page).unwrap();
        assert_eq!(hist.redo_len(), 0);
        assert!(hist.undo_status().contains("1 left"));
        assert!(page.source().unwrap().contains("// x"));
    }

    #[test]
    fn undo_restores_strokes() {
        let mut page = Page::new().unwrap();
        let mut hist = History::new();
        hist.checkpoint(&mut page);
        page.start_stroke(Pen::Comment, &crate::Ink::from_pen(Pen::Comment))
            .unwrap();
        assert_eq!(page.strokes().unwrap().len(), 1);
        hist.undo(&mut page).unwrap();
        assert!(page.strokes().unwrap().is_empty());
    }

    #[test]
    fn undo_keeps_the_color_that_was_painted() {
        let mut page = Page::new().unwrap();
        let mut hist = History::new();
        let gold = crate::Ink {
            color: [0.95, 0.78, 0.22, 1.0],
            brush: "Charcoal".into(),
            size: 0.3,
            erase: false,
        };
        hist.checkpoint(&mut page);
        page.start_stroke(Pen::Comment, &gold).unwrap();
        hist.checkpoint(&mut page);
        page.start_stroke(Pen::Comment, &crate::Ink::from_pen(Pen::Comment))
            .unwrap();
        hist.undo(&mut page).unwrap();
        let strokes = page.strokes().unwrap();
        assert_eq!(strokes.len(), 1);
        assert_eq!(strokes[0].color, gold.color);
        assert_eq!(strokes[0].brush, "Charcoal");
    }

    #[test]
    fn chan_frames_are_not_undone_by_gesture_undo() {
        let mut page = Page::new().unwrap();
        let mut hist = History::new();
        hist.checkpoint(&mut page);
        append(&mut page, "// gesture\n");
        // A frame push commits inside the gesture window, the "chan"
        // origin keeps it out of the recorded span.
        page.chan_push("pong", b"wire-frame").unwrap();
        hist.checkpoint(&mut page);
        append(&mut page, "// second\n");
        assert!(hist.undo(&mut page).unwrap());
        assert!(hist.undo(&mut page).unwrap());
        assert!(!page.source().unwrap().contains("// gesture"));
        assert_eq!(page.chan_frames("pong"), vec![b"wire-frame".to_vec()]);
        assert!(!hist.undo(&mut page).unwrap());
    }

    #[test]
    fn checkpoint_clears_redo() {
        let mut page = Page::new().unwrap();
        let mut hist = History::new();
        hist.checkpoint(&mut page);
        append(&mut page, "a");
        hist.undo(&mut page).unwrap();
        assert!(hist.can_redo());
        hist.checkpoint(&mut page);
        assert!(!hist.can_redo());
    }

    /// The point of the exercise: undo is edge-triggered, it appends
    /// counter-ops for *my* gesture only, so edits merged in from a peer
    /// between checkpoint and undo survive. (The old snapshot restore
    /// rewrote the whole doc and wiped them.)
    #[test]
    fn undo_preserves_concurrent_remote_edits() {
        let mut a = Page::new().unwrap();
        let mut b = Page::load(&a.save()).unwrap();
        let mut hist = History::new();

        hist.checkpoint(&mut a);
        append(&mut a, "local line\n");
        // a peer's concurrent edit merges in mid-gesture history
        append(&mut b, "remote line\n");
        a.merge(&mut b).unwrap();

        assert!(hist.undo(&mut a).unwrap());
        let src = a.source().unwrap();
        assert!(!src.contains("local line"), "{src}");
        assert!(src.contains("remote line"), "{src}");
    }

    /// Undoing a *merge* appends the op-level inverse of just the ops it
    /// imported, the peer's ops stay in the oplog and a redo (or a
    /// resync) restores the merged state.
    #[test]
    fn merge_is_an_undoable_transition() {
        let mut a = Page::new().unwrap();
        let mut b = Page::load(&a.save()).unwrap();
        let mut hist = History::new();

        append(&mut b, "remote\n");
        let pre = a.oplog_vv();
        a.merge(&mut b).unwrap();
        hist.push_transition(&mut a, &pre);
        assert!(a.source().unwrap().contains("remote"));

        assert!(hist.undo(&mut a).unwrap());
        assert!(!a.source().unwrap().contains("remote"));
        assert!(hist.redo(&mut a).unwrap());
        assert!(a.source().unwrap().contains("remote"));
    }

    /// The discriminator between op-level and state-level transition
    /// undo: merge B is tracked, merge C arrives *untracked* (a silent
    /// sync, the multiplayer path). Undoing B's transition must leave
    /// C's content alone; a `revert_to(pre)` would rewind state past B
    /// and eat C with it.
    #[test]
    fn transition_undo_preserves_untracked_remote_ops() {
        let mut a = Page::new().unwrap();
        let mut b = Page::load(&a.save()).unwrap();
        let mut c = Page::load(&a.save()).unwrap();
        let mut hist = History::new();

        append(&mut b, "// from b\n");
        let pre = a.oplog_vv();
        a.merge(&mut b).unwrap();
        hist.push_transition(&mut a, &pre);
        // C merges in silently, no step, like a live-sync import
        append(&mut c, "// from c\n");
        a.merge(&mut c).unwrap();

        assert!(hist.undo(&mut a).unwrap());
        let src = a.source().unwrap();
        assert!(!src.contains("// from b"), "{src}");
        assert!(src.contains("// from c"), "{src}");
    }

    /// Same invariant from the other side: local ops committed after the
    /// tracked merge, orphaned spans a gesture hasn't claimed yet,
    /// survive its undo too.
    #[test]
    fn transition_undo_preserves_untracked_local_ops() {
        let mut a = Page::new().unwrap();
        let mut b = Page::load(&a.save()).unwrap();
        let mut hist = History::new();

        append(&mut b, "// from b\n");
        let pre = a.oplog_vv();
        a.merge(&mut b).unwrap();
        hist.push_transition(&mut a, &pre);
        append(&mut a, "// mine\n");
        a.commit();

        assert!(hist.undo(&mut a).unwrap());
        let src = a.source().unwrap();
        assert!(!src.contains("// from b"), "{src}");
        assert!(src.contains("// mine"), "{src}");
    }

    /// Gesture undo and transition undo interleave correctly, one ordered
    /// stack, one `undo` press per thing the user did.
    #[test]
    fn gestures_and_transitions_interleave() {
        let mut a = Page::new().unwrap();
        let mut b = Page::load(&a.save()).unwrap();
        let mut hist = History::new();

        hist.checkpoint(&mut a);
        append(&mut a, "one\n");
        append(&mut b, "remote\n");
        let pre = a.oplog_vv();
        a.merge(&mut b).unwrap();
        hist.push_transition(&mut a, &pre);
        hist.checkpoint(&mut a);
        append(&mut a, "two\n");

        // newest first: gesture "two", then the merge, then gesture "one"
        assert!(hist.undo(&mut a).unwrap());
        assert!(!a.source().unwrap().contains("two"));
        assert!(a.source().unwrap().contains("remote"));
        assert!(a.source().unwrap().contains("one"));
        assert!(hist.undo(&mut a).unwrap());
        assert!(!a.source().unwrap().contains("remote"));
        assert!(hist.undo(&mut a).unwrap());
        assert!(!a.source().unwrap().contains("one"));
        assert!(!hist.undo(&mut a).unwrap());
    }

    /// A merge touching the same containers as an open gesture group ends
    /// that group inside the manager (`is_disjoint_with_group`), the
    /// gesture's post-merge half records as a separate span with no marker
    /// of its own. `undo` drains these orphans after the marked steps, so
    /// the whole gesture stays reachable and the remote ops never become
    /// an undo step at all.
    #[test]
    fn non_disjoint_merge_splits_the_open_group_but_undo_takes_both_halves() {
        let mut a = Page::new().unwrap();
        let mut b = Page::load(&a.save()).unwrap();
        let mut hist = History::new();

        hist.checkpoint(&mut a);
        append(&mut a, "// one\n");
        a.commit();
        append(&mut b, "// remote\n");
        a.merge(&mut b).unwrap();
        append(&mut a, "// two\n");

        // Loro split the gesture into two items at the merge; both carry
        // the gesture's tag, so one undo takes both halves.
        assert!(hist.undo(&mut a).unwrap());
        assert!(!a.source().unwrap().contains("// two"));
        assert!(!a.source().unwrap().contains("// one"));
        // remote work survives, the import never became an undo step
        assert!(a.source().unwrap().contains("// remote"));
        assert!(!hist.undo(&mut a).unwrap());
    }

    #[test]
    fn swap_undo_restores_snapshot() {
        let mut page = Page::new().unwrap();
        let mut hist = History::new();
        append(&mut page, "v1\n");
        let was = page.save();
        let mut other = Page::new().unwrap();
        append(&mut other, "v2\n");
        let now = other.save();
        page.restore(&now).unwrap();
        hist.push_swap(was, now.clone());
        assert!(page.source().unwrap().contains("v2"));
        assert!(!page.source().unwrap().contains("v1"));

        assert!(hist.undo(&mut page).unwrap());
        assert!(page.source().unwrap().contains("v1"));
        assert!(hist.redo(&mut page).unwrap());
        assert!(page.source().unwrap().contains("v2"));
    }

    #[test]
    fn discard_consumes_the_cancelled_step() {
        let mut page = Page::new().unwrap();
        let mut hist = History::new();
        hist.checkpoint(&mut page);
        append(&mut page, "// gesture\n");
        hist.checkpoint(&mut page);
        let h = page
            .start_stroke(Pen::Comment, &crate::Ink::from_pen(Pen::Comment))
            .unwrap();
        // cancel: the entry delete is applied, then the step discarded
        page.delete_stroke(&h.id).unwrap();
        hist.discard(&mut page);
        assert!(page.strokes().unwrap().is_empty());
        // the next undo lands on the gesture *before* the stroke
        assert!(hist.undo(&mut page).unwrap());
        assert!(!page.source().unwrap().contains("// gesture"));
    }

    /// A second replica of `page` (its own peer) plus the update that
    /// carries `edit` from it back to `page`.
    fn peer_edit(page: &mut Page, edit: impl FnOnce(&mut Page)) -> Vec<u8> {
        let mut b = Page::load(&page.save()).unwrap();
        let base = b.oplog_vv();
        edit(&mut b);
        b.commit();
        b.export_since(Some(base)).unwrap()
    }

    #[test]
    fn remote_import_is_not_an_undo_step() {
        let mut page = Page::new().unwrap();
        let mut hist = History::new();
        hist.checkpoint(&mut page);
        append(&mut page, "\n// mine\n");
        page.commit();
        let upd = peer_edit(&mut page, |b| {
            let id = b
                .add_card(900.0, 900.0, 200.0, crate::CELL_KIND_CODE, "// theirs")
                .unwrap();
            let _ = id;
        });
        page.import_update(&upd).unwrap();
        hist.after_import(&mut page);
        assert_eq!(hist.undo_len(), 1, "the import is not a step");
        // undo reverts my edit, not the collaborator's card
        assert!(hist.undo(&mut page).unwrap());
        let all: String = page.cards().iter().map(|c| c.text.clone()).collect();
        assert!(!all.contains("// mine"), "{all}");
        assert!(all.contains("// theirs"), "{all}");
        assert!(
            !hist.undo(&mut page).unwrap(),
            "nothing left: the peer edit is not undoable here"
        );
    }

    #[test]
    fn gesture_split_by_a_remote_import_undoes_as_one_step() {
        let mut page = Page::new().unwrap();
        let mut hist = History::new();
        let original = page.source().unwrap();
        hist.checkpoint(&mut page);
        append(&mut page, "\n// first half");
        page.commit();
        // same text container as the gesture: Loro ends the group here
        let upd = peer_edit(&mut page, |b| b.splice_source(0, 0, "// peer\n").unwrap());
        page.import_update(&upd).unwrap();
        hist.after_import(&mut page);
        append(&mut page, " second half\n");
        page.commit();
        append(&mut page, "// more of the same run\n");
        assert!(hist.undo(&mut page).unwrap());
        let src = page.source().unwrap();
        assert!(!src.contains("first half"), "{src}");
        assert!(!src.contains("second half"), "{src}");
        assert!(!src.contains("more of the same run"), "{src}");
        assert!(src.contains("// peer"), "{src}");
        assert_eq!(src.replace("// peer\n", ""), original);
        // and redo brings the whole gesture back
        assert!(hist.redo(&mut page).unwrap());
        let src = page.source().unwrap();
        assert!(
            src.contains("first half")
                && src.contains("second half")
                && src.contains("more of the same run"),
            "{src}"
        );
    }

    #[test]
    fn stroke_survives_a_remote_import_and_undoes_whole() {
        let mut page = Page::new().unwrap();
        let mut hist = History::new();
        let layer = page.layer_ids().unwrap()[0].clone();
        hist.checkpoint(&mut page);
        let ink = crate::Ink::from_pen(Pen::Comment);
        let h = page.start_stroke_on(&layer, &ink).unwrap();
        let pt = |i: f64| crate::Point {
            x: i,
            y: i,
            pressure: 0.5,
            time_ms: i,
            ..crate::Point::default()
        };
        page.push_point(&h, pt(1.0)).unwrap();
        page.push_point(&h, pt(2.0)).unwrap();
        page.commit();
        // a peer strokes on the same layer mid-draw
        let upd = peer_edit(&mut page, |b| {
            let hb = b.start_stroke_on(&layer, &ink).unwrap();
            b.push_point(&hb, pt(9.0)).unwrap();
        });
        page.import_update(&upd).unwrap();
        hist.after_import(&mut page);
        // the open stroke keeps drawing
        page.push_point(&h, pt(3.0)).unwrap();
        page.push_point(&h, pt(4.0)).unwrap();
        let mine = page
            .strokes()
            .unwrap()
            .into_iter()
            .find(|s| s.id == h.id)
            .unwrap();
        assert_eq!(mine.points.len(), 4);
        // one undo removes the whole stroke, the peer's stays
        assert!(hist.undo(&mut page).unwrap());
        let left = page.strokes().unwrap();
        assert!(left.iter().all(|s| s.id != h.id), "my stroke is gone");
        assert_eq!(left.len(), 1, "the peer's stroke stays");
    }

    #[test]
    fn rollback_revert_is_not_recorded_into_the_open_gesture() {
        let mut page = Page::new().unwrap();
        let mut hist = History::new();
        hist.checkpoint(&mut page);
        append(&mut page, "\n// mine\n");
        page.commit();
        let pre = page.oplog_vv().encode();
        let upd = peer_edit(&mut page, |b| {
            b.splice_source(0, 0, "// hostile\n").unwrap()
        });
        page.import_update(&upd).unwrap();
        page.revert_to_vv(&pre).unwrap();
        hist.after_import(&mut page);
        assert!(!page.source().unwrap().contains("// hostile"));
        // undoing my gesture must not replay the refused ops
        assert!(hist.undo(&mut page).unwrap());
        let src = page.source().unwrap();
        assert!(!src.contains("// hostile"), "{src}");
        assert!(!src.contains("// mine"), "{src}");
    }
}
