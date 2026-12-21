//! `page::`, the page's own cards as Nina values, and the message path.
//!
//! A program reads its page with `page::cards()` and changes it with one
//! native per op-table op (`insert`, `write`, `splice`, `move`, `rekind`,
//! `delete`, `goto`). A write does not touch a document here: it is
//! recorded as the op-table op it names (`{op: "write", card, text}`) and
//! applied to the snapshot, so later reads in the same run see it. The
//! host feeds the snapshot before the run ([`set_cards`]) and applies the
//! recorded ops after it ([`take_ops`]) through the same dispatcher an
//! agent's ops go through. Cards are addressed by id, the op table's
//! `card` selector.
//!
//! [`dispatch`] is the HyperCard run model: compile the page, run the top
//! level once, call the first `@on` handler named for the message along
//! the path, and hand back the ops. A handler that calls `pass()` sends
//! the message on.

use std::cell::{Cell, RefCell};

use lina::vm::conversion::{LinaType, TypeError};
use lina::vm::{api::Api, Ctx, Registry, SheetDown, SheetRight, Ty, Val};
use lina::{native, LinaStruct};

/// One card as a program sees it. `x`, `y`, `w`, `h` are sheet units as
/// stored, y down (`sheet→`, `sheet↓`, `sheet↔`, `sheet↕`), so they never
/// meet drawing pixels without a conversion. `name` is the card's first line when that line is a
/// name (an identifier after any `//`, `#` or `=`), else `""`.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct Card {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    #[lina_dim("sheet→")]
    pub x: f64,
    #[serde(default)]
    #[lina_dim("sheet↓")]
    pub y: f64,
    #[serde(default)]
    #[lina_dim("sheet↔")]
    pub w: f64,
    #[serde(default)]
    #[lina_dim("sheet↕")]
    pub h: f64,
    /// The card's properties (`page::set_prop`), stored in the card.
    #[serde(default)]
    pub props: std::collections::HashMap<String, String>,
}

/// The event a message carries: what happened (`"click"`, `"key"`), the
/// pointer in sheet units, and the key for a `key` message.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct PageEv {
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    #[lina_dim("sheet→")]
    pub x: f64,
    #[serde(default)]
    #[lina_dim("sheet↓")]
    pub y: f64,
    #[serde(default)]
    pub key: String,
    /// The payload a tree input carries (`input` messages: the field's
    /// new value; clicks may pass a string payload through `key`).
    #[serde(default)]
    pub value: String,
}

/// The card's name: its first line, stripped of a comment or heading
/// mark, when what is left is one identifier.
pub fn card_name(text: &str) -> String {
    let first = text.lines().next().unwrap_or("").trim();
    let bare = first.trim_start_matches(['/', '#', '=', ' ']).trim();
    let ok = !bare.is_empty()
        && bare.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && bare.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-');
    if ok { bare.to_string() } else { String::new() }
}

/// `c` with its `name` filled: the `name` property when the card has
/// one, else the first-line rule ([`card_name`]).
// r[impl page.card.props]
pub fn named(mut c: Card) -> Card {
    if let Some(n) = c.props.get("name") {
        c.name = n.clone();
    } else if c.name.is_empty() {
        c.name = card_name(&c.text);
    }
    c
}

/// The per-VM page state: the snapshot, the recorded ops, the next
/// provisional id, and the `pass()` flag of the message in flight.
#[derive(Default)]
pub struct PageIo {
    cards: RefCell<Vec<Card>>,
    ops: RefCell<Vec<serde_json::Value>>,
    next: Cell<u32>,
    passed: Cell<bool>,
    /// A read native ran: a game session's host feeds the cards from
    /// then on (the stream opt-in style of H5).
    wanted: Cell<bool>,
    /// This viewer's local values (`page::local`), fed before the run.
    locals: RefCell<crate::facelocal::Locals>,
    /// The local writes the run made (`page::set_local`), kept apart
    /// from `ops`: they never become page writes.
    local_ops: RefCell<Vec<crate::facelocal::LocalWrite>>,
}

fn io<'gc>(ctx: Ctx<'gc>) -> &'gc PageIo {
    ctx.fixture::<PageIo>()
}

fn record(ctx: Ctx, op: serde_json::Value) {
    io(ctx).ops.borrow_mut().push(op);
}

/// The id of the card `key` names: an id, else a card's name. A write
/// records the id, the op table's `card` selector.
fn resolve(ctx: Ctx, key: &str) -> String {
    let cards = io(ctx).cards.borrow();
    if cards.iter().any(|c| c.id == key) {
        return key.to_string();
    }
    cards
        .iter()
        .find(|c| !c.name.is_empty() && c.name == key)
        .map_or_else(|| key.to_string(), |c| c.id.clone())
}

fn with_card(ctx: Ctx, id: &str, f: impl FnOnce(&mut Card)) {
    if let Some(c) = io(ctx).cards.borrow_mut().iter_mut().find(|c| c.id == id) {
        f(c);
    }
}

/// Feed the page's cards to `vm` before a run.
pub fn set_cards(vm: &lina::Vm, cards: Vec<Card>) {
    let cards = cards.into_iter().map(named).collect();
    *vm.fixture::<PageIo>().cards.borrow_mut() = cards;
}

/// Has the program read its page (`page::cards`, `card`, `prop`)? A game
/// session's host then feeds the cards each time they change.
// r[impl page.mod.session]
pub fn wanted(vm: &lina::Vm) -> bool {
    vm.fixture::<PageIo>().wanted.get()
}

