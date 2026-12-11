//! `layout`. A small Mimas-callable flexbox layer over `taffy`, for
//! page drivers that want real rectangles instead of hand arithmetic:
//!
//! ```lina
//! use layout;
//!
//! layout::reset();
//! let tree = layout::column(12.0, [
//!     layout::leaf("header", 0.0, 48.0),
//!     layout::row(12.0, [
//!         layout::leaf("nav", 180.0, 0.0),
//!         layout::flex("body", 1.0),
//!     ]),
//!     layout::leaf("status", 0.0, 24.0),
//! ]);
//! let rects = layout::compute(tree, 24.0, 24.0, 780.0, 600.0);
//! ```
//!
//! `rects` is `[layout::Rect]` (one per node, parents before kids) each
//! carrying the `id` its node was built with (`""` for anonymous
//! containers). The engine is pure: nothing leaves the interpreter except
//! the returned values (no `GameOut`, nothing drawn).
//!
//! A tree lives in the VM's [`LayoutIo`] arena; `LNode` handles index it.
//! `mrt::layout` exposes the same surface to generated code. One `Arena`
//! implementation, so a transpiled page lays out exactly like the
//! interpreted run.

use std::cell::RefCell;

use lina::vm::{api::Api, Ctx, RtErr};
use lina::{native, LinaStruct};
use taffy::prelude::*;

/// Error text matches `mrt::MErr` (`String`) without the `gen` feature,
/// `layout` works on any eval build.
type MErr = String;

/// Opaque node handle, `h` is the node's slot in the layout arena.
/// Constructors hand these out; `compute`/`pad`/`named` take them back.
#[derive(Clone, Copy, Debug, Default, PartialEq, LinaStruct)]
pub struct LNode {
    pub h: i64,
}

/// A computed rectangle, `id` is the node's name (`""` when the driver
/// never gave it one through `leaf`/`named`).
#[derive(Clone, Debug, Default, PartialEq, LinaStruct)]
pub struct Rect {
    pub id: String,
    #[lina_dim("px→")]
    pub x: f64,
    #[lina_dim("px↓")]
    pub y: f64,
    #[lina_dim("px")]
    pub w: f64,
    #[lina_dim("px")]
    pub h: f64,
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Leaf,
    Row,
    Col,
    Pad,
}

#[derive(Clone, Debug)]
struct NodeData {
    id: String,
    kind: Kind,
    /// Leaf axis sizes; `<= 0` means auto (taffy decides, a stretch on
    /// the parent's cross axis, a shrink on the main axis).
    w: f64,
    h: f64,
    /// `flex-grow` along the parent's main axis.
    share: f64,
    /// Row/column child spacing.
    gap: f64,
    /// `pad` wrapper's uniform inset.
    pad: f64,
    kids: Vec<i64>,
}

/// The node table `layout::*` constructors fill and `compute` drains.
/// The interpreter keeps one per VM (a `LayoutIo` fixture); generated
/// code keeps `mrt::layout`'s thread-local. Same code either way.
#[derive(Default)]
pub struct Arena {
    nodes: Vec<NodeData>,
}

impl Arena {
    fn push(&mut self, d: NodeData) -> LNode {
        let h = self.nodes.len() as i64;
        self.nodes.push(d);
        LNode { h }
    }

    fn get(&self, n: LNode) -> Result<&NodeData, MErr> {
        self.nodes
            .get(n.h as usize)
            .ok_or_else(|| format!("layout: no node {} — stale handle or reset arena", n.h))
    }

    fn container(&mut self, kind: Kind, gap: f64, kids: &[LNode]) -> Result<LNode, MErr> {
        for k in kids {
            self.get(*k)?;
        }
        Ok(self.push(NodeData {
            id: String::new(),
            kind,
            w: 0.0,
            h: 0.0,
            share: 0.0,
            gap,
            pad: 0.0,
            kids: kids.iter().map(|k| k.h).collect(),
        }))
    }

