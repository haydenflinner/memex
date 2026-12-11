//! Boxes-and-arrows for any value, no `draw` needed: every heap object is a box, every
//! reference an arrow, and a struct field declared `index`/`idx` is an arrow to the array
//! cell it names. The program's data is the whole spec -- placement is ours.
//!
//! Pointers collapse by default: a reference whose edge isn't in `open` draws as a `▸`
//! stub (with a [`DrawPrim::Expand`] click target beside it) instead of placing the
//! referent. A fat `steps` list reads as one stub until the user opens it. `open` keys
//! are root-relative paths (`w.steps[3].a`), so they survive a re-run that renumbers the
//! graph. `None` is the legacy all-open picture.
//!
//! Layout is a grid walk from the roots: an object's first unplaced referent sits to its
//! right on the same row (so a `next` chain reads as a horizontal spine), later referents
//! stack below, and an array's referents hang beneath its cells. Back edges (`prev`, cycles,
//! aliases) arrow to the box that's already placed. An instance referenced only once, from an
//! array, is drawn *inside* its cell -- `[Node { val, next: index? }]` reads as one row of
//! records with index arcs over the top, and pointer fields become in-cell stubs.
//!
//! Enum values are instances named `Enum::Variant`: the box is titled by the variant, a
//! tuple variant's payload is one row of cells (`Branch [• | 3 | •]`), and a payload-free
//! variant (`Leaf`, `Empty`) is a tag where its value sits, like `∅`, not a box of its own.

use std::collections::{HashMap, HashSet, VecDeque};

use lina::vm::{GField, HeapGraph, Inspect, Obj, Slot};

use crate::{fmt_inspect, DrawPrim, LivePrim};

const FONT: f64 = 13.0;
const SMALL: f64 = 10.0;
const CH: f64 = FONT * 0.62;
const ROW: f64 = 22.0;
const PAD: f64 = 8.0;
const DOT: f64 = 3.5;
const GAP_X: f64 = 48.0;
const GAP_Y: f64 = 30.0;

const INK: [u8; 4] = [0x1e, 0x28, 0x34, 255];
const DIM: [u8; 4] = [0x47, 0x56, 0x6b, 255];
const HEAD: [u8; 4] = [0x47, 0x56, 0x6b, 28];
const REF: [u8; 4] = [0x08, 0x30, 0x85, 255];
pub(crate) const IDX: [u8; 4] = [0xc3, 0x73, 0x0f, 255];
const PAPER: [u8; 4] = [0xfb, 0xfa, 0xf6, 255];
const BAD: [u8; 4] = [0xc8, 0x2a, 0x2a, 255];
const TAG: [u8; 4] = [0x6b, 0x3f, 0xa0, 255];

/// Widest a diagram gets before a long array or `next` chain drops its middle for a
/// `⋯ N more` -- about what fits beside a code cell on the page.
const MAX_W: f64 = 560.0;

/// Most cells one array draws, however narrow -- a longer list folds its middle
/// into the `⋯` cell. Ten keeps an indexable sample on the page without letting
/// a `steps`-style list drown the rest of the picture.
const MAX_CELLS: usize = 10;
/// Of those, how many come from the end -- the tail matters as much as the head.
const TAIL_CELLS: usize = 4;

/// A leaf longer than this is cut -- a diagram is for shape, the text view has the rest.
const LEAF_MAX: usize = 18;

#[derive(Clone, Copy, Debug)]
struct Rect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl Rect {
    fn cx(&self) -> f64 {
        self.x + self.w / 2.0
    }
    fn cy(&self) -> f64 {
        self.y + self.h / 2.0
    }
}

/// Where an arrow lands.
#[derive(Clone, Copy, Debug)]
enum Dest {
    Obj(u32),
    Cell(u32, usize),
}

#[derive(Clone, Copy)]
enum Kind {
    Ref,
    Forward,
    Backward,
    IntoCell,
    /// a reference leaving a mid-row cell: dip out the bottom rather than cross its neighbours
    Under,
}

/// An arrow's tail, in box-local coords until layout fixes the box.
struct Edge {
    from: (u32, f64, f64),
    to: Dest,
    index: bool,
    under: bool,
}

/// The pending decision behind a `Val::Dot` slot: where it points, and the
/// expand key a host toggles (`None` for `index` fields, they're values, not
/// pointers, and never collapse).
struct Ref {
    to: Dest,
    key: Option<String>,
}

/// What one array cell or field row shows.
enum Val {
    Text(String, [u8; 4]),
    Dot,
}

/// `base` + `seg`, `seg` is a field name (`base.name`) or a `["k"]`/`[i]`
/// subscript (already bracketed). The root's base is its binding name.
fn join(base: &str, seg: &str) -> String {
    if base.is_empty() {
        seg.to_string()
    } else if seg.starts_with('[') {
        format!("{base}{seg}")
    } else {
        format!("{base}.{seg}")
    }
}

fn leaf(v: &Inspect) -> String {
    let s = match v {
        Inspect::Null => "∅".to_string(),
        other => fmt_inspect(other),
    };
    if s.chars().count() > LEAF_MAX {
        format!("{}…", s.chars().take(LEAF_MAX - 1).collect::<String>())
    } else {
        s
    }
}

/// `Shape::Circle` -> `Circle`.
fn short(type_name: &str) -> &str {
    type_name.rsplit("::").next().unwrap_or(type_name)
}

/// The inline text of value-type instance `o`, `V2 { x: 1, y: 2 }` (a tuple
/// struct as `P(1, 2)`), when every field is a leaf, a unit variant or a
/// value in turn -- `None` for a value holding a reference, which keeps its
/// box so the arrow has somewhere to start.
// r[impl program.picture.value]
fn value_text(g: &HeapGraph, o: u32, depth: usize) -> Option<String> {
    let Obj::Instance {
        type_name,
        fields,
        value: true,
    } = &g.objs[o as usize]
    else {
        return None;
    };
    // r[impl program.picture.value-box]
    // an `index` field is a pointer by position: the holder needs its box for
    // the arrow to start from, just as a value holding a reference does
    if depth > 3 || fields.is_empty() || fields.iter().any(GField::is_index) {
        return None;
    }
    // a node of a recursive type (a tree's branch holding its subtrees, a
    // list's cell holding the rest) keeps its box: the shape of the structure
    // is the picture, and nested text would flatten it away
    let fam = family(type_name);
    if fields.iter().any(|f| {
        matches!(&f.slot, Slot::Ref(r) if matches!(&g.objs[*r as usize], Obj::Instance { type_name: t, .. } if family(t) == fam))
    }) {
        return None;
    }
    let mut parts = Vec::with_capacity(fields.len());
    for f in fields {
        let v = match &f.slot {
            Slot::Leaf(v) => leaf(v),
            Slot::Ref(r) => match &g.objs[*r as usize] {
                Obj::Instance {
                    type_name, fields, ..
                } if fields.is_empty() => short(type_name).to_string(),
                _ => value_text(g, *r, depth + 1)?,
            },
            Slot::Elided => "…".into(),
        };
        parts.push(if is_tuple(fields) {
            v
        } else {
            format!("{}: {v}", f.name)
        });
    }
    let name = short(type_name);
    Some(if is_tuple(fields) {
        format!("{name}({})", parts.join(", "))
    } else {
        format!("{name} {{ {} }}", parts.join(", "))
    })
}

/// The type an instance belongs to: a variant's enum (`Tree` for
/// `Tree::Branch`), else the struct's own path. Two structs of one module
/// share it too, which only costs a box.
fn family(type_name: &str) -> &str {
    type_name
        .rsplit_once("::")
        .map_or(type_name, |(head, _)| head)
}

/// A tuple variant's payload: fields named `0`, `1`, ...
fn is_tuple(fields: &[GField]) -> bool {
    !fields.is_empty()
        && fields
            .iter()
            .all(|f| f.name.bytes().all(|b| b.is_ascii_digit()))
}