/// Feed this viewer's local values to `vm` before a run.
// r[impl ui.face.local.store]
pub fn set_locals(vm: &lina::Vm, locals: crate::facelocal::Locals) {
    *vm.fixture::<PageIo>().locals.borrow_mut() = locals;
}

/// The local writes the run recorded, in order, and clear them.
pub fn take_local(vm: &lina::Vm) -> Vec<crate::facelocal::LocalWrite> {
    std::mem::take(&mut *vm.fixture::<PageIo>().local_ops.borrow_mut())
}

/// The op-table ops the run recorded, in order, and clear them. An
/// inserted card's id is provisional (`new:1`, `new:2`, …): the host
/// replaces it in later ops with the id its `insert` answered.
pub fn take_ops(vm: &lina::Vm) -> Vec<serde_json::Value> {
    std::mem::take(&mut *vm.fixture::<PageIo>().ops.borrow_mut())
}

/// `page::cards()`, every card on the page, in document order.
#[native]
#[effects(doc)]
fn cards<'gc>(ctx: Ctx<'gc>) -> Vec<Card> {
    io(ctx).wanted.set(true);
    io(ctx).cards.borrow().clone()
}

/// `page::card(id)`, the card with that id or name, or `null`.
#[native]
#[effects(doc)]
fn card<'gc>(ctx: Ctx<'gc>, id: &str) -> Option<Card> {
    io(ctx).wanted.set(true);
    let cards = io(ctx).cards.borrow();
    cards
        .iter()
        .find(|c| c.id == id)
        .or_else(|| cards.iter().find(|c| !c.name.is_empty() && c.name == id))
        .cloned()
}

/// `page::insert(kind, text, x?, y?)`, a new card; returns its id. With
/// no position it lands below the lowest card, as the `insert` op does.
/// The position is in sheet units, y down (`10.0sheet→`, `40.0sheet↓`).
// r[impl page.sheet-units]
#[native]
#[effects(doc)]
fn insert<'gc>(ctx: Ctx<'gc>, kind: &str, text: &str, x: Option<SheetRight>, y: Option<SheetDown>) -> String {
    let (x, y) = (x.map(|v| v.0), y.map(|v| v.0));
    let n = io(ctx).next.get() + 1;
    io(ctx).next.set(n);
    let id = format!("new:{n}");
    let mut op = serde_json::json!({"op": "insert", "kind": kind, "text": text, "id": id});
    if let Some(x) = x {
        op["x"] = x.into();
    }
    if let Some(y) = y {
        op["y"] = y.into();
    }
    record(ctx, op);
    let low = io(ctx).cards.borrow().iter().map(|c| c.y + c.h).fold(0.0, f64::max);
    io(ctx).cards.borrow_mut().push(Card {
        id: id.clone(),
        name: card_name(text),
        kind: kind.into(),
        text: text.into(),
        x: x.unwrap_or(0.0),
        y: y.unwrap_or(low + 16.0),
        w: 0.0,
        h: 0.0,
        props: Default::default(),
    });
    id
}

/// `page::write(id, text)`, replace the card's whole text.
#[native]
#[effects(doc)]
fn write<'gc>(ctx: Ctx<'gc>, id: &str, text: &str) {
    let id = resolve(ctx, id);
    let id = id.as_str();
    record(ctx, serde_json::json!({"op": "write", "card": id, "text": text}));
    with_card(ctx, id, |c| {
        c.text = text.into();
        if !c.props.contains_key("name") {
            c.name = card_name(text);
        }
    });
}

/// `page::splice(id, at, del, text)`, replace `del` chars at char `at`.
#[native]
#[effects(doc)]
fn splice<'gc>(ctx: Ctx<'gc>, id: &str, at: i64, del: i64, text: &str) {
    let id = resolve(ctx, id);
    let id = id.as_str();
    record(
        ctx,
        serde_json::json!({"op": "splice", "card": id, "pos": at, "del": del, "text": text}),
    );
    with_card(ctx, id, |c| {
        let chars: Vec<char> = c.text.chars().collect();
        let a = (at.max(0) as usize).min(chars.len());
        let b = (a + del.max(0) as usize).min(chars.len());
        c.text = chars[..a].iter().chain(text.chars().collect::<Vec<_>>().iter()).chain(chars[b..].iter()).collect();
    });
}

/// `page::move(id, x, y)`, place the card's top-left corner, in sheet
/// units, y down.
// r[impl page.sheet-units]
#[native]
#[effects(doc)]
fn move_to<'gc>(ctx: Ctx<'gc>, id: &str, x: SheetRight, y: SheetDown) {
    let (x, y) = (x.0, y.0);
    let id = resolve(ctx, id);
    let id = id.as_str();
    record(ctx, serde_json::json!({"op": "move", "card": id, "x": x, "y": y}));
    with_card(ctx, id, |c| {
        c.x = x;
        c.y = y;
    });
}

/// `page::rekind(id, kind)`, change the card's kind.
#[native]
#[effects(doc)]
fn rekind<'gc>(ctx: Ctx<'gc>, id: &str, kind: &str) {
    let id = resolve(ctx, id);
    let id = id.as_str();
    record(ctx, serde_json::json!({"op": "rekind", "card": id, "kind": kind}));
    with_card(ctx, id, |c| c.kind = kind.into());
}

/// `page::delete(id)`, remove the card.
#[native]
#[effects(doc)]
fn delete<'gc>(ctx: Ctx<'gc>, id: &str) {
    let id = resolve(ctx, id);
    let id = id.as_str();
    record(ctx, serde_json::json!({"op": "delete", "card": id}));
    io(ctx).cards.borrow_mut().retain(|c| c.id != id);
}