    /// `layout::leaf(id, w, h)`, a named fixed/auto leaf.
    pub fn leaf(&mut self, id: impl AsRef<str>, w: f64, h: f64) -> LNode {
        self.push(NodeData {
            id: id.as_ref().into(),
            kind: Kind::Leaf,
            w,
            h,
            share: 0.0,
            gap: 0.0,
            pad: 0.0,
            kids: vec![],
        })
    }

    /// `layout::flex(id, share)`, a named leaf taking `share` of the
    /// parent's leftover main axis (`flex(…, 1.0)` is "fill").
    pub fn flex(&mut self, id: impl AsRef<str>, share: f64) -> LNode {
        let n = self.leaf(id, 0.0, 0.0);
        self.nodes[n.h as usize].share = share;
        n
    }

    /// `layout::row(gap, kids)` / `layout::column(gap, kids)`,
    /// anonymous horizontal/vertical containers.
    pub fn row(&mut self, gap: f64, kids: &[LNode]) -> Result<LNode, MErr> {
        self.container(Kind::Row, gap, kids)
    }

    pub fn column(&mut self, gap: f64, kids: &[LNode]) -> Result<LNode, MErr> {
        self.container(Kind::Col, gap, kids)
    }

    /// `layout::pad(node, p)`, wrap `node` in `p` px of uniform padding.
    pub fn pad(&mut self, node: LNode, p: f64) -> Result<LNode, MErr> {
        self.get(node)?;
        Ok(self.push(NodeData {
            id: String::new(),
            kind: Kind::Pad,
            w: 0.0,
            h: 0.0,
            share: 0.0,
            gap: 0.0,
            pad: p,
            kids: vec![node.h],
        }))
    }

    /// `layout::named(node, id)`, the same tree with a name on its root,
    /// so `compute` reports that node's rect under `id`.
    pub fn named(&mut self, node: LNode, id: impl AsRef<str>) -> Result<LNode, MErr> {
        let mut d = self.get(node)?.clone();
        d.id = id.as_ref().into();
        Ok(self.push(d))
    }

    /// `layout::grow(node, share)`, the same tree with `share` of its
    /// parent's leftover main axis on the root (a `flex` that works on
    /// containers, not just leaves).
    pub fn grow(&mut self, node: LNode, share: f64) -> Result<LNode, MErr> {
        let mut d = self.get(node)?.clone();
        d.share = share;
        Ok(self.push(d))
    }

    /// `layout::reset()`, drop every node; call before rebuilding a
    /// frame's tree so the arena stays small.
    pub fn reset(&mut self) {
        self.nodes.clear();
    }

    /// How many nodes the arena holds, the append-only table's snapshot
    /// token (see [`Arena::truncate`]).
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Drop the nodes allocated after `len`, the native session's
    /// checkpoint restore: handles inside the snapshotted world all index
    /// `< len` (the table is append-only, so older handles still
    /// resolve), and truncating rewinds id allocation so the replayed
    /// tail re-derives the same `LNode`s it made the first time.
    pub fn truncate(&mut self, len: usize) {
        self.nodes.truncate(len);
    }

    /// One arena node as a taffy `Style`.
    fn style_of(&self, h: i64) -> Result<Style, MErr> {
        let d = self.get(LNode { h })?;
        let dim = |v: f64| {
            if v > 0.0 {
                length(v)
            } else {
                Dimension::AUTO
            }
        };
        let mut s = Style {
            flex_grow: d.share.max(0.0) as f32,
            ..Default::default()
        };
        match d.kind {
            Kind::Leaf => {
                s.size = Size {
                    width: dim(d.w),
                    height: dim(d.h),
                };
            }
            Kind::Row | Kind::Col => {
                s.display = Display::Flex;
                s.flex_direction = if matches!(d.kind, Kind::Row) {
                    FlexDirection::Row
                } else {
                    FlexDirection::Column
                };
                s.gap = Size {
                    width: length(d.gap.max(0.0)),
                    height: length(d.gap.max(0.0)),
                };
            }
            Kind::Pad => {
                s.display = Display::Flex;
                s.flex_direction = FlexDirection::Column;
                let p = length(d.pad.max(0.0));
                s.padding = taffy::Rect {
                    left: p,
                    right: p,
                    top: p,
                    bottom: p,
                };
            }
        }
        Ok(s)
    }