fn tw(s: &str, size: f64) -> f64 {
    s.chars().count() as f64 * size * 0.62
}

/// An element's own `draw` scene, ready to sit in an array cell: `prims`
/// start at the origin and cover `w` × `h`.
#[derive(Debug, Clone, Default)]
pub struct Picture {
    pub w: f64,
    pub h: f64,
    pub prims: Vec<LivePrim>,
}

struct Ctx<'g> {
    g: &'g HeapGraph,
    /// instance id -> its own picture: a list element whose type draws
    /// itself paints that in its cell instead of a record or its text
    pictures: &'g HashMap<u32, Picture>,
    /// payload-free variants, drawn as their tag wherever they're referenced
    units: HashMap<u32, String>,
    /// value-type instance id -> its text: a struct the program never
    /// mutates has no identity to draw, so wherever a field or cell points
    /// at one it reads inline, `V2 { x: 1, y: 2 }`, like a scalar -- and
    /// two holders of one value show it twice, which is what a value is
    vals: HashMap<u32, String>,
    /// instance id -> the (array id, cell) it's drawn inside
    inlined: HashMap<u32, (u32, usize)>,
    /// each object's default target array for its `index` fields
    index_home: HashMap<u32, u32>,
    /// which of each array's cells fit the width
    views: HashMap<u32, ArrView>,
    /// `Some`: only reference edges whose path key is in the set draw the
    /// referent, the rest are `▸` stubs. `None`: the legacy all-open picture.
    open: Option<&'g HashSet<String>>,
    /// each object's first-reached root-relative path (`w.steps[3]`), the
    /// stable expand key a host toggles
    paths: HashMap<u32, String>,
}

/// An array draws `items[..head]`, one `⋯` cell standing for `hidden` elements, then the last
/// `tail` items. `hidden == 0` draws everything.
#[derive(Clone, Copy, Debug, Default)]
struct ArrView {
    head: usize,
    tail: usize,
    hidden: usize,
}

impl ArrView {
    fn shows(&self, i: usize, len: usize) -> bool {
        self.hidden == 0 || i < self.head || i + self.tail >= len
    }
}

/// How many of `widths` to keep from each end so the kept ones plus a gap fit `budget`:
/// `(head, tail)`, `head + tail == len` when nothing needs dropping. Alternates ends so the
/// start and the finish both stay in view.
fn keep_ends(
    widths: &[f64],
    max_head: usize,
    max_tail: usize,
    must_gap: bool,
    budget: f64,
    min_head: usize,
) -> (usize, usize) {
    let n = widths.len();
    if !must_gap && widths.iter().sum::<f64>() <= budget {
        return (n, 0);
    }
    let (mut h, mut t, mut used) = (0, 0, 0.0);
    loop {
        let mut grew = false;
        if h < max_head && h + t < n && (h < min_head.max(1) || used + widths[h] <= budget) {
            used += widths[h];
            h += 1;
            grew = true;
        }
        if t < max_tail && h + t < n && (t == 0 || used + widths[n - 1 - t] <= budget) {
            used += widths[n - 1 - t];
            t += 1;
            grew = true;
        }
        if !grew {
            return (h, t);
        }
    }
}

impl<'g> Ctx<'g> {
    fn new(
        g: &'g HeapGraph,
        open: Option<&'g HashSet<String>>,
        pictures: &'g HashMap<u32, Picture>,
    ) -> Self {
        let mut refs: HashMap<u32, usize> = HashMap::new();
        let mut from_cell: HashMap<u32, (u32, usize)> = HashMap::new();
        let mut bump = |s: &Slot, cell: Option<(u32, usize)>| {
            if let Slot::Ref(id) = s {
                *refs.entry(*id).or_default() += 1;
                if let Some(c) = cell {
                    from_cell.insert(*id, c);
                }
            }
        };
        for (_, s) in &g.roots {
            bump(s, None);
        }
        for (oid, o) in g.objs.iter().enumerate() {
            match o {
                Obj::Array { items, .. } => {
                    for (i, s) in items.iter().enumerate() {
                        bump(s, Some((oid as u32, i)));
                    }
                }
                Obj::Dict(es) => es.iter().for_each(|(_, s)| bump(s, None)),
                Obj::Instance { fields, .. } => fields.iter().for_each(|f| bump(&f.slot, None)),
            }
        }
        let units: HashMap<u32, String> = (0..g.objs.len() as u32)
            .filter_map(|o| match &g.objs[o as usize] {
                Obj::Instance {
                    type_name, fields, ..
                } if fields.is_empty() => Some((o, short(type_name).to_string())),
                _ => None,
            })
            .collect();
        // value-type instances whose fields are all leaves (or values in turn)
        // read as text wherever they are pointed at; a root keeps its box
        let rooted: HashSet<u32> = g
            .roots
            .iter()
            .filter_map(|(_, s)| if let Slot::Ref(r) = s { Some(*r) } else { None })
            .collect();
        let mut vals: HashMap<u32, String> = HashMap::new();
        for o in 0..g.objs.len() as u32 {
            if rooted.contains(&o) || units.contains_key(&o) || pictures.contains_key(&o) {
                continue;
            }
            if let Some(t) = value_text(g, o, 0) {
                vals.insert(o, t);
            }
        }
        let mut inlined = HashMap::new();
        for (id, cell) in from_cell {
            if units.contains_key(&id) || vals.contains_key(&id) || pictures.contains_key(&id) {
                continue;
            }
            // only instances draw as inline records, a nested array or
            // dict reached from one array cell keeps its own box/pointer
            if refs.get(&id) == Some(&1) && matches!(g.objs[id as usize], Obj::Instance { .. }) {
                inlined.insert(id, cell);
            }
        }
        // First-reached root-relative path per object, expand keys.
        let mut paths: HashMap<u32, String> = HashMap::new();
        let mut queue: VecDeque<u32> = VecDeque::new();
        for (n, s) in &g.roots {
            if let Slot::Ref(r) = s {
                if let std::collections::hash_map::Entry::Vacant(e) = paths.entry(*r) {
                    e.insert(n.clone());
                    queue.push_back(*r);
                }
            }
        }
        while let Some(o) = queue.pop_front() {
            let base = paths[&o].clone();
            let mut visit = |seg: String, s: &Slot| {
                if let Slot::Ref(r) = s {
                    if let std::collections::hash_map::Entry::Vacant(e) = paths.entry(*r) {
                        e.insert(join(&base, &seg));
                        queue.push_back(*r);
                    }
                }
            };
            match &g.objs[o as usize] {
                Obj::Array { items, .. } => items.iter().enumerate().for_each(|(i, s)| {
                    let real = if let Obj::Array { more, gap_at, .. } = &g.objs[o as usize] {
                        if *more > 0 && i >= *gap_at {
                            i + *more
                        } else {
                            i
                        }
                    } else {
                        i
                    };
                    visit(format!("[{real}]"), s)
                }),
                Obj::Dict(es) => es.iter().for_each(|(k, s)| visit(format!("[{k:?}]"), s)),
                Obj::Instance { fields, .. } => {
                    fields.iter().for_each(|f| visit(f.name.clone(), &f.slot))
                }
            }
        }
        // An instance's `index` fields point into: the array it's drawn in, else its own
        // first array-valued field, else the graph's only array of instances.
        let arrays: Vec<u32> = (0..g.objs.len() as u32)
            .filter(|&a| {
                matches!(&g.objs[a as usize], Obj::Array { items, .. }
                if items.iter().any(|s| matches!(s, Slot::Ref(r)
                    if matches!(g.objs[*r as usize], Obj::Instance { .. }))))
            })
            .collect();
        let mut index_home = HashMap::new();
        for (oid, o) in g.objs.iter().enumerate() {
            let oid = oid as u32;
            let Obj::Instance { fields, .. } = o else {
                continue;
            };
            let own = fields.iter().find_map(|f| match f.slot {
                Slot::Ref(r) if matches!(g.objs[r as usize], Obj::Array { .. }) => Some(r),
                _ => None,
            });
            let home = inlined
                .get(&oid)
                .map(|c| c.0)
                .or(own)
                .or(if arrays.len() == 1 {
                    Some(arrays[0])
                } else {
                    None
                });
            if let Some(h) = home {
                index_home.insert(oid, h);
            }
        }
        let mut ctx = Ctx {
            g,
            pictures,
            units,
            vals,
            inlined,
            index_home,
            views: HashMap::new(),
            open,
            paths,
        };
        for (oid, o) in g.objs.iter().enumerate() {
            let Obj::Array {
                items,
                more,
                gap_at,
            } = o
            else {
                continue;
            };
            let n = items.len();
            let widths: Vec<f64> = items.iter().map(|s| ctx.cell_w(s)).collect();
            let (max_h, max_t) = if *more > 0 {
                (*gap_at, n - gap_at)
            } else {
                (n, n)
            };
            let (head, tail) = keep_ends(
                &widths,
                max_h.min(MAX_CELLS - TAIL_CELLS),
                max_t.min(TAIL_CELLS),
                *more > 0 || n > MAX_CELLS,
                MAX_W - 60.0 - ROW,
                1,
            );
            let hidden = n + more - head - tail;
            ctx.views.insert(oid as u32, ArrView { head, tail, hidden });
        }
        ctx
    }