/// `page::prop(id, key)`, one of the card's properties, or `null`.
// r[impl page.card.props]
#[native]
#[effects(doc)]
fn prop<'gc>(ctx: Ctx<'gc>, id: &str, key: &str) -> Option<String> {
    io(ctx).wanted.set(true);
    io(ctx).cards.borrow().iter().find(|c| c.id == id || (!c.name.is_empty() && c.name == id)).and_then(|c| c.props.get(key).cloned())
}

/// `page::set_prop(id, key, value)`, set one of the card's properties.
#[native]
#[effects(doc)]
fn set_prop<'gc>(ctx: Ctx<'gc>, id: &str, key: &str, value: &str) {
    let id = resolve(ctx, id);
    let id = id.as_str();
    record(ctx, serde_json::json!({"op": "prop", "card": id, "key": key, "value": value}));
    with_card(ctx, id, |c| {
        c.props.insert(key.into(), value.into());
    });
}

/// `page::local(id, key)`, this viewer's own value for the card, or
/// `null`. Local values are not in the page: the host feeds the
/// viewer's store before the run.
// r[impl ui.face.local.store]
#[native]
#[effects(doc)]
fn local_get<'gc>(ctx: Ctx<'gc>, id: &str, key: &str) -> Option<String> {
    let id = resolve(ctx, id);
    let locals = io(ctx).locals.borrow();
    locals.get(&id).and_then(|vals| vals.get(key).cloned())
}

/// `page::set_local(id, key, value)`, set this viewer's own value for
/// the card. The write is kept apart from the page ops, so it never
/// reaches the page or another viewer.
// r[impl ui.face.local.zero-writes]
#[native]
#[effects(doc)]
fn local_set<'gc>(ctx: Ctx<'gc>, id: &str, key: &str, value: &str) {
    let id = resolve(ctx, id);
    let write = crate::facelocal::LocalWrite {
        card: id.clone(),
        key: key.into(),
        value: value.into(),
    };
    io(ctx).local_ops.borrow_mut().push(write);
    let mut locals = io(ctx).locals.borrow_mut();
    let vals = locals.entry(id).or_default();
    vals.insert(key.into(), value.into());
}

/// `page::goto(page)`, open another page once the run ends.
#[native]
#[effects(doc)]
fn goto<'gc>(ctx: Ctx<'gc>, page: &str) {
    record(ctx, serde_json::json!({"op": "goto", "page": page}));
}

/// `page::vault(page, text)`, file `text` as a prose card on a new
/// private page of the reader's own once the run ends. The host takes
/// only a new page under `archive/`, and only one per run; it never
/// writes over a page that exists.
// r[impl feed.archive.vault]
#[native]
#[effects(doc)]
fn vault<'gc>(ctx: Ctx<'gc>, page: &str, text: &str) {
    record(
        ctx,
        serde_json::json!({"op": "vault", "page": page, "text": text}),
    );
}

/// `pass()`, send the message in flight on along the path once this
/// handler returns. Outside a handler it does nothing.
// r[impl page.on.pass]
#[native]
fn pass<'gc>(ctx: Ctx<'gc>) {
    io(ctx).passed.set(true);
}

/// `card::lines(id)`, the text of the card with that id or name split
/// into lines (no trailing empty line), or `[]` when there is no such
/// card yet. A game session's host feeds the page's cards from the
/// first read on, so the first frame may see `[]`.
// r[impl page.card.lines]
#[native]
#[effects(doc)]
fn card_lines<'gc>(ctx: Ctx<'gc>, id: &str) -> Vec<String> {
    io(ctx).wanted.set(true);
    let id = resolve(ctx, id);
    let cards = io(ctx).cards.borrow();
    let Some(c) = cards.iter().find(|c| c.id == id) else { return Vec::new() };
    c.text.lines().map(str::to_string).collect()
}

/// `card::append(id, line)`, add `line` as a new last line of the card
/// with that id or name. The op names no position: the host appends at
/// the end of the card's live CRDT text, so lines two readers append at
/// once both land, in the document's merge order. The run's own
/// snapshot sees the line at once.
// r[impl page.card.append]
#[native]
#[effects(doc)]
fn card_append<'gc>(ctx: Ctx<'gc>, id: &str, line: &str) {
    let id = resolve(ctx, id);
    let line = line.replace('\n', " ");
    let mut lead = String::new();
    with_card(ctx, &id, |c| {
        if !c.text.is_empty() && !c.text.ends_with('\n') {
            lead.push('\n');
        }
        c.text.push_str(&lead);
        c.text.push_str(&line);
        c.text.push('\n');
    });
    record(ctx, serde_json::json!({"op": "splice", "card": id, "del": 0, "text": format!("{lead}{line}\n")}));
}

/// Install `page` (and the bare `pass`). Part of every runtime's library.
pub fn install<'gc>(api: &mut Api<'_, 'gc>) {
    api.add_named("pass", pass);
    let mut m = api.module("page");
    m.add_adt::<Card>();
    m.add_adt::<PageEv>();
    m.add(cards);
    m.add(card);
    m.add(insert);
    m.add(write);
    m.add(splice);
    m.add_named("move", move_to);
    m.add(rekind);
    m.add(delete);
    m.add(goto);
    m.add(vault);
    m.add(prop);
    m.add(set_prop);
    m.add_named("local", local_get);
    m.add_named("set_local", local_set);
    let mut c = api.module("card");
    c.add_named("lines", card_lines);
    c.add_named("append", card_append);
}