    /// `fill`, the parent wants this node to take its whole main axis
    /// (the `pad` wrapper's one child). Recursion marks pad kids with it.
    fn tnode(&self, tree: &mut TaffyTree<()>, h: i64, fill: bool) -> Result<NodeId, MErr> {
        let d = self.get(LNode { h })?;
        let mut style = self.style_of(h)?;
        if fill {
            style.flex_grow = style.flex_grow.max(1.0);
        }
        let kid_fill = matches!(d.kind, Kind::Pad);
        let kids: Vec<NodeId> = d
            .kids
            .iter()
            .map(|&k| self.tnode(tree, k, kid_fill))
            .collect::<Result<_, MErr>>()?;
        let tn = if kids.is_empty() {
            tree.new_leaf(style)
        } else {
            tree.new_with_children(style, &kids)
        };
        tn.map_err(|e| format!("layout: {e}"))
    }

    /// `layout::compute(node, x, y, w, h)`, lay the tree out inside the
    /// `(x, y, w, h)` box and return every node's `Rect`, parents first.
    /// The box anchors at its top-left and every `Rect`'s `y` is its
    /// own top edge, y down like every coordinate a page sees, so
    /// `rect(r.x, r.y, …)` draws the slot. Taffy lays out top-down too,
    /// so its `location` needs no conversion.
    /// The root is pinned to `w × h` (the box you hand it is the box it
    /// fills) so `flex` kids share real leftover space, not a shrink-
    /// wrapped auto size.
    pub fn compute(&self, root: LNode, x: f64, y: f64, w: f64, h: f64) -> Result<Vec<Rect>, MErr> {
        self.get(root)?;
        let mut tree = TaffyTree::<()>::new();
        let tn_root = self.tnode(&mut tree, root.h, false)?;
        let mut rs = self.style_of(root.h)?;
        rs.size = Size {
            width: length(w),
            height: length(h),
        };
        tree.set_style(tn_root, rs)
            .map_err(|e| format!("layout: {e}"))?;
        tree.compute_layout(
            tn_root,
            Size {
                width: AvailableSpace::Definite(w as f32),
                height: AvailableSpace::Definite(h as f32),
            },
        )
        .map_err(|e| format!("layout: {e}"))?;
        let mut out = Vec::new();
        // (h, tn, left, top): the parent's top-left, taffy's
        // `location` counts right and down from it
        let mut stack = vec![(root.h, tn_root, x, y)];
        while let Some((h, tn, ox, top)) = stack.pop() {
            let l = tree.layout(tn).map_err(|e| format!("layout: {e}"))?;
            let d = self.get(LNode { h })?;
            let (ax, at) = (ox + l.location.x as f64, top + l.location.y as f64);
            out.push(Rect {
                id: d.id.clone(),
                x: ax,
                y: at,
                w: l.size.width as f64,
                h: l.size.height as f64,
            });
            // push kids reversed so the walk stays pre-order
            let tkids = tree.children(tn).map_err(|e| format!("layout: {e}"))?;
            for (k, tk) in d.kids.iter().zip(tkids.iter()).rev() {
                stack.push((*k, *tk, ax, at));
            }
        }
        Ok(out)
    }
}