    /// The array's real length, unread middle included.
    fn array_len(&self, a: u32) -> usize {
        match &self.g.objs[a as usize] {
            Obj::Array { items, more, .. } => items.len() + more,
            _ => 0,
        }
    }

    /// `items[i]`'s position in the real array.
    fn real_index(&self, a: u32, i: usize) -> usize {
        match &self.g.objs[a as usize] {
            Obj::Array { more, gap_at, .. } if i >= *gap_at => i + more,
            _ => i,
        }
    }

    fn view(&self, a: u32) -> ArrView {
        self.views.get(&a).copied().unwrap_or_default()
    }

    /// One array cell's drawn width.
    fn cell_w(&self, s: &Slot) -> f64 {
        let w = match s {
            Slot::Ref(r) if self.pictures.contains_key(r) => self.pictures[r].w + PAD * 2.0,
            Slot::Ref(r) if self.units.contains_key(r) => tw(&self.units[r], FONT) + PAD * 2.0,
            Slot::Ref(r) if self.vals.contains_key(r) => tw(&self.vals[r], FONT) + PAD * 2.0,
            Slot::Ref(r) if self.inlined.contains_key(r) => {
                instance_box(self, &HashSet::new(), *r, *r, false, &mut Boxed::default()).0
            }
            Slot::Ref(_) => DOT * 6.0,
            Slot::Leaf(v) => tw(&leaf(v), FONT) + PAD * 2.0,
            Slot::Elided => CH + PAD * 2.0,
        };
        w.max(ROW)
    }

    /// The expand key for the `seg` edge out of `owner`, `owner`'s
    /// root-relative path plus `.seg`/`[seg]`.
    fn key(&self, owner: u32, seg: &str) -> String {
        join(self.paths.get(&owner).map_or("", String::as_str), seg)
    }

    /// Whether the `Slot::Ref` to `r` through `owner`'s `seg` edge draws its
    /// referent: everything under legacy `None`, the `open` set otherwise.
    /// Inlined and unit targets never get a box, so they're never children.
    fn open_edge(&self, owner: u32, seg: &str, r: u32) -> bool {
        self.open
            .map_or(true, |s| s.contains(&self.key(owner, seg)))
            && !self.units.contains_key(&r)
            && !self.vals.contains_key(&r)
            && !self.inlined.contains_key(&r)
            && !self.pictures.contains_key(&r)
    }

    /// A reference's shown value: a payload-free variant's tag, else a dot
    /// arrowing to it (a `▸` stub while its `owner.seg` edge stays collapsed).
    fn ref_val(&self, owner: u32, seg: &str, r: u32) -> (Val, Option<Ref>) {
        if let Some(t) = self.vals.get(&r) {
            return (Val::Text(t.clone(), INK), None);
        }
        match self.units.get(&r) {
            Some(t) => (Val::Text(t.clone(), TAG), None),
            None => (
                Val::Dot,
                Some(Ref {
                    to: Dest::Obj(r),
                    key: Some(self.key(owner, seg)),
                }),
            ),
        }
    }

    /// A field's shown value, plus the edge it starts (tail at the row's dot).
    fn field_val(&self, owner: u32, f: &GField) -> (Val, Option<Ref>) {
        match (&f.slot, f.is_index()) {
            (Slot::Ref(r), _) => self.ref_val(owner, &f.name, *r),
            (Slot::Leaf(Inspect::Int(n)), true) => match self.index_home.get(&owner) {
                Some(&a) if *n >= 0 && (*n as usize) < self.array_len(a) => (
                    Val::Dot,
                    Some(Ref {
                        to: Dest::Cell(a, *n as usize),
                        key: None,
                    }),
                ),
                Some(_) => (Val::Text(format!("{n}!"), BAD), None),
                None => (Val::Text(n.to_string(), IDX), None),
            },
            (Slot::Leaf(v), _) => (Val::Text(leaf(v), INK), None),
            (Slot::Elided, _) => (Val::Text("…".into(), DIM), None),
        }
    }
}

/// One drawn box before placement: prims and edge tails in local coords.
#[derive(Default)]
struct Boxed {
    w: f64,
    h: f64,
    prims: Vec<DrawPrim>,
    /// element pictures placed in cells, local coords, painted over
    /// `prims` with their own node labels
    live: Vec<LivePrim>,
    edges: Vec<Edge>,
    /// `(x, y, key, open)`, box-local spots where a host puts the ▸/▾
    /// affordance that expands or re-collapses that edge on click
    expanders: Vec<(f64, f64, String, bool)>,
    /// array cells by real index, local -- index arrows land on these
    cells: Vec<(usize, Rect)>,
    /// the `⋯` cell and the real indices `lo..hi` it stands for
    gap: Option<(usize, usize, Rect)>,
}

fn rect(x: f64, y: f64, w: f64, h: f64, fill: Option<[u8; 4]>) -> DrawPrim {
    DrawPrim::Rect {
        x,
        y,
        w,
        h,
        fill,
        stroke: Some((DIM, 1.0)),
        hatch: None,
    }
}

/// Text whose glyph box has its top at `y`. The layout here counts text
/// from the top of its line; a `Text` prim's `y` is the lower edge of its
/// `size`-tall box (`game.coords.text`), so the prim carries `y + size`.
fn text(x: f64, y: f64, s: &str, size: f64, fill: [u8; 4], align: Option<&str>) -> DrawPrim {
    DrawPrim::Text {
        x,
        y: y + size,
        text: s.to_string(),
        size,
        fill: Some(fill),
        align: align.map(str::to_string),
        weight: None,
        family: None,
        stretch: None,
    }
}

fn dot(x: f64, y: f64, c: [u8; 4]) -> DrawPrim {
    DrawPrim::Ellipse {
        x: x - DOT,
        y: y - DOT,
        w: DOT * 2.0,
        h: DOT * 2.0,
        fill: Some(c),
        stroke: None,
        hatch: None,
    }
}