// ── the message path ───────────────────────────────────────────────────

/// A message to dispatch: its name, the target card's id (empty for a
/// page message), and its event.
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct Msg {
    pub name: String,
    #[serde(default)]
    pub target: String,
    #[serde(default)]
    pub ev: Option<PageEv>,
}

/// What [`dispatch`] did: the handler that ended the walk (`""` when none
/// did), its region (`""` for the page's own code, else the kit's name),
/// the handlers that passed, the ops to apply, and a fault.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Dispatched {
    pub handled: String,
    /// The 1-based line of the handler that ended the walk (or faulted)
    /// in the spliced source; 0 when none ran.
    pub line: usize,
    pub region: String,
    pub passed: Vec<String>,
    pub ops: Vec<serde_json::Value>,
    /// This viewer's local writes (`page::set_local`). The host keeps
    /// them in the viewer's store. They are never page ops.
    pub local: Vec<crate::facelocal::LocalWrite>,
    pub fault: Option<String>,
}

/// A host call's return value, whatever a handler gives back.
struct Ignored;
impl<'gc> LinaType<'gc> for Ignored {
    fn lina_ty(_: &Registry) -> Option<Ty> {
        None
    }
    fn from_value(_ctx: Ctx<'gc>, _v: Val<'gc>) -> Result<Self, TypeError> {
        Ok(Ignored)
    }
    fn into_value(self, _ctx: Ctx<'gc>) -> Val<'gc> {
        Val::Null
    }
}

/// The handlers for message `name`, in path order: the page's own code
/// first (level 3), then each included kit in include order (level 4).
/// A kit's region is its `//# page: NAME` splice mark. The host command
/// table (level 5) is the caller's: an empty walk falls through to it.
// r[impl page.on.path]
pub fn handlers_for(manifest: &crate::manifest::Manifest, name: &str, target: &str) -> Vec<(String, String)> {
    handlers_for_kind(manifest, name, target, "")
}

/// [`handlers_for`] with the target's kind: a kit region that defines the
/// kind (`@kind`) answers before the page (level 2).
pub fn handlers_for_kind(manifest: &crate::manifest::Manifest, name: &str, target: &str, kind: &str) -> Vec<(String, String)> {
    handler_marks(manifest, name, target, kind).into_iter().map(|m| (m.name.clone(), m.region.clone())).collect()
}

/// The handler marks for a message, in path order (see [`handlers_for`]).
fn handler_marks<'a>(manifest: &'a crate::manifest::Manifest, name: &str, target: &str, kind: &str) -> Vec<&'a crate::manifest::Mark> {
    let mut mine = Vec::new();
    let mut by_kind = Vec::new();
    let mut own = Vec::new();
    let mut kits = Vec::new();
    let target_region = script_region(target);
    let kind_regions: Vec<String> = page_kinds(manifest)
        .into_iter()
        .filter(|k| !kind.is_empty() && k.kind == kind && !k.region.is_empty())
        .map(|k| k.region)
        .collect();
    // `command:FN` runs the page's `@command fn FN` (a page command, H8).
    if let Some(f) = name.strip_prefix("command:") {
        return manifest
            .marks
            .iter()
            .filter(|m| m.name == f && m.marks.iter().any(|k| k == "command"))
            .collect();
    }
    for m in &manifest.marks {
        // A method is not on the path (it has no card to answer for).
        if m.message() == Some(name) && !m.name.contains("::") {
            if m.region.is_empty() {
                own.push(m);
            } else if m.region == target_region {
                // level 1: the target card's own script
                mine.push(m);
            } else if kind_regions.contains(&m.region) {
                // level 2: the kit that defines the target's kind
                by_kind.push(m);
            } else if !m.region.starts_with(SCRIPT_REGION) {
                // another card's script is never on this card's path
                kits.push(m);
            }
        }
    }
    mine.extend(by_kind);
    mine.extend(own);
    mine.extend(kits);
    mine
}

/// A kind a page or kit defines (H10): `@kind fn pedal(me: page::Card)`
/// draws a `pedal` card's face; `@kind(pedal, clicks)` names the kind
/// and asks for clicks to be messages in every lens.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PageKind {
    pub kind: String,
    pub face: String,
    pub region: String,
    pub clicks: bool,
    /// What the face fn returns: `"prims"` (the default — walked as a
    /// picture) or `"tree"` (an `IRenderTree@1` node, serialized as
    /// JSON). The `face:tree` mark argument asks for the tree.
    pub mode: String,
}

/// The kinds the program defines, in source order (H10).
// r[impl page.kind.defined]
pub fn page_kinds(manifest: &crate::manifest::Manifest) -> Vec<PageKind> {
    manifest
        .marks
        .iter()
        .filter_map(|m| {
            let i = m.marks.iter().position(|k| k == "kind")?;
            let args = m.args.get(i).cloned().unwrap_or_default();
            Some(PageKind {
                kind: args.first().cloned().unwrap_or_else(|| m.name.clone()),
                face: m.name.clone(),
                region: m.region.clone(),
                clicks: args.iter().skip(1).any(|a| a == "clicks"),
                mode: if args.iter().skip(1).any(|a| a == "face:tree") {
                    "tree".to_string()
                } else {
                    "prims".to_string()
                },
            })
        })
        .collect()
}