/// `split_row`/`split_col`'s shared core — also what `mrt::layout`'s
/// generated-code entry points call. One flat container of `sizes` slots:
/// `> 0` fixed px on the main axis, `0` an equal fill share, `< 0` a
/// `|size|` fill weight.
pub fn split(
    vertical: bool,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    gap: f64,
    sizes: &[f64],
) -> Result<Vec<Rect>, MErr> {
    let mut tree = TaffyTree::<()>::new();
    let mut kids = Vec::with_capacity(sizes.len());
    for &s in sizes {
        let mut style = Style::default();
        if s > 0.0 {
            style.size = if vertical {
                Size {
                    width: Dimension::AUTO,
                    height: length(s),
                }
            } else {
                Size {
                    width: length(s),
                    height: Dimension::AUTO,
                }
            };
        } else {
            style.flex_grow = if s < 0.0 { -s as f32 } else { 1.0 };
        }
        kids.push(tree.new_leaf(style).map_err(|e| format!("layout: {e}"))?);
    }
    // taffy doesn't size the root from `available_space`, pin it or an
    // auto-sized container shrink-wraps and `flex_grow` kids get nothing.
    let mut root_style = Style {
        display: Display::Flex,
        flex_direction: if vertical {
            FlexDirection::Column
        } else {
            FlexDirection::Row
        },
        size: Size {
            width: length(w),
            height: length(h),
        },
        ..Default::default()
    };
    root_style.gap = Size {
        width: length(gap.max(0.0)),
        height: length(gap.max(0.0)),
    };
    let root = tree
        .new_with_children(root_style, &kids)
        .map_err(|e| format!("layout: {e}"))?;
    tree.compute_layout(
        root,
        Size {
            width: AvailableSpace::Definite(w as f32),
            height: AvailableSpace::Definite(h as f32),
        },
    )
    .map_err(|e| format!("layout: {e}"))?;
    let mut out = Vec::with_capacity(kids.len());
    for tk in kids {
        let l = tree.layout(tk).map_err(|e| format!("layout: {e}"))?;
        out.push(Rect {
            id: String::new(),
            x: x + l.location.x as f64,
            // taffy's top-edge offset, y down like the page's
            y: y + l.location.y as f64,
            w: l.size.width as f64,
            h: l.size.height as f64,
        });
    }
    Ok(out)
}

/// Per-VM fixture: the node table `layout::*` constructors fill.
#[derive(Default)]
struct LayoutIo {
    arena: RefCell<Arena>,
}

fn io<'gc>(ctx: Ctx<'gc>) -> &'gc LayoutIo {
    ctx.fixture::<LayoutIo>()
}

fn bad(e: MErr) -> RtErr {
    RtErr::Custom(e)
}

/// The `layout` module. The constructor/compute pair a page driver uses
/// to place `host::portal_screen` rects (and anything else that wants real
/// boxes) instead of `min(780, view_w - 48)` arithmetic.
pub(crate) mod fns {
    use super::*;

