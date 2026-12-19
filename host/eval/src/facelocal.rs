//! Per-viewer local state for `ui::Face` models.
//!
//! A face model with `fn local(self) -> L` and
//! `fn with_local(self, l: L) -> Self` splits in two. The shared part is
//! the card prop `ui.KEY`: a page write that syncs to every reader. The
//! local part `L` belongs to one viewer. The host keeps it in a store
//! keyed by page, card and viewer. It feeds the store to a run
//! (`page::local`) and takes the run's local writes (`page::set_local`)
//! apart from the page ops. An event that changes only `L` makes no
//! page op.

use std::collections::BTreeMap;

use crate::pagemod::Card;

/// One viewer's local values on one page: card id, then key, then the
/// value (JSON text for a face model).
pub type Locals = BTreeMap<String, BTreeMap<String, String>>;

/// A card as a host sends it, with this viewer's local values beside
/// the page's fields. The page never stores `local`.
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct CardIn {
    #[serde(flatten)]
    pub card: Card,
    #[serde(default)]
    pub local: BTreeMap<String, String>,
}

/// Split host cards into the page's cards and this viewer's locals.
/// A card with no local values adds no entry.
// r[impl ui.face.local.store]
pub fn split_locals(cards: Vec<CardIn>) -> (Vec<Card>, Locals) {
    let mut locals = Locals::new();
    let cards = cards
        .into_iter()
        .map(|c| {
            if !c.local.is_empty() {
                locals.insert(c.card.id.clone(), c.local);
            }
            c.card
        })
        .collect();
    (cards, locals)
}

/// One local write a run made: the viewer's new value for `key` on
/// `card`. It is never a page op.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LocalWrite {
    pub card: String,
    pub key: String,
    pub value: String,
}

/// The local store of a host that serves several viewers. Values are
/// keyed by page, card and viewer, so one viewer's writes never reach
/// another viewer.
#[derive(Debug, Clone, Default)]
pub struct LocalStore {
    map: BTreeMap<(String, String, String), BTreeMap<String, String>>,
}

// r[impl ui.face.local.store]
// r[impl ui.face.local.isolation]
impl LocalStore {
    /// What `viewer` keeps on `page`, card by card, to feed a run.
    pub fn locals(&self, page: &str, viewer: &str) -> Locals {
        self.map
            .iter()
            .filter(|((p, _, v), _)| p == page && v == viewer)
            .map(|((_, card, _), vals)| (card.clone(), vals.clone()))
            .collect()
    }

    /// Keep the local writes one run made for `viewer` on `page`.
    pub fn apply(&mut self, page: &str, viewer: &str, writes: &[LocalWrite]) {
        for w in writes {
            let at = (page.to_string(), w.card.clone(), viewer.to_string());
            self.map
                .entry(at)
                .or_default()
                .insert(w.key.clone(), w.value.clone());
        }
    }

    /// One value `viewer` keeps for `key` on a card of `page`.
    pub fn get(&self, page: &str, card: &str, viewer: &str, key: &str) -> Option<&str> {
        let at = (page.to_string(), card.to_string(), viewer.to_string());
        self.map
            .get(&at)
            .and_then(|vals| vals.get(key))
            .map(String::as_str)
    }
}

/// The adapter for a face model that splits local state. The shared
/// part is read from the card prop as the single-model adapter reads
/// it. The viewer's part comes from `page::local`, else the binding's
/// own. After an event:
///
/// - the shared part, with the local part reset to the binding's own,
///   is written to the prop only when it changed;
/// - the viewer's part is written with `page::set_local` only when it
///   changed.
///
/// So a local-only event writes no prop, and the shared prop never
/// holds one viewer's local state. Struct assignment shares in Lina,
/// so both "before" strings are encoded before the handler runs, and
/// each reset decodes a fresh copy of the binding's local part.
///
/// A model that also has `page_writes` hands its pending vault writes
/// over after the event, as the single-model adapter does.
// r[impl ui.face.local.split]
// r[impl ui.face.local.zero-writes]
// r[impl ui.face.local.keep]
pub(crate) fn adapter(
    index: usize,
    ty: &str,
    initial: &str,
    key: &str,
    from_text: bool,
    writes: bool,
) -> String {
    let fresh = format!("std::json::decode(start) absolve |_| {initial}.local()");
    let apply = if writes {
        "{
            let drained = ui::apply(tree, face, ev.key, ev.value).page_writes();
            for w in drained.0 { page::vault(w.0, w.1) }
            drained.1
        }"
    } else {
        "ui::apply(tree, face, ev.key, ev.value)"
    };
    let (read, before, after) = if from_text {
        (
            format!(
                r#"let stored: (str, {ty}) = std::json::decode(raw) absolve |_| (me.text, {initial});
    let model = if stored.0 == me.text {{ stored.1 }} else {{ {initial} }};"#
            ),
            format!("(me.text, model.with_local({fresh}))"),
            format!("(me.text, next.with_local({fresh}))"),
        )
    } else {
        (
            format!("let model: {ty} = std::json::decode(raw) absolve |_| {initial};"),
            format!("model.with_local({fresh})"),
            format!("next.with_local({fresh})"),
        )
    };
    format!(
        r#"
fn __widget{index}(me: page::Card, ev: page::PageEv, update: bool) -> ui::View<{ty}> {{
    let raw = page::prop(me.id, "ui.{key}") ?? "";
    {read}
    let start = std::json::encode({initial}.local()) absolve |_| "";
    let before = std::json::encode({before}) absolve |_| raw;
    let mine_raw = page::local(me.id, "ui.{key}") ?? start;
    let face = model.with_local(std::json::decode(mine_raw) absolve |_| {initial}.local());
    let mine = std::json::encode(face.local()) absolve |_| mine_raw;
    let tree = face.view();
    if update {{
        let next = {apply};
        let after = std::json::encode({after}) absolve |_| raw;
        if after != before {{ page::set_prop(me.id, "ui.{key}", after) }}
        let mine_next = std::json::encode(next.local()) absolve |_| mine;
        if mine_next != mine {{ page::set_local(me.id, "ui.{key}", mine_next) }}
    }}
    tree
}}
"#
    )
}