/// A host call's return value, read as an [`Inspect`] tree.
struct Inspected(lina::vm::Inspect);
impl<'gc> LinaType<'gc> for Inspected {
    fn lina_ty(_: &Registry) -> Option<Ty> {
        None
    }
    fn from_value(ctx: Ctx<'gc>, v: Val<'gc>) -> Result<Self, TypeError> {
        Ok(Inspected(ctx.inspect(v)))
    }
    fn into_value(self, _ctx: Ctx<'gc>) -> Val<'gc> {
        Val::Null
    }
}

/// What [`faces`] answers: the kinds the program defines, each card's
/// face as live prims (JSON, the live pass's spec shape), and a fault.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Faces {
    pub kinds: Vec<PageKind>,
    pub faces: std::collections::BTreeMap<String, serde_json::Value>,
    /// `face:tree` kinds: the face fn's value as `IRenderTree@1` JSON —
    /// the host's `RenderTree.svelte` interprets it, no prim walk.
    pub trees: std::collections::BTreeMap<String, serde_json::Value>,
    pub fault: Option<String>,
}

/// An `IRenderTree@1` tree as JSON for the host's `RenderTree`: a page
/// `face:tree` fn answers `std::parse::Value` nodes, and each `Value::*`
/// instance unwraps to the plain JSON it holds (`Object` → dict,
/// `Array` → list, `String`/`Number`/`Bool` → scalar, `Null` → null).
/// Any other value keeps its `inspect_json` shape, so a tree mixing
/// `Value` nodes and plain containers still crosses whole.
// r[impl page.kind.rendertree]
fn tree_json(v: &lina::vm::Inspect) -> serde_json::Value {
    use lina::vm::Inspect;
    match v {
        Inspect::Instance {
            type_name, fields, ..
        } if type_name.starts_with("Value::") => fields
            .first()
            .map(|(_, p)| tree_json(p))
            .unwrap_or(serde_json::Value::Null),
        Inspect::Dict(entries) => serde_json::Value::Object(
            entries
                .iter()
                .map(|(k, v)| (k.clone(), tree_json(v)))
                .collect(),
        ),
        Inspect::Array(xs) => serde_json::Value::Array(xs.iter().map(tree_json).collect()),
        _ => crate::inspect_json(v),
    }
}

impl crate::manifest::Widget {
    fn owns(&self, card: &Card) -> bool {
        if let Some(kind) = &self.kind { return card.kind == *kind }
        let Some(name) = &self.binding else { return false };
        card.kind == "code" && crate::let_rhs(&card.text, name).is_some()
    }