    /// `layout::leaf(id, w, h)`, a named fixed/auto leaf: `w`/`h` > 0 pin
    /// that axis in px, `<= 0` leave it to the parent (cross-axis stretch,
    /// main-axis shrink-to-fit, use `flex` to grow).
    #[native]
    #[effects()]
    pub fn leaf<'gc>(ctx: Ctx<'gc>, id: &str, w: f64, h: f64) -> LNode {
        io(ctx).arena.borrow_mut().leaf(id, w, h)
    }

    /// `layout::flex(id, share)`, a named leaf that takes `share` of the
    /// parent's leftover main axis. `flex("body", 1.0)` is "fill what's
    /// left".
    #[native]
    #[effects()]
    pub fn flex<'gc>(ctx: Ctx<'gc>, id: &str, share: f64) -> LNode {
        io(ctx).arena.borrow_mut().flex(id, share)
    }

    /// `layout::row(gap, kids)`, horizontal container, `gap` px between
    /// children. Anonymous: give it a name with `named` to read its rect.
    #[native]
    #[effects()]
    pub fn row<'gc>(ctx: Ctx<'gc>, gap: f64, kids: Vec<LNode>) -> Result<LNode, RtErr> {
        io(ctx).arena.borrow_mut().row(gap, &kids).map_err(bad)
    }

    /// `layout::column(gap, kids)`, vertical container, `gap` px between
    /// children.
    #[native]
    #[effects()]
    pub fn column<'gc>(ctx: Ctx<'gc>, gap: f64, kids: Vec<LNode>) -> Result<LNode, RtErr> {
        io(ctx).arena.borrow_mut().column(gap, &kids).map_err(bad)
    }

    /// `layout::pad(node, p)`, wrap `node` in `p` px of uniform padding.
    #[native]
    #[effects()]
    pub fn pad<'gc>(ctx: Ctx<'gc>, node: LNode, p: f64) -> Result<LNode, RtErr> {
        io(ctx).arena.borrow_mut().pad(node, p).map_err(bad)
    }

    /// `layout::named(node, id)`, the same tree with `id` on its root, so
    /// `compute` reports that node's rect under the name.
    #[native]
    #[effects()]
    pub fn named<'gc>(ctx: Ctx<'gc>, node: LNode, id: &str) -> Result<LNode, RtErr> {
        io(ctx).arena.borrow_mut().named(node, id).map_err(bad)
    }

    /// `layout::grow(node, share)`, the same tree with `share` of its
    /// parent's leftover main axis on the root (`flex` for containers:
    /// `grow(row(…), 1.0)` is "this row fills").
    #[native]
    #[effects()]
    pub fn grow<'gc>(ctx: Ctx<'gc>, node: LNode, share: f64) -> Result<LNode, RtErr> {
        io(ctx).arena.borrow_mut().grow(node, share).map_err(bad)
    }

    /// `layout::compute(node, x, y, w, h)`, lay the tree out inside the
    /// `(x, y, w, h)` box and return `[layout::Rect]`, parents first.
    #[native]
    #[effects()]
    pub fn compute<'gc>(
        ctx: Ctx<'gc>,
        node: LNode,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    ) -> Result<Vec<Rect>, RtErr> {
        io(ctx)
            .arena
            .borrow()
            .compute(node, x, y, w, h)
            .map_err(bad)
    }

    /// `layout::split_row(x, y, w, h, gap, sizes)`, one-shot horizontal
    /// split, no tree needed: `sizes` > 0 are fixed px, `0` an equal fill
    /// share, `< 0` a `|size|` fill weight. Returns one rect per size.
    #[native]
    #[effects()]
    #[allow(clippy::too_many_arguments)]
    pub fn split_row<'gc>(
        _ctx: Ctx<'gc>,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        gap: f64,
        sizes: Vec<f64>,
    ) -> Result<Vec<Rect>, RtErr> {
        split(false, x, y, w, h, gap, &sizes).map_err(bad)
    }

    /// `layout::split_col(x, y, w, h, gap, sizes)`, `split_row` vertically.
    #[native]
    #[effects()]
    #[allow(clippy::too_many_arguments)]
    pub fn split_col<'gc>(
        _ctx: Ctx<'gc>,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        gap: f64,
        sizes: Vec<f64>,
    ) -> Result<Vec<Rect>, RtErr> {
        split(true, x, y, w, h, gap, &sizes).map_err(bad)
    }

    /// `layout::reset()`, drop every node in the arena. Call before
    /// rebuilding a frame's tree; handles from before the reset die.
    #[native]
    #[effects()]
    pub fn reset<'gc>(ctx: Ctx<'gc>) {
        io(ctx).arena.borrow_mut().reset();
    }
}

/// Register `layout::LNode`/`layout::Rect` and the `layout::*` fns.
pub fn install<'gc>(api: &mut Api<'_, 'gc>) {
    let mut l = api.module("layout");
    l.add_adt::<LNode>();
    l.add_adt::<Rect>();
    l.add(fns::leaf);
    l.add(fns::flex);
    l.add(fns::row);
    l.add(fns::column);
    l.add(fns::pad);
    l.add(fns::named);
    l.add(fns::grow);
    l.add(fns::compute);
    l.add(fns::split_row);
    l.add(fns::split_col);
    l.add(fns::reset);
}