/// One value slot's ink: `Val::Text` is text at `(tx, ty)`; `Val::Dot` is a
/// `•` at `(cx, cy)` plus its edge, or, with the referent unplaced, the
/// collapsed form: a `▸` stub for pointers (the expander target sits on it for
/// a host to click open) and the plain index for an `index` field pointing
/// into a collapsed array. `drawn` is which objects got a box.
fn emit_val(
    ctx: &Ctx,
    drawn: &HashSet<u32>,
    out: &mut Boxed,
    owner: u32,
    (cx, cy): (f64, f64),
    (tx, ty, align): (f64, f64, Option<&'static str>),
    val: &Val,
    edge: Option<Ref>,
    under: bool,
) {
    let Some(r) = edge.filter(|_| matches!(val, Val::Dot)) else {
        match val {
            Val::Text(s, c) => out.prims.push(text(tx, ty, s, FONT, *c, align)),
            Val::Dot => out.prims.push(dot(cx, cy, REF)),
        }
        return;
    };
    match r.to {
        // A pointer whose referent is placed. `•` plus its arrow, and an
        // open-state expander the host can click to collapse it again.
        Dest::Obj(t) if drawn.contains(&t) => {
            out.prims.push(dot(cx, cy, REF));
            out.edges.push(Edge {
                from: (owner, cx, cy),
                to: r.to,
                index: false,
                under,
            });
            if let (Some(open), Some(k)) = (ctx.open, &r.key) {
                if open.contains(k) {
                    out.expanders.push((cx, cy, k.clone(), true));
                }
            }
        }
        // A collapsed pointer, the `▸` stub and its click target, nothing
        // placed for the referent.
        Dest::Obj(_) => {
            out.prims.push(text(tx, ty, "▸", FONT, REF, align));
            if let Some(k) = r.key {
                let ex = if align == Some("center") {
                    tx
                } else {
                    tx + tw("▸", FONT) / 2.0
                };
                out.expanders.push((ex, cy, k, false));
            }
        }
        // An `index` field: an arc into the cell, or the plain number when
        // the array it names isn't drawn.
        Dest::Cell(a, _) if drawn.contains(&a) => {
            out.prims.push(dot(cx, cy, IDX));
            out.edges.push(Edge {
                from: (owner, cx, cy),
                to: r.to,
                index: true,
                under: false,
            });
        }
        Dest::Cell(_, i) => {
            out.prims
                .push(text(tx, ty, &i.to_string(), FONT, IDX, align));
        }
    }
}

/// `name | value` rows under a header -- an instance or dict.
fn record(
    ctx: &Ctx,
    drawn: &HashSet<u32>,
    oid: u32,
    title: Option<&str>,
    rows: Vec<(String, Val, Option<Ref>)>,
    x0: f64,
    y0: f64,
    out: &mut Boxed,
) -> (f64, f64) {
    let name_w = rows.iter().map(|r| tw(&r.0, FONT)).fold(0.0, f64::max);
    let val_w = rows
        .iter()
        .map(|r| match &r.1 {
            Val::Text(s, _) => tw(s, FONT),
            Val::Dot => DOT * 4.0,
        })
        .fold(CH, f64::max);
    let title_w = title.map_or(0.0, |t| tw(t, FONT));
    let w = (name_w + val_w + PAD * 3.0).max(title_w + PAD * 2.0);
    let head = if title.is_some() { ROW } else { 0.0 };
    let h = head + rows.len().max(1) as f64 * ROW;
    if let Some(t) = title {
        out.prims.push(rect(x0, y0, w, ROW, Some(HEAD)));
        out.prims.push(text(
            x0 + w / 2.0,
            y0 + (ROW - FONT) / 2.0,
            t,
            FONT,
            DIM,
            Some("center"),
        ));
    }
    out.prims.push(rect(x0, y0, w, h, None));
    let split = x0 + name_w + PAD * 1.5;
    for (i, (name, val, edge)) in rows.into_iter().enumerate() {
        let y = y0 + head + i as f64 * ROW;
        if i > 0 {
            out.prims.push(DrawPrim::Line {
                x: x0,
                y,
                x2: x0 + w,
                y2: y,
                stroke: Some((HEAD, 1.0)),
                dash: None,
                head: 0.0,
            });
        }
        out.prims.push(text(
            x0 + PAD,
            y + (ROW - FONT) / 2.0,
            &name,
            FONT,
            DIM,
            None,
        ));
        emit_val(
            ctx,
            drawn,
            out,
            oid,
            (x0 + w - PAD - DOT, y + ROW / 2.0),
            (split + PAD / 2.0, y + (ROW - FONT) / 2.0, None),
            &val,
            edge,
            false,
        );
    }
    (w, h)
}

fn instance_rows(ctx: &Ctx, oid: u32, fields: &[GField]) -> Vec<(String, Val, Option<Ref>)> {
    fields
        .iter()
        .map(|f| {
            let (v, e) = ctx.field_val(oid, f);
            (f.name.clone(), v, e)
        })
        .collect()
}

/// Instance `r`'s box at the origin, edges tailed at `owner`. Inlined into an array cell
/// (`own_box` false) a struct drops its title -- every cell would repeat it -- but a variant
/// keeps it, since which variant it is is the point.
fn instance_box(
    ctx: &Ctx,
    drawn: &HashSet<u32>,
    owner: u32,
    r: u32,
    own_box: bool,
    out: &mut Boxed,
) -> (f64, f64) {
    let Obj::Instance {
        type_name, fields, ..
    } = &ctx.g.objs[r as usize]
    else {
        unreachable!()
    };
    let title = (own_box || type_name.contains("::")).then(|| short(type_name));
    let rows = instance_rows(ctx, r, fields);
    if is_tuple(fields) {
        tuple_record(ctx, drawn, owner, title, rows, out)
    } else {
        record(ctx, drawn, owner, title, rows, 0.0, 0.0, out)
    }
}

/// A tuple variant: its payload as one row of cells under the title.
fn tuple_record(
    ctx: &Ctx,
    drawn: &HashSet<u32>,
    oid: u32,
    title: Option<&str>,
    rows: Vec<(String, Val, Option<Ref>)>,
    out: &mut Boxed,
) -> (f64, f64) {
    let mut ws: Vec<f64> = rows
        .iter()
        .map(|r| match &r.1 {
            Val::Text(s, _) => (tw(s, FONT) + PAD * 2.0).max(ROW),
            Val::Dot => ROW,
        })
        .collect();
    let title_w = title.map_or(0.0, |t| tw(t, FONT) + PAD * 2.0);
    let extra = (title_w - ws.iter().sum::<f64>()).max(0.0) / ws.len() as f64;
    ws.iter_mut().for_each(|w| *w += extra);
    let w: f64 = ws.iter().sum();
    let head = if title.is_some() { ROW } else { 0.0 };
    if let Some(t) = title {
        out.prims.push(rect(0.0, 0.0, w, ROW, Some(HEAD)));
        out.prims.push(text(
            w / 2.0,
            (ROW - FONT) / 2.0,
            t,
            FONT,
            DIM,
            Some("center"),
        ));
    }
    out.prims.push(rect(0.0, 0.0, w, head + ROW, None));
    let (mut x, n) = (0.0, rows.len());
    for (i, ((_, val, edge), cw)) in rows.into_iter().zip(ws).enumerate() {
        if i > 0 {
            out.prims.push(DrawPrim::Line {
                x,
                y: head,
                x2: x,
                y2: head + ROW,
                stroke: Some((HEAD, 1.0)),
                dash: None,
                head: 0.0,
            });
        }
        let (cx, cy) = (x + cw / 2.0, head + ROW / 2.0);
        emit_val(
            ctx,
            drawn,
            out,
            oid,
            (cx, cy),
            (cx, cy - FONT / 2.0, Some("center")),
            &val,
            edge,
            i + 1 < n,
        );
        x += cw;
    }
    (w, head + ROW)
}

fn build(ctx: &Ctx, drawn: &HashSet<u32>, oid: u32) -> Boxed {
    let mut b = Boxed::default();
    match &ctx.g.objs[oid as usize] {
        Obj::Instance { .. } => {
            (b.w, b.h) = instance_box(ctx, drawn, oid, oid, true, &mut b);
        }
        Obj::Dict(es) => {
            let rows = es
                .iter()
                .map(|(k, s)| match s {
                    Slot::Ref(r) => {
                        let (v, e) = ctx.ref_val(oid, &format!("[{k:?}]"), *r);
                        (k.clone(), v, e)
                    }
                    Slot::Leaf(v) => (k.clone(), Val::Text(leaf(v), INK), None),
                    Slot::Elided => (k.clone(), Val::Text("…".into(), DIM), None),
                })
                .collect();
            (b.w, b.h) = record(ctx, drawn, oid, None, rows, 0.0, 0.0, &mut b);
        }
        Obj::Array { items, .. } => {
            enum Cell<'p> {
                Inline(Boxed),
                Picture(&'p Picture),
                Plain(Val, Option<Ref>),
                Gap(usize),
            }
            let view = ctx.view(oid);
            // inline records first, to size the row to the tallest cell
            let mut cell_h = ROW;
            let mut cells: Vec<(usize, f64, Cell)> = Vec::new();
            for (i, s) in items.iter().enumerate() {
                if view.hidden > 0 && i == view.head {
                    cells.push((view.head, ROW, Cell::Gap(view.hidden)));
                }
                if !view.shows(i, items.len()) {
                    continue;
                }
                let real = ctx.real_index(oid, i);
                let w = ctx.cell_w(s);
                let cell = match s {
                    // r[impl program.picture.elements]
                    Slot::Ref(r) if ctx.pictures.contains_key(r) => {
                        let p = &ctx.pictures[r];
                        cell_h = cell_h.max(p.h + PAD * 2.0);
                        Cell::Picture(p)
                    }
                    Slot::Ref(r) if ctx.units.contains_key(r) => {
                        Cell::Plain(Val::Text(ctx.units[r].clone(), TAG), None)
                    }
                    Slot::Ref(r) if ctx.vals.contains_key(r) => {
                        Cell::Plain(Val::Text(ctx.vals[r].clone(), INK), None)
                    }
                    Slot::Ref(r) if ctx.inlined.contains_key(r) => {
                        let mut inner = Boxed::default();
                        (inner.w, inner.h) = instance_box(ctx, drawn, oid, *r, false, &mut inner);
                        cell_h = cell_h.max(inner.h);
                        Cell::Inline(inner)
                    }
                    Slot::Ref(r) => Cell::Plain(
                        Val::Dot,
                        Some(Ref {
                            to: Dest::Obj(*r),
                            key: Some(ctx.key(oid, &format!("[{real}]"))),
                        }),
                    ),
                    Slot::Leaf(v) => Cell::Plain(Val::Text(leaf(v), INK), None),
                    Slot::Elided => Cell::Plain(Val::Text("…".into(), DIM), None),
                };
                cells.push((real, w, cell));
            }
            let mut x = 0.0;
            for (real, w, cell) in cells {
                let r = Rect {
                    x,
                    y: 0.0,
                    w,
                    h: cell_h,
                };
                match cell {
                    Cell::Gap(n) => {
                        b.prims.push(rect(r.x, r.y, r.w, r.h, Some(HEAD)));
                        b.prims.push(text(
                            r.cx(),
                            r.cy() - FONT / 2.0,
                            "⋯",
                            FONT,
                            DIM,
                            Some("center"),
                        ));
                        b.prims.push(text(
                            r.cx(),
                            cell_h + 3.0,
                            &format!("+{n}"),
                            SMALL,
                            DIM,
                            Some("center"),
                        ));
                        b.gap = Some((real, real + n, r));
                        x += w;
                        continue;
                    }
                    Cell::Picture(pic) => {
                        b.prims.push(rect(r.x, r.y, r.w, r.h, None));
                        let (px, py) = (x + PAD, (cell_h - pic.h) / 2.0);
                        let mut run = pic.prims.clone();
                        translate_run(run.iter_mut().map(|p| &mut p.prim), px, py);
                        b.live.extend(run);
                    }
                    Cell::Inline(inner) => {
                        b.prims.push(rect(r.x, r.y, r.w, r.h, None));
                        let mut run = inner.prims;
                        translate_run(run.iter_mut(), x, 0.0);
                        b.prims.extend(run);
                        let mut run = inner.live;
                        translate_run(run.iter_mut().map(|p| &mut p.prim), x, 0.0);
                        b.live.extend(run);
                        for mut e in inner.edges {
                            e.from.1 += x;
                            b.edges.push(e);
                        }
                        for (lx, ly, k, o) in inner.expanders {
                            b.expanders.push((lx + x, ly, k, o));
                        }
                    }
                    Cell::Plain(v, e) => {
                        b.prims.push(rect(r.x, r.y, r.w, r.h, None));
                        emit_val(
                            ctx,
                            drawn,
                            &mut b,
                            oid,
                            (r.cx(), r.cy()),
                            (r.cx(), r.cy() - FONT / 2.0, Some("center")),
                            &v,
                            e,
                            false,
                        );
                    }
                }
                b.prims.push(text(
                    r.cx(),
                    cell_h + 3.0,
                    &real.to_string(),
                    SMALL,
                    DIM,
                    Some("center"),
                ));
                b.cells.push((real, r));
                x += w;
            }
            if items.is_empty() {
                b.prims.push(rect(0.0, 0.0, ROW, ROW, None));
                b.prims.push(text(
                    ROW / 2.0,
                    (ROW - FONT) / 2.0,
                    "[]",
                    FONT,
                    DIM,
                    Some("center"),
                ));
                x = ROW;
            }
            b.w = x;
            b.h = cell_h + SMALL + 4.0;
        }
    }
    b
}

/// The `⋯ N more` box standing in for the middle of a long chain, arrowing on to its tail.
fn gap_box(gid: u32, count: usize, tail: u32) -> Boxed {
    let t = format!("⋯ {count} more");
    let (w, h) = (tw(&t, FONT) + PAD * 2.0, ROW * 2.0);
    let mut b = Boxed {
        w,
        h,
        ..Boxed::default()
    };
    b.prims.push(rect(0.0, 0.0, w, h, Some(HEAD)));
    b.prims.push(text(
        w / 2.0,
        (h - FONT) / 2.0,
        &t,
        FONT,
        DIM,
        Some("center"),
    ));
    b.edges.push(Edge {
        from: (gid, w, h / 2.0),
        to: Dest::Obj(tail),
        index: false,
        under: false,
    });
    b
}

/// Shift a whole flat prim run by `(dx, dy)`. Top-level prims move
/// directly; a `Tf` head moves only its translation column — its
/// covered prims stay in local space and ride the bracket. `cover` is
/// the deepest open bracket's end index: nested heads extend it so
/// their children stay covered too.
fn translate_run<'a, I: IntoIterator<Item = &'a mut DrawPrim>>(prims: I, dx: f64, dy: f64) {
    let mut cover = 0usize;
    for (i, p) in prims.into_iter().enumerate() {
        if i >= cover {
            translate(p, dx, dy);
        }
        if let DrawPrim::Tf { n, .. } = p {
            cover = cover.max(i + 1 + *n);
        }
    }
}

fn translate(p: &mut DrawPrim, dx: f64, dy: f64) {
    match p {
        DrawPrim::Rect { x, y, .. }
        | DrawPrim::Ellipse { x, y, .. }
        | DrawPrim::Text { x, y, .. }
        | DrawPrim::Sprite { x, y, .. }
        | DrawPrim::Tile { x, y, .. }
        | DrawPrim::Raster { x, y, .. }
        | DrawPrim::Prose { x, y, .. }
        | DrawPrim::Poke { x, y, .. } => {
            *x += dx;
            *y += dy;
        }
        DrawPrim::Line { x, y, x2, y2, .. } => {
            *x += dx;
            *y += dy;
            *x2 += dx;
            *y2 += dy;
        }
        DrawPrim::Path { points, .. } => points.iter_mut().for_each(|(x, y)| {
            *x += dx;
            *y += dy;
        }),
        DrawPrim::Expand { x, y, .. } => {
            *x += dx;
            *y += dy;
        }
        // T(dx, dy) ∘ m keeps m's linear half; only its translation
        // column moves.
        DrawPrim::Tf { m, .. } => {
            m[4] += dx;
            m[5] += dy;
        }
        _ => {}
    }
}

/// A run of a long chain's middle nodes, drawn as one box.
struct Gap {
    count: usize,
    /// the first node after the run
    tail: u32,
}

/// Grid placement: `(col, row)` per drawn object. Ids past the graph's objects are [`Gap`]s.
struct Grid<'c, 'g> {
    ctx: &'c Ctx<'g>,
    at: HashMap<u32, (usize, usize)>,
    next_row: Vec<usize>,
    /// node -> the gap it's folded into
    hidden: HashMap<u32, usize>,
    gaps: Vec<Gap>,
    /// nodes already part of a measured chain
    chained: HashSet<u32>,
}

impl Grid<'_, '_> {
    fn gap_id(&self, k: usize) -> u32 {
        (self.ctx.g.objs.len() + k) as u32
    }

    /// Where an arrow to `o` lands: its own box, or the gap it's folded into.
    fn shown(&self, o: u32) -> u32 {
        self.hidden.get(&o).map_or(o, |&k| self.gap_id(k))
    }

    /// The horizontal run `place` will lay out from `oid` -- each node's first unplaced
    /// referent -- and, if it's wider than the page, fold its middle into a [`Gap`].
    fn fold_chain(&mut self, oid: u32, col: usize) {
        let mut chain = vec![oid];
        let mut seen = HashSet::from([oid]);
        loop {
            let cur = *chain.last().unwrap();
            let next = self.children(cur).into_iter().find(|c| {
                !self.at.contains_key(c) && !self.hidden.contains_key(c) && !seen.contains(c)
            });
            match next {
                Some(n) if !matches!(self.ctx.g.objs[n as usize], Obj::Array { .. }) => {
                    seen.insert(n);
                    chain.push(n);
                }
                _ => break,
            }
        }
        self.chained.extend(chain.iter().copied());
        let n = chain.len();
        if n < 4 {
            return;
        }
        let widths: Vec<f64> = chain
            .iter()
            .map(|&o| build(self.ctx, &HashSet::new(), o).w + GAP_X)
            .collect();
        let budget = (MAX_W - col as f64 * 90.0).max(MAX_W / 2.0) - 110.0;
        let (h, t) = keep_ends(
            &widths,
            MAX_CELLS - TAIL_CELLS,
            TAIL_CELLS,
            n > MAX_CELLS,
            budget,
            2,
        );
        if h + t >= n {
            return;
        }
        let k = self.gaps.len();
        self.gaps.push(Gap {
            count: n - h - t,
            tail: chain[n - t],
        });
        for &o in &chain[h..n - t] {
            self.hidden.insert(o, k);
        }
    }

    fn free(&mut self, col: usize, min: usize) -> usize {
        if self.next_row.len() <= col {
            self.next_row.resize(col + 1, 0);
        }
        let r = self.next_row[col].max(min);
        self.next_row[col] = r + 1;
        r
    }

    /// An object's next-level referents, only along edges the `open` set
    /// expanded (everything under `None`). Collapsed pointers place nothing.
    fn children(&self, oid: u32) -> Vec<u32> {
        let ctx = self.ctx;
        match &ctx.g.objs[oid as usize] {
            Obj::Array { items, .. } => {
                let (v, n) = (ctx.view(oid), items.len());
                let mut out = Vec::new();
                for (i, s) in items.iter().enumerate() {
                    if !v.shows(i, n) {
                        continue;
                    }
                    let Slot::Ref(r) = s else {
                        continue;
                    };
                    if ctx.inlined.contains_key(r) {
                        // the inline record's own pointer fields still expand,
                        // their targets hang below the array like any cell referent
                        if let Obj::Instance { fields, .. } = &ctx.g.objs[*r as usize] {
                            out.extend(fields.iter().filter_map(|f| match f.slot {
                                Slot::Ref(t) if ctx.open_edge(*r, &f.name, t) => Some(t),
                                _ => None,
                            }));
                        }
                        continue;
                    }
                    let real = ctx.real_index(oid, i);
                    if ctx.open_edge(oid, &format!("[{real}]"), *r) {
                        out.push(*r);
                    }
                }
                out
            }
            Obj::Dict(es) => es
                .iter()
                .filter_map(|(k, s)| match s {
                    Slot::Ref(r) if ctx.open_edge(oid, &format!("[{k:?}]"), *r) => Some(*r),
                    _ => None,
                })
                .collect(),
            // a tuple's last reference takes the row to its right, so arrows from the
            // earlier cells dip under it instead of crossing
            Obj::Instance { fields, .. } if is_tuple(fields) => fields
                .iter()
                .rev()
                .filter_map(|f| match f.slot {
                    Slot::Ref(r) if ctx.open_edge(oid, &f.name, r) => Some(r),
                    _ => None,
                })
                .collect(),
            Obj::Instance { fields, .. } => fields
                .iter()
                .filter_map(|f| match f.slot {
                    Slot::Ref(r) if ctx.open_edge(oid, &f.name, r) => Some(r),
                    _ => None,
                })
                .collect(),
        }
    }

    fn place(&mut self, oid: u32, col: usize, min_row: usize) -> usize {
        let row = self.free(col, min_row);
        self.at.insert(oid, (col, row));
        let is_array = matches!(self.ctx.g.objs[oid as usize], Obj::Array { .. });
        if !is_array && !self.chained.contains(&oid) {
            self.fold_chain(oid, col);
        }
        let mut k = 0;
        for c in self.children(oid) {
            if let Some(&g) = self.hidden.get(&c) {
                let gid = self.gap_id(g);
                if !self.at.contains_key(&gid) {
                    let (gc, gr) = if is_array {
                        (col + k, row + 1)
                    } else {
                        (col + 1, row)
                    };
                    let r = self.free(gc, gr);
                    self.at.insert(gid, (gc, r));
                    let tail = self.gaps[g].tail;
                    if !self.at.contains_key(&tail) {
                        self.place(tail, gc + 1, r);
                    }
                    k += 1;
                }
                continue;
            }
            if self.at.contains_key(&c) {
                continue;
            }
            if is_array {
                self.place(c, col + k, row + 1);
            } else {
                self.place(c, col + 1, row);
            }
            k += 1;
        }
        row
    }
}

fn bezier(p0: (f64, f64), c: (f64, f64), p1: (f64, f64)) -> Vec<(f64, f64)> {
    (0..=16)
        .map(|i| {
            let t = i as f64 / 16.0;
            let u = 1.0 - t;
            (
                u * u * p0.0 + 2.0 * u * t * c.0 + t * t * p1.0,
                u * u * p0.1 + 2.0 * u * t * c.1 + t * t * p1.1,
            )
        })
        .collect()
}

fn arrow(pts: Vec<(f64, f64)>, col: [u8; 4], out: &mut Vec<DrawPrim>) {
    let n = pts.len();
    if n < 2 {
        return;
    }
    let (tip, back) = (pts[n - 1], pts[n - 2]);
    let (dx, dy) = (tip.0 - back.0, tip.1 - back.1);
    let len = (dx * dx + dy * dy).sqrt().max(1e-6);
    let (ux, uy) = (dx / len, dy / len);
    let (bx, by) = (tip.0 - ux * 8.0, tip.1 - uy * 8.0);
    out.push(DrawPrim::Path {
        points: pts,
        closed: false,
        fill: None,
        stroke: Some((col, 1.5)),
        dash: None,
        hatch: None,
    });
    out.push(DrawPrim::Path {
        points: vec![
            tip,
            (bx - uy * 4.0, by + ux * 4.0),
            (bx + uy * 4.0, by - ux * 4.0),
        ],
        closed: true,
        fill: Some(col),
        stroke: None,
        dash: None,
        hatch: None,
    });
}

/// The diagram for `g`, every prim tagged `node`. Empty when there's no heap object to draw --
/// a scalar reads better as text. `open` is the collapsed-pointer mode's expand set: `Some`
/// draws only its edges' referents (the rest stub out as `▸` with a [`DrawPrim::Expand`]
/// affordance beside them), `None` the legacy all-open picture.
pub fn diagram(g: &HeapGraph, node: &str, open: Option<&HashSet<String>>) -> Vec<LivePrim> {
    diagram_with(g, node, open, &HashMap::new())
}

/// [`diagram`] with `pictures`: the instances (by graph id) whose own
/// `draw` scene paints in their array cell, a `[Card]` as a row of
/// faces with its index labels, not a row of records.
pub fn diagram_with(
    g: &HeapGraph,
    node: &str,
    open: Option<&HashSet<String>>,
    pictures: &HashMap<u32, Picture>,
) -> Vec<LivePrim> {
    if g.objs.is_empty() {
        return Vec::new();
    }
    let ctx = Ctx::new(g, open, pictures);
    let mut grid = Grid {
        ctx: &ctx,
        at: HashMap::new(),
        next_row: Vec::new(),
        hidden: HashMap::new(),
        gaps: Vec::new(),
        chained: HashSet::new(),
    };
    // col 0 holds root labels; an unnamed root (a `show_*` result) skips the label column
    let labelled = g.roots.iter().any(|(n, _)| !n.is_empty());
    let c0 = usize::from(labelled);
    let mut labels: Vec<(String, usize, Option<Slot>)> = Vec::new();
    for (name, s) in &g.roots {
        match s {
            Slot::Ref(r)
                if !ctx.units.contains_key(r)
                    && !grid.at.contains_key(r)
                    && !grid.hidden.contains_key(r) =>
            {
                let row = grid.place(*r, c0, grid.next_row.first().copied().unwrap_or(0));
                if labelled {
                    let row = grid.free(0, row);
                    labels.push((name.clone(), row, Some(s.clone())));
                }
            }
            _ if labelled => {
                let row = grid.free(0, 0);
                grid.free(c0, row);
                labels.push((name.clone(), row, Some(s.clone())));
            }
            _ => {}
        }
    }
    let n_objs = g.objs.len();
    // objects that got a box, arrows and `•`s draw only toward these, so a
    // collapsed pointer checks it before becoming a stub
    let drawn: HashSet<u32> = (0..n_objs as u32)
        .filter(|o| grid.at.contains_key(&grid.shown(*o)))
        .collect();
    let boxes: HashMap<u32, Boxed> = grid
        .at
        .keys()
        .map(|&o| match (o as usize).checked_sub(n_objs) {
            Some(k) => {
                let gap = &grid.gaps[k];
                (o, gap_box(o, gap.count, gap.tail))
            }
            None => (o, build(&ctx, &drawn, o)),
        })
        .collect();
    let ncol = grid.next_row.len();
    let nrow = grid.next_row.iter().copied().max().unwrap_or(0);
    let mut col_w = vec![0.0f64; ncol];
    let mut row_h = vec![ROW; nrow];
    for (o, &(c, r)) in &grid.at {
        col_w[c] = col_w[c].max(boxes[o].w);
        row_h[r] = row_h[r].max(boxes[o].h);
    }
    for (name, _, _) in &labels {
        col_w[0] = col_w[0].max(tw(name, FONT) + PAD * 2.0 + DOT * 2.0);
    }
    let col_x: Vec<f64> = col_w
        .iter()
        .scan(0.0, |x, w| {
            let at = *x;
            *x += w + GAP_X;
            Some(at)
        })
        .collect();
    let row_y: Vec<f64> = row_h
        .iter()
        .scan(0.0, |y, h| {
            let at = *y;
            *y += h + GAP_Y;
            Some(at)
        })
        .collect();

    let mut prims = Vec::new();
    let mut origin: HashMap<u32, (f64, f64)> = HashMap::new();
    for (o, &(c, r)) in &grid.at {
        origin.insert(*o, (col_x[c], row_y[r]));
    }
    let dest_rect = |d: Dest| -> Option<Rect> {
        match d {
            Dest::Obj(o) => {
                let o = grid.shown(o);
                let (x, y) = *origin.get(&o)?;
                let b = &boxes[&o];
                // an array's arrows land on its cells, not its index labels
                let h = b.cells.first().map_or(b.h, |c| c.1.h);
                Some(Rect { x, y, w: b.w, h })
            }
            Dest::Cell(a, i) => {
                let (x, y) = *origin.get(&a)?;
                let b = &boxes[&a];
                let c = match b.cells.iter().find(|c| c.0 == i) {
                    Some(c) => &c.1,
                    None => match &b.gap {
                        Some((lo, hi, r)) if (*lo..*hi).contains(&i) => r,
                        _ => return None,
                    },
                };
                Some(Rect {
                    x: x + c.x,
                    y: y + c.y,
                    w: c.w,
                    h: c.h,
                })
            }
        }
    };
    let mut arrows = Vec::new();
    // Index arrows keep off each other: forward arcs ride over the array into a cell's top,
    // backward ones dip under into its bottom (right of the index label), and an index from
    // outside comes up into the bottom-left. References land on a box's left edge.
    let route = |from: (f64, f64), to: Rect, kind: Kind| -> Vec<(f64, f64)> {
        match kind {
            Kind::Forward => {
                let tip = (to.x + to.w * 0.35, to.y);
                let lift = 16.0 + (tip.0 - from.0).abs() * 0.3;
                return bezier(from, ((from.0 + tip.0) / 2.0, to.y - lift), tip);
            }
            Kind::Backward => {
                let tip = (to.x + to.w * 0.75, to.y + to.h);
                let drop = 22.0 + (tip.0 - from.0).abs() * 0.3;
                return bezier(from, ((from.0 + tip.0) / 2.0, to.y + to.h + drop), tip);
            }
            Kind::IntoCell => {
                let tip = (to.x + to.w * 0.25, to.y + to.h);
                return bezier(from, (tip.0, from.1.max(tip.1 + 18.0)), tip);
            }
            Kind::Under if to.x > from.0 + 12.0 => {
                let tip = (to.x, to.cy().min(to.y + ROW * 1.5));
                return bezier(from, (from.0 + 10.0, from.1 + ROW * 2.0), tip);
            }
            Kind::Ref | Kind::Under => {}
        }
        if to.x > from.0 + 12.0 {
            let tip = (to.x, to.cy().min(to.y + ROW * 1.5));
            return bezier(from, ((from.0 + tip.0) / 2.0, from.1), tip);
        }
        if to.y > from.1 + 4.0 {
            let tip = (to.cx(), to.y);
            return bezier(from, (from.0, tip.1), tip);
        }
        // back edge: dip under and come up into the target's bottom
        let tip = (to.cx(), to.y + to.h);
        let low = from.1.max(tip.1) + 26.0;
        bezier(from, ((from.0 + tip.0) / 2.0, low + 10.0), tip)
    };
    let mut live: Vec<LivePrim> = Vec::new();
    for (&o, b) in &boxes {
        let (ox, oy) = origin[&o];
        let mut run = b.prims.clone();
        translate_run(run.iter_mut(), ox, oy);
        prims.extend(run);
        let mut run = b.live.clone();
        translate_run(run.iter_mut().map(|p| &mut p.prim), ox, oy);
        live.extend(run);
        for e in &b.edges {
            let from = (ox + e.from.1, oy + e.from.2);
            let Some(to) = dest_rect(e.to) else { continue };
            let kind = match e.to {
                Dest::Cell(a, _) if a == o && to.cx() >= from.0 => Kind::Forward,
                Dest::Cell(a, _) if a == o => Kind::Backward,
                Dest::Cell(..) => Kind::IntoCell,
                Dest::Obj(_) if e.under => Kind::Under,
                Dest::Obj(_) => Kind::Ref,
            };
            arrows.push((route(from, to, kind), if e.index { IDX } else { REF }));
        }
        for (lx, ly, key, open) in &b.expanders {
            prims.push(DrawPrim::Expand {
                x: ox + lx,
                y: oy + ly,
                key: key.clone(),
                open: *open,
            });
        }
    }
    for (name, row, s) in labels {
        let y = row_y[row] + ROW / 2.0;
        prims.push(text(0.0, y - FONT / 2.0, &name, FONT, INK, None));
        match s {
            Some(Slot::Ref(r)) if ctx.units.contains_key(&r) => {
                prims.push(text(
                    tw(&name, FONT) + PAD,
                    y - FONT / 2.0,
                    &format!("= {}", ctx.units[&r]),
                    FONT,
                    TAG,
                    None,
                ));
            }
            Some(Slot::Ref(r)) => {
                let from = (tw(&name, FONT) + PAD + DOT, y);
                prims.push(dot(from.0, from.1, REF));
                if let Some(to) = dest_rect(Dest::Obj(r)) {
                    arrows.push((route(from, to, Kind::Ref), REF));
                }
            }
            Some(Slot::Leaf(v)) => {
                prims.push(text(
                    tw(&name, FONT) + PAD,
                    y - FONT / 2.0,
                    &format!("= {}", leaf(&v)),
                    FONT,
                    DIM,
                    None,
                ));
            }
            _ => {}
        }
    }
    for (pts, col) in arrows {
        arrow(pts, col, &mut prims);
    }
    if g.truncated {
        let y = row_y.last().copied().unwrap_or(0.0) + row_h.last().copied().unwrap_or(0.0) + 6.0;
        prims.push(text(0.0, y, "… (truncated)", SMALL, DIM, None));
    }
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    let mut grow = |x: f64, y: f64| {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    };
    for p in &prims {
        match p {
            DrawPrim::Rect { x, y, w, h, .. } | DrawPrim::Ellipse { x, y, w, h, .. } => {
                grow(*x, *y);
                grow(x + w, y + h);
            }
            DrawPrim::Path { points, .. } => points.iter().for_each(|(x, y)| grow(*x, *y)),
            DrawPrim::Text {
                x,
                y,
                text,
                size,
                align,
                ..
            } => {
                let w = tw(text, *size);
                let l = match align.as_deref() {
                    Some("center") => x - w / 2.0,
                    Some("right") => x - w,
                    _ => *x,
                };
                // `y` is the lower edge: the glyphs sit above it
                grow(l, y - size);
                grow(l + w, *y);
            }
            DrawPrim::Expand { x, y, .. } => grow(*x, *y),
            _ => {}
        }
    }
    let m = PAD;
    let backdrop = DrawPrim::Rect {
        x: x0 - m,
        y: y0 - m,
        w: x1 - x0 + 2.0 * m,
        h: y1 - y0 + 2.0 * m,
        fill: Some(PAPER),
        stroke: None,
        hatch: None,
    };
    std::iter::once(backdrop)
        .chain(prims)
        .map(|prim| LivePrim {
            prim,
            node: node.to_string(),
        })
        .chain(live)
        .collect()
}

/// Dev aid: the prims as an SVG (text y is the glyph top, like the page renderer's).
#[cfg(test)]
pub(crate) fn to_svg(prims: &[LivePrim]) -> String {
    let c = |c: &[u8; 4]| format!("rgba({},{},{},{})", c[0], c[1], c[2], c[3] as f64 / 255.0);
    let mut body = String::new();
    let (mut mx, mut my) = (10.0f64, 10.0f64);
    for p in prims {
        match &p.prim {
            DrawPrim::Rect {
                x,
                y,
                w,
                h,
                fill,
                stroke,
                hatch: _,
            }
            | DrawPrim::Ellipse {
                x,
                y,
                w,
                h,
                fill,
                stroke,
                hatch: _,
            } => {
                mx = mx.max(x + w);
                my = my.max(y + h);
                let f = fill.as_ref().map_or("none".into(), c);
                let (s, sw) = stroke
                    .as_ref()
                    .map_or(("none".into(), 0.0), |(s, w)| (c(s), *w));
                if matches!(p.prim, DrawPrim::Rect { .. }) {
                    body += &format!(
                        r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{f}" stroke="{s}" stroke-width="{sw}"/>"#
                    );
                } else {
                    body += &format!(
                        r#"<ellipse cx="{}" cy="{}" rx="{}" ry="{}" fill="{f}"/>"#,
                        x + w / 2.0,
                        y + h / 2.0,
                        w / 2.0,
                        h / 2.0
                    );
                }
            }
            DrawPrim::Line {
                x,
                y,
                x2,
                y2,
                stroke,
                dash,
                head,
            } => {
                let s = stroke.as_ref().map_or("none".into(), |s| c(&s.0));
                let da = dash.map_or(String::new(), |(d, g)| {
                    format!(r#" stroke-dasharray="{d} {g}""#)
                });
                body +=
                    &format!(r#"<line x1="{x}" y1="{y}" x2="{x2}" y2="{y2}" stroke="{s}"{da}/>"#);
                if *head > 0.0 {
                    // the same triangle every renderer draws: tip at (x2,y2),
                    // `head` long, half as wide
                    let (dx, dy) = (x2 - x, y2 - y);
                    let len = dx.hypot(dy).max(1e-9);
                    let (ux, uy) = (dx / len, dy / len);
                    let (bx, by) = (x2 - ux * head, y2 - uy * head);
                    let hw = head / 2.0;
                    body += &format!(
                        r#"<polygon points="{x2},{y2} {},{} {},{}" fill="{s}"/>"#,
                        bx - uy * hw,
                        by + ux * hw,
                        bx + uy * hw,
                        by - ux * hw
                    );
                }
            }
            DrawPrim::Path {
                points,
                closed,
                fill,
                stroke,
                dash,
                hatch: _,
            } => {
                for (x, y) in points {
                    mx = mx.max(*x);
                    my = my.max(*y);
                }
                let d: Vec<String> = points.iter().map(|(x, y)| format!("{x},{y}")).collect();
                let f = fill.as_ref().map_or("none".into(), c);
                let (s, sw) = stroke
                    .as_ref()
                    .map_or(("none".into(), 0.0), |(s, w)| (c(s), *w));
                let tag = if *closed { "polygon" } else { "polyline" };
                let da = dash.map_or(String::new(), |(d, g)| {
                    format!(r#" stroke-dasharray="{d} {g}""#)
                });
                body += &format!(
                    r#"<{tag} points="{}" fill="{f}" stroke="{s}" stroke-width="{sw}"{da}/>"#,
                    d.join(" ")
                );
            }
            DrawPrim::Text {
                x,
                y,
                text,
                size,
                fill,
                align,
                weight,
                family,
                stretch,
            } => {
                let a = match align.as_deref() {
                    Some("center") => "middle",
                    Some("right") => "end",
                    _ => "start",
                };
                let f = fill.as_ref().map_or("#888".into(), c);
                let t = text.replace('&', "&amp;").replace('<', "&lt;");
                let xml = |s: &str| s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;");
                let fam = xml(family.as_deref().unwrap_or("monospace"));
                let wa = weight.map_or(String::new(), |w| format!(r#" font-weight="{w}""#));
                let sa = stretch.map_or(String::new(), |w| format!(r#" font-stretch="{w}%""#));
                body += &format!(
                    r#"<text x="{x}" y="{}" font-size="{size}" font-family="{fam}"{wa}{sa} fill="{f}" text-anchor="{a}">{t}</text>"#,
                    y - size * 0.2
                );
                my = my.max(*y);
            }
            _ => {}
        }
    }
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-20 -60 {} {}" width="{}" height="{}"><rect x="-20" y="-60" width="100%" height="100%" fill="white"/>{body}</svg>"#,
        mx + 60.0,
        my + 100.0,
        mx + 60.0,
        my + 100.0
    )
}