    // Only solved identifiers enter source. Event data and state travel as VM arguments.
    fn adapter(&self, index: usize) -> String {
        let ty = &self.model;
        let initial = self.binding.clone().unwrap_or_else(|| if self.from_text {
            format!("{ty}::from_text(me.text)")
        } else { format!("{ty} {{ }}") });
        let key = self.binding.as_ref().unwrap_or(ty);
        if self.canvas {
            // A diagram drag already updates the binding. The controls share it.
            return format!(r#"
fn __widget{index}(_me: page::Card, _ev: page::PageEv, _update: bool) -> ui::View<{ty}> {{
    {initial}.view()
}}
fn __edit{index}(ev: page::PageEv) -> {ty} {{
    ui::apply({initial}.view(), {initial}, ev.key, ev.value)
}}
"#);
        }
        if self.local {
            return crate::facelocal::adapter(index, ty, &initial, key, self.from_text, self.writes);
        }
        // r[impl ui.face.local.compat]
        // A model with pending vault writes hands them over once, then
        // saves itself without them (`page_writes`).
        let apply = if self.writes {
            "{
            let drained = ui::apply(tree, model, ev.key, ev.value).page_writes();
            for w in drained.0 { page::vault(w.0, w.1) }
            drained.1
        }"
        } else {
            "ui::apply(tree, model, ev.key, ev.value)"
        };
        // A fence body can change independently of its saved controls.
        let (read, write) = if self.from_text {
            (format!(r#"let stored: (str, {ty}) = std::json::decode(raw) absolve |_| (me.text, {initial});
    let model = if stored.0 == me.text {{ stored.1 }} else {{ {initial} }};"#), "(me.text, next)")
        } else {
            (format!("let model: {ty} = std::json::decode(raw) absolve |_| {initial};"), "next")
        };
        format!(r#"
fn __widget{index}(me: page::Card, ev: page::PageEv, update: bool) -> ui::View<{ty}> {{
    let raw = page::prop(me.id, "ui.{key}") ?? "";
    {read}
    let tree = model.view();
    if update {{
        let next = {apply};
        let saved = std::json::encode({write}) absolve |_| raw;
        if saved != raw {{ page::set_prop(me.id, "ui.{key}", saved) }}
    }}
    tree
}}
"#)
    }
}

fn widget_source(source: &str, manifest: &crate::manifest::Manifest) -> String {
    let mut src = source.to_owned();
    if !manifest.widgets.is_empty() {
        src.push_str("\n//# page: \n");
        for (i, w) in manifest.widgets.iter().enumerate() {
            src.push_str(&w.adapter(i));
        }
    }
    src
}

fn is_safe_data_attr(key: &str) -> bool {
    key.starts_with("data-")
        && key.len() > 5
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

// r[impl ui.face.scoped-css]
// r[impl ui.face.svg-delegation]
// r[impl ui.face.props-attrs]
fn widget_tree(mut view: serde_json::Value, path: &str) -> serde_json::Value {
    let mut node = view["props"].take();
    if !node.is_object() { return serde_json::Value::Null }
    if let Some(obj) = node.as_object_mut() {
        if let Some(attrs) = obj.get_mut("attrs") {
            match attrs.as_object() {
                Some(map) => {
                    let mut clean = serde_json::Map::new();
                    for (k, v) in map {
                        if is_safe_data_attr(k) {
                            if let Some(s) = v.as_str() {
                                clean.insert(k.clone(), serde_json::Value::String(s.to_string()));
                            }
                        }
                    }
                    if clean.is_empty() {
                        obj.remove("attrs");
                    } else {
                        *attrs = serde_json::Value::Object(clean);
                    }
                }
                None => {
                    obj.remove("attrs");
                }
            }
        }
    }
    let kids: Vec<_> = view["kids"].as_array().into_iter().flatten().enumerate()
        .map(|(i, child)| widget_tree(child.clone(), &format!("{path}/{i}"))).collect();
    node["kids"] = kids.into();
    node["action"] = path.into();
    node["field"] = path.into();
    match node["el"].as_str() {
        Some("toggle") => node["value"] = (node["value"] == "true").into(),
        Some("slider" | "number") => {
            node["type"] = if node["el"] == "slider" { "range" } else { "number" }.into();
            node["step"] = "any".into();
            node["el"] = "input".into();
        }
        _ => {}
    }
    node
}

/// Draw every card whose kind the program defines (H10): compile, run
/// the top level once, call each kind's face fn with the card, and walk
/// the value it returns as a picture (structs or dicts with a `kind`, the
/// shape the live pass draws). A face that faults leaves the card on the
/// default face and names the fault.
// r[impl page.kind.defined]
pub fn faces(source: &str, cards: Vec<Card>) -> Faces {
    faces_local(source, cards, &crate::facelocal::Locals::new())
}

/// [`faces`] for one viewer: a face model that splits local state draws
/// with this viewer's `locals`. Its node and the card's tree carry
/// `local: true`.
// r[impl ui.face.local.split]
pub fn faces_local(source: &str, cards: Vec<Card>, locals: &crate::facelocal::Locals) -> Faces {
    let mut out = Faces::default();
    let manifest = match crate::manifest::manifest(source) {
        Ok(m) => m,
        Err(e) => {
            out.fault = Some(e);
            return out;
        }
    };
    out.kinds = page_kinds(&manifest);
    if manifest.widgets.is_empty() && !cards.iter().any(|c| out.kinds.iter().any(|k| k.kind == c.kind)) {
        return out;
    }
    let mut vm = match crate::compile_page_for_dispatch(&widget_source(source, &manifest)) {
        Ok(vm) => vm,
        Err(e) => {
            out.fault = Some(e);
            return out;
        }
    };
    let cards: Vec<Card> = cards.into_iter().map(named).collect();
    set_cards(&vm, cards.clone());
    set_locals(&vm, locals.clone());
    if let Some(e) = crate::run_top_level_for_checks(&mut vm) {
        out.fault = Some(crate::headline(&e));
        return out;
    }
    for c in &cards {
        let mut views = Vec::new();
        let mut local = false;
        for (i, w) in manifest.widgets.iter().enumerate().filter(|(_, w)| w.owns(c)) {
            let Some(f) = vm.root().function(&format!("__widget{i}")).cloned() else { continue };
            vm.set_op_budget(crate::CHECK_OP_BUDGET);
            match vm.call_function::<Inspected, ()>(&f, (c.clone(), PageEv::default(), false), |_| ()) {
                Ok((Inspected(v), ())) => {
                    let mut node = widget_tree(crate::inspect_json(&v), &format!("ui:{i}"));
                    if let Some(kind) = &w.kind {
                        let existing = node["cls"].as_str().unwrap_or("").trim();
                        node["cls"] = if existing.is_empty() {
                            kind.clone().into()
                        } else if existing.split_whitespace().any(|tok| tok == kind) {
                            existing.into()
                        } else {
                            format!("{kind} {existing}").into()
                        };
                    }
                    if w.local {
                        node["local"] = true.into();
                        local = true;
                    }
                    views.push(node);
                }
                Err(e) => out.fault = Some(crate::headline(&format!("{e:?}"))),
            }
            take_ops(&vm);
        }
        if !views.is_empty() {
            let mut tree = serde_json::json!({"el":"vstack", "kids":views, "widget":true});
            if local {
                tree["local"] = true.into();
            }
            out.trees.insert(c.id.clone(), tree);
            continue;
        }
        let Some(k) = out.kinds.iter().find(|k| k.kind == c.kind) else { continue };
        let qualified = format!("{}::{}", k.region, k.face);
        let f = if k.region.is_empty() { None } else { vm.root().functions.get(&qualified).cloned() };
        let Some(f) = f.or_else(|| vm.root().function(&k.face).cloned()) else { continue };
        vm.set_op_budget(crate::CHECK_OP_BUDGET);
        match vm.call_function::<Inspected, ()>(&f, (c.clone(),), |_| ()) {
            Ok((Inspected(v), ())) => {
                if k.mode == "tree" {
                    // `face:tree`: the face fn's return IS the
                    // `IRenderTree@1` node — serialize it, no walk.
                    out.trees.insert(c.id.clone(), tree_json(&v));
                } else {
                    let mut prims = Vec::new();
                    crate::walk_image(&v, 0.0, 0.0, &mut prims);
                    out.faces.insert(c.id.clone(), crate::live_prims_json(&prims));
                }
            }
            Err(e) => {
                out.fault.get_or_insert_with(|| crate::headline(&format!("{e:?}")));
            }
        }
        take_ops(&vm);
    }
    out
}

/// The region prefix of a card's own script (HC2): card `ID`'s script
/// is spliced under `//# page: card-ID`.
pub const SCRIPT_REGION: &str = "card-";

/// `source` with each card's script appended in its own region, the
/// order the web's assembler uses (`app/compile.ts`): after everything
/// else, one region per card with a script, in card order.
pub fn with_card_scripts(source: &str, scripts: &[(&str, &str)]) -> String {
    let mut out = source.to_string();
    for (id, script) in scripts {
        if script.trim().is_empty() {
            continue;
        }
        out.push_str(&format!("\n\n//# page: {}\n{}\n", script_region(id), script));
    }
    out
}

/// The region that holds card `id`'s script.
// r[impl page.card.script]
pub fn script_region(id: &str) -> String {
    format!("{SCRIPT_REGION}{id}")
}

/// Dispatch `msg` over the spliced `source` with the page's `cards`:
/// compile, run the top level once, then call each handler on the path
/// until one returns without `pass()`. The ops of every handler that ran
/// come back in order. A handler with no state between calls: what it
/// keeps, it writes to the page.
// r[impl page.on.run]
pub fn dispatch(source: &str, cards: Vec<Card>, msg: &Msg) -> Dispatched {
    dispatch_local(source, cards, msg, &crate::facelocal::Locals::new())
}

/// [`dispatch`] for one viewer: the run reads this viewer's `locals`,
/// and the local writes it makes come back in `local`, apart from
/// `ops`.
// r[impl ui.face.local.zero-writes]
pub fn dispatch_local(
    source: &str,
    cards: Vec<Card>,
    msg: &Msg,
    locals: &crate::facelocal::Locals,
) -> Dispatched {
    let mut out = Dispatched::default();
    let manifest = match crate::manifest::manifest(source) {
        Ok(m) => m,
        Err(e) => {
            out.fault = Some(e);
            return out;
        }
    };
    let kind = cards.iter().find(|c| c.id == msg.target).map(|c| c.kind.clone()).unwrap_or_default();
    let path: Vec<(String, String, usize)> = handler_marks(&manifest, &msg.name, &msg.target, &kind)
        .into_iter()
        .map(|m| (m.name.clone(), m.region.clone(), m.line))
        .collect();
    let ev = msg.ev.clone().unwrap_or_else(|| PageEv { kind: msg.name.clone(), ..PageEv::default() });
    let action = if msg.name == "input" { &ev.key } else { &msg.name };
    let widget = action.strip_prefix("ui:").and_then(|s| {
        let (index, path) = s.split_once('/').unwrap_or((s, ""));
        let i = index.parse::<usize>().ok()?;
        let w = manifest.widgets.get(i)?;
        let card = cards.iter().find(|c| c.id == msg.target && w.owns(c))?;
        Some((i, path.to_owned(), card.clone()))
    });
    if path.is_empty() && widget.is_none() {
        return out;
    }
    let mut vm = match crate::compile_page_for_dispatch(&widget_source(source, &manifest)) {
        Ok(vm) => vm,
        Err(e) => {
            out.fault = Some(e);
            return out;
        }
    };
    let target = cards.iter().find(|c| c.id == msg.target).cloned().map(named);
    set_cards(&vm, cards);
    set_locals(&vm, locals.clone());
    if let Some(e) = crate::run_top_level_for_checks(&mut vm) {
        out.fault = Some(crate::headline(&e));
        return out;
    }
    // The top level's own writes are not the message's: drop them.
    take_ops(&vm);
    take_local(&vm);
    if let Some((i, key, card)) = widget {
        let w = &manifest.widgets[i];
        if w.canvas {
            let binding = w.binding.as_deref().unwrap_or_default();
            let name = format!("__edit{i}");
            if let Some(f) = vm.root().function(&name).cloned() {
                vm.set_op_budget(crate::CHECK_OP_BUDGET);
                let units = crate::field_units(&mut vm, binding);
                let result = vm.call_function::<Inspected, ()>(&f, (PageEv { key, ..ev },), |_| ())
                    .map_err(|e| crate::headline(&format!("{e:?}")))
                    .and_then(|(Inspected(v), ())| {
                        let (span, literal) = crate::let_rhs(source, binding).ok_or("missing binding")?;
                        crate::respond_out(binding, &source[span.0..span.1], span, literal, false, &v, &units)
                    });
                match result {
                    Ok(next) => if let Some(((a, b), _)) = crate::let_rhs(&card.text, binding) {
                        out.ops.push(serde_json::json!({"op":"splice", "card":card.id,
                            "pos":card.text[..a].encode_utf16().count(),
                            "del":card.text[a..b].encode_utf16().count(), "text":next.text}));
                    },
                    Err(e) => out.fault = Some(e),
                }
                out.handled = name;
            }
            return out;
        }
        let name = format!("__widget{i}");
        if let Some(f) = vm.root().function(&name).cloned() {
            vm.set_op_budget(crate::CHECK_OP_BUDGET);
            if let Err(e) = vm.call_function::<Ignored, ()>(&f, (card, PageEv { key, ..ev }, true), |_| ()) {
                out.fault = Some(crate::headline(&format!("{e:?}")));
            }
            out.handled = name;
            out.ops = take_ops(&vm);
            out.local = take_local(&vm);
        }
        return out;
    }
    for (fname, region, line) in path {
        // Since C2 a kit's item is `region::name` (the bare key is the
        // page's own); fall back to the bare name for an older program.
        let qualified = format!("{region}::{fname}");
        let f = if region.is_empty() { None } else { vm.root().functions.get(&qualified).cloned() };
        let Some(f) = f.or_else(|| vm.root().function(&fname).cloned()) else { continue };
        vm.fixture::<PageIo>().passed.set(false);
        vm.set_op_budget(crate::CHECK_OP_BUDGET);
        let arity = f.header.parameters.len();
        let me = target.clone().unwrap_or_default();
        let ran = match arity {
            0 => vm.call_function::<Ignored, ()>(&f, (), |_| ()).map(|_| ()),
            // `command(id)`: the one message whose argument is the command
            // id, not a card (HyperCard's `doMenu`; H8)
            // r[impl app.cmd.message]
            1 if msg.name == "command" => vm.call_function::<Ignored, ()>(&f, (ev.key.clone(),), |_| ()).map(|_| ()),
            1 => vm.call_function::<Ignored, ()>(&f, (me,), |_| ()).map(|_| ()),
            _ => vm.call_function::<Ignored, ()>(&f, (me, ev.clone()), |_| ()).map(|_| ()),
        };
        out.ops.extend(take_ops(&vm));
        out.local.extend(take_local(&vm));
        if let Err(e) = ran {
            out.fault = Some(crate::headline(&format!("{e:?}")));
            out.handled = fname;
            out.line = line;
            out.region = region;
            return out;
        }
        if vm.fixture::<PageIo>().passed.get() {
            out.passed.push(fname);
            continue;
        }
        out.handled = fname;
        out.line = line;
        out.region = region;
        return out;
    }
    out
}

/// Run the spliced `source`'s top level once over the page's `cards` and
/// hand back the ops it made. The host's "run the page" path; a `page::`
/// write in a code card lands here, not in the live pass.
// r[impl page.mod.ops]
pub fn run(source: &str, cards: Vec<Card>) -> Dispatched {
    let mut out = Dispatched::default();
    let mut vm = match crate::compile_page_for_dispatch(source) {
        Ok(vm) => vm,
        Err(e) => {
            out.fault = Some(e);
            return out;
        }
    };
    set_cards(&vm, cards);
    if let Some(e) = crate::run_top_level_for_checks(&mut vm) {
        out.fault = Some(crate::headline(&e));
    }
    out.ops = take_ops(&vm);
    out
}

#[cfg(test)]
mod card_tests {
    use super::Card;
    use crate::game::{Game, Input};

    // r[verify page.card.lines] r[verify page.card.append]
    #[test]
    fn card_append_records_an_end_splice_and_lines_see_it() {
        let src = r##"
use game;
let f = 0;
while !game::quitting() {
    if f == 1 { card::append("island", "op|1|me|0|set|1|2|3|7"); }
    let ls = card::lines("island");
    game::text(0.0px, 0.0px, f"{ls.len()} {ls[ls.len() - 1]}", 12.0px, "#000000");
    f += 1;
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        g.set_page_cards(vec![Card { id: "c1".into(), kind: "text".into(), text: "island\nseed 7\n--".into(), ..Default::default() }]);
        let row = |g: &mut Game| {
            let p = g.feed_and_frame(Input::default(), vec![]).unwrap();
            let crate::DrawPrim::Text { text, .. } = &p[0] else { panic!() };
            text.clone()
        };
        assert_eq!(row(&mut g), "3 --");
        assert!(g.page_wanted(), "reading a card asks the host to feed them");
        assert_eq!(row(&mut g), "4 op|1|me|0|set|1|2|3|7");
        let ops = g.take_page_ops();
        assert_eq!(ops, vec![serde_json::json!({"op": "splice", "card": "c1", "del": 0, "text": "\nop|1|me|0|set|1|2|3|7\n"})]);
        assert!(ops[0].get("pos").is_none(), "no position: the host appends at the live end");
    }

    // r[verify ui.face.scoped-css]
    // r[verify ui.face.svg-delegation]
    // r[verify ui.face.props-attrs]
    #[test]
    fn widget_tree_projects_style_svg_placeholder_theme_and_sanitized_data_attrs() {
        let raw = serde_json::json!({
            "props": {
                "el": "vstack",
                "cls": "demo-shell",
                "theme": "dark",
                "attrs": {
                    "data-mode": "shaped",
                    "data-desk": "demo",
                    "onclick": "alert(1)",
                    "href": "javascript:void(0)"
                }
            },
            "kids": [
                {
                    "props": { "el": "style", "text": ".demo-shell { color: red; }" },
                    "kids": []
                },
                {
                    "props": {
                        "el": "svg",
                        "html": "<svg><g data-action=\"node:1\"/></svg>",
                        "cls": "demo-stage",
                        "aria": "Demo SVG"
                    },
                    "kids": []
                },
                {
                    "props": {
                        "el": "input",
                        "value": "",
                        "placeholder": "e.g., Q4 Review"
                    },
                    "kids": []
                }
            ]
        });
        let out = super::widget_tree(raw, "ui:0");
        assert_eq!(out["theme"], "dark");
        assert_eq!(out["attrs"]["data-mode"], "shaped");
        assert_eq!(out["attrs"]["data-desk"], "demo");
        assert!(out["attrs"].get("onclick").is_none());
        assert!(out["attrs"].get("href").is_none());
        assert_eq!(out["kids"][0]["el"], "style");
        assert_eq!(out["kids"][0]["text"], ".demo-shell { color: red; }");
        assert_eq!(out["kids"][1]["el"], "svg");
        assert_eq!(out["kids"][1]["action"], "ui:0/1");
        assert_eq!(out["kids"][1]["html"], "<svg><g data-action=\"node:1\"/></svg>");
        assert_eq!(out["kids"][1]["aria"], "Demo SVG");
        assert_eq!(out["kids"][2]["placeholder"], "e.g., Q4 Review");
    }
}
