//! Declarative dragging for livelits. The host side of the `Drag` pact in
//! `img.mimas`, after Horowitz, Blinn & Heer, *Declarative Dragging*
//! (UIST 2026, <https://declarative-dragging.github.io/>).
//!
//! A pointer-down on a `Poke` region of a binding's picture opens a
//! [`DragSession`]: the page is recompiled with two injected `let`s that ask
//! the binding where the drag may end (`name.drag(ev)`) and draw every one
//! of those states (`drag_frames`). The session reads the picture of each
//! drop state and where the grabbed region lands in it, that position is
//! the state's drop zone. The host runs the gesture from those (snapping,
//! floating, sliding between drawn states, all in the app), and asks back
//! only for two things: a `Vary` leaf's picture at a parameter point
//! ([`DragSession::vary`], a derivative-free search that puts the region
//! under the pointer), and the dropped state's literal ([`DragSession::drop`]),
//! which replaces the `let`'s right-hand side exactly as `respond_source`
//! would.
// r[impl program.livelit.drag]

use crate::{
    env_vm_tail, let_rhs, walk_image, with_probe_budget, ArgVal, DrawPrim, Inspect,
    LivePrim, RespondOut,
};
use lina::vm::SceneResult;
use serde_json::{json, Value};

/// The grabbed region's rectangle in a drawn state (the drop zone the state
/// offers) plus how many prims after the `poke` prim are its children (what
/// floats with the pointer). `tf` is the covering `Tf` bracket's composed
/// affine when the region sits inside a `Pose`/`push_tf`, `None` at top
/// level — the rect is in local space, `tf` maps it to picture space.
#[derive(Debug, Clone, PartialEq)]
pub struct PokeRect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    /// Index of the `poke` prim in the leaf's prims.
    pub at: usize,
    pub n: usize,
    /// Composed covering affine `[a,b,c,d,e,f]`, `Tf` brackets the poke
    /// sits inside. Local point `p` lands at `tf·p`.
    pub tf: Option<[f64; 6]>,
}

/// One drawn drop state. `text` is the state's literal (what a drop on it
/// writes back); `poke` is where the grabbed region sits in it. `None` when
/// the state draws no region of that name, which makes it unreachable.
#[derive(Debug, Clone)]
pub struct DragLeaf {
    pub vary: Option<VaryLeaf>,
    pub prims: Vec<LivePrim>,
    pub poke: Option<PokeRect>,
    pub text: Option<String>,
}

/// A `Vary` leaf's numbers: index among the spec's `Vary` leaves (what
/// `DragSess.probe` counts by), where they start, and their box.
#[derive(Debug, Clone)]
pub struct VaryLeaf {
    pub index: usize,
    pub at: Vec<f64>,
    pub lo: Vec<f64>,
    pub hi: Vec<f64>,
}

/// What `drag_start` hands the host: the spec's shape as JSON (`{op, …}`
/// nodes whose leaves carry an index into `leaves`), the drawn leaves, and
/// the `let`-RHS span (bytes) a drop rewrites.
#[derive(Debug)]
pub struct DragStart {
    pub spec: Value,
    pub leaves: Vec<DragLeaf>,
    pub span: (usize, usize),
}

/// A drag in flight: the vm the states were drawn in, kept so a `Vary`
/// leaf can be re-drawn at any parameter point without recompiling.
pub struct DragSession {
    vm: lina::Vm,
    on: String,
    span: (usize, usize),
    leaves: Vec<DragLeaf>,
    /// The last solved parameters per `Vary` leaf, the next frame's warm
    /// start, and what `drop` writes.
    solved: Vec<Option<Vec<f64>>>,
    /// The state fields' units, for the dropped literal.
    units: crate::FieldUnits,
}

/// The leaf a `Vary` solve settled on: its parameters, picture and region.
#[derive(Debug)]
pub struct VaryOut {
    pub p: Vec<f64>,
    pub prims: Vec<LivePrim>,
    pub poke: Option<PokeRect>,
}

const NAME: &str = "__drag";
const FRAMES: &str = "__drag_frames";
/// Nodes `inspect_literal` may walk for the frames tree. Every drop state's
/// picture lives in it, so it is the big one.
const FRAMES_BUDGET: usize = 2_000_000;
/// Draws one `Vary` solve may spend per pointer frame.
const VARY_EVALS: usize = 48;

/// Open a drag on `name`'s region `on`: recompile `source` with the session's
/// `let`s, draw every drop state, and measure the region in each. `fields`
/// is the pointer-down `LitEv` (`on`, `kind`, `x`, `y`, `dx`, `dy`) plus
/// `bake`. The same refusal as `respond_source` guards a computed `let`.
/// Errors are honest strings: no `drag` on the type, a `let` that isn't a
/// plain binding, a spec that compiles but draws nothing.
pub fn drag_start(
    source: &str,
    name: &str,
    fields: &[(String, ArgVal)],
) -> Result<(DragSession, DragStart), String> {
    let field = |k: &str| fields.iter().find(|(n, _)| n == k).map(|(_, v)| v);
    let on = match field("on") {
        Some(ArgVal::Str(s)) => s.clone(),
        _ => return Err("a drag needs the region it starts on".into()),
    };
    let bake = matches!(field("bake"), Some(ArgVal::Bool(true)));
    let (span, literal) =
        let_rhs(source, name).ok_or_else(|| format!("`{name}` isn't a plain `let {name} = …` to write back to"))?;
    if !literal && !bake {
        let rhs = &source[span.0..span.1];
        let shown: String = rhs.chars().take(40).collect();
        let shown = if shown.len() < rhs.len() {
            format!("{shown}…")
        } else {
            shown
        };
        return Err(format!(
            "`{name}` is computed (`{shown}`) — a drag would bake it to data; shift-drag to flatten it"
        ));
    }
    // The session's statements, in the page's own namespace: ask where the
    // drag may end, then draw every state. `px` literals keep the event's
    // fields checked the way `respond`'s host-built `LitEv` is.
    // Through the `Drag` pact when a type keeps its own `drag` beside the
    // impl (`pact_key`), else by name.
    // r[impl page.host-pacts.dispatch]
    let ev = lit_ev_source(fields, Some("Down"));
    let tail = |call: &str| {
        format!("\nlet {NAME} = DragSess {{ spec = {call} }}\nlet {FRAMES} = drag_frames({NAME}.spec)\n")
    };
    let (vm, _body, fault) = env_vm_tail(source, &tail(&format!("{name}.drag({ev})")), true).map_err(|e| {
        // the injected tail is what fails when the type has no `drag`
        if e.contains("drag") || e.contains(NAME) || e.contains("DragSess") {
            format!("`{name}` has no `drag(self, ev)` to ask")
        } else {
            e
        }
    })?;
    let (mut vm, fault) = match crate::pact_key(&vm, "Drag", "drag")
        .and_then(|_| env_vm_tail(source, &tail(&format!("Drag::drag({name}, {ev})")), true).ok())
    {
        Some((via, _, f)) => (via, f),
        None => (vm, fault),
    };
    if let Some(f) = fault.first() {
        return Err(format!("drag: {}", f.text.lines().next().unwrap_or("")));
    }
    let frames = vm
        .local_inspect_literal(FRAMES, FRAMES_BUDGET)
        .ok_or_else(|| format!("`{name}.drag` returned nothing to draw"))?;
    let mut leaves = Vec::new();
    let mut vary_count = 0usize;
    // each state field's unit, so a drop writes `x = 10.0px` back
    let units = crate::field_units(&mut vm, FRAMES);
    let spec = spec_json(&frames, &on, &mut leaves, &mut vary_count, &units)?;
    if leaves.is_empty() {
        return Err(format!("`{name}.drag` names no state the drag could end in"));
    }
    let solved = leaves
        .iter()
        .map(|l| l.vary.as_ref().map(|v| v.at.clone()))
        .collect();
    let session = DragSession {
        vm,
        on,
        span,
        leaves: leaves.clone(),
        solved,
        units,
    };
    Ok((session, DragStart { spec, leaves, span }))
}

/// A `LitEv` literal in Nina source from the host's field bag (`on`,
/// `kind`, `x`, `y`, `dx`, `dy`): the web's `"down"`/`"drag"`/`"up"`
/// becomes the `Gesture` variant, and `px` literals keep the fields
/// checked. `kind` forces the variant (a drag always starts on `Down`).
// r[impl program.livelit.gesture]
pub(crate) fn lit_ev_source(fields: &[(String, ArgVal)], kind: Option<&str>) -> String {
    let field = |k: &str| fields.iter().find(|(n, _)| n == k).map(|(_, v)| v);
    let num = |k: &str| match field(k) {
        Some(ArgVal::Float(f)) => *f,
        Some(ArgVal::Int(i)) => *i as f64,
        _ => 0.0,
    };
    let on = match field("on") {
        Some(ArgVal::Str(s)) => s.as_str(),
        _ => "",
    };
    let kind = kind.unwrap_or(match field("kind") {
        Some(ArgVal::Str(s)) if s == "drag" => "Drag",
        Some(ArgVal::Str(s)) if s == "up" => "Up",
        Some(ArgVal::Str(s)) if s == "key" => "Key",
        _ => "Down",
    });
    let key = match field("key") {
        Some(ArgVal::Str(s)) => s.as_str(),
        _ => "",
    };
    // r[impl program.livelit.key]
    format!(
        "LitEv {{ on = {}, kind = Gesture::{kind}, x = {}px, y = {}px, dx = {}px, dy = {}px, key = {} }}",
        crate::repr_str(on),
        fmt_px(num("x")),
        fmt_px(num("y")),
        fmt_px(num("dx")),
        fmt_px(num("dy")),
        crate::repr_str(key),
    )
}

fn fmt_px(v: f64) -> String {
    let s = format!("{v:?}");
    if s.contains(['.', 'e', 'E']) {
        s
    } else {
        format!("{s}.0")
    }
}

/// The frames tree (`DragSpec<DragFrame<T>>` as inspected) to the host's
/// JSON shape, collecting each drawn leaf. Variants spell as
/// `DragSpec::To` etc.; a tuple variant's fields are `"0"`, `"1"`.
fn spec_json(
    v: &Inspect,
    on: &str,
    leaves: &mut Vec<DragLeaf>,
    vary_count: &mut usize,
    units: &crate::FieldUnits,
) -> Result<Value, String> {
    let Inspect::Instance {
        type_name, fields, ..
    } = v
    else {
        return Err(format!("a drag spec was {}", short(v)));
    };
    let field = |k: &str| fields.iter().find(|(n, _)| n == k).map(|(_, v)| v);
    let kids = |k: &str, leaves: &mut Vec<DragLeaf>, vary_count: &mut usize| -> Result<Vec<Value>, String> {
        match field(k) {
            Some(Inspect::Array(xs)) => xs
                .iter()
                .map(|x| spec_json(x, on, leaves, vary_count, units))
                .collect(),
            other => Err(format!(
                "a drag spec's list was {}",
                other.map(short).unwrap_or_default()
            )),
        }
    };
    let px = |k: &str| match field(k) {
        Some(Inspect::Float(f)) => *f,
        Some(Inspect::Int(i)) => *i as f64,
        _ => 0.0,
    };
    let variant = type_name.rsplit("::").next().unwrap_or(type_name.as_str());
    Ok(match variant {
        "To" => {
            let frame = field("0").ok_or("an empty `To`")?;
            leaves.push(leaf_of(frame, on, None, units)?);
            json!({ "op": "to", "leaf": leaves.len() - 1 })
        }
        "Closest" => json!({ "op": "closest", "kids": kids("0", leaves, vary_count)? }),
        "Between" => json!({ "op": "between", "kids": kids("0", leaves, vary_count)? }),
        "Vary" => {
            let frame = field("from").ok_or("a `Vary` with no `from`")?;
            let nums = |k: &str| -> Vec<f64> {
                match field(k) {
                    Some(Inspect::Array(xs)) => xs
                        .iter()
                        .filter_map(|x| match x {
                            Inspect::Float(f) => Some(*f),
                            Inspect::Int(i) => Some(*i as f64),
                            _ => None,
                        })
                        .collect(),
                    _ => vec![],
                }
            };
            let at = nums("at");
            if at.is_empty() || at.len() > 3 {
                return Err(format!("a `Vary` varies 1 to 3 numbers, not {}", at.len()));
            }
            let lo = nums("lo");
            let hi = nums("hi");
            if lo.len() != at.len() || hi.len() != at.len() {
                return Err("a `Vary`'s `lo` and `hi` must match its `at`".into());
            }
            let vary = VaryLeaf {
                index: *vary_count,
                at,
                lo,
                hi,
            };
            *vary_count += 1;
            leaves.push(leaf_of(frame, on, Some(vary), units)?);
            json!({ "op": "vary", "leaf": leaves.len() - 1 })
        }
        "Floating" => {
            let kid = field("0").ok_or("an empty `Floating`")?;
            json!({ "op": "floating", "kid": spec_json(kid, on, leaves, vary_count, units)? })
        }
        "WhenFar" => {
            let near = field("near").ok_or("a `WhenFar` with no `near`")?;
            let far = field("far").ok_or("a `WhenFar` with no `far`")?;
            json!({
                "op": "whenfar",
                "near": spec_json(near, on, leaves, vary_count, units)?,
                "far": spec_json(far, on, leaves, vary_count, units)?,
                "px": px("px"),
            })
        }
        "Snap" => {
            let kid = field("0").ok_or("an empty `Snap`")?;
            json!({ "op": "snap", "kid": spec_json(kid, on, leaves, vary_count, units)?, "px": px("1") })
        }
        other => return Err(format!("`{other}` isn't a drag spec")),
    })
}

/// A `DragFrame { state, img }` drawn into a leaf: its prims, the grabbed
/// region's rect in them, and the state's literal.
fn leaf_of(frame: &Inspect, on: &str, vary: Option<VaryLeaf>, units: &crate::FieldUnits) -> Result<DragLeaf, String> {
    let Inspect::Instance { fields, .. } = frame else {
        return Err(format!("a drop state was {}", short(frame)));
    };
    let field = |k: &str| fields.iter().find(|(n, _)| n == k).map(|(_, v)| v);
    let state = field("state").ok_or("a drop state with no `state`")?;
    let img = field("img").ok_or("a drop state with no `img`")?;
    let mut prims = Vec::new();
    walk_image(img, 0.0, 0.0, &mut prims);
    let poke = poke_of(&prims, on);
    Ok(DragLeaf {
        vary,
        text: crate::repr_units(state, units),
        prims,
        poke,
    })
}

/// Where region `on` sits in `prims`: the last `poke` of that name (the one
/// a nested region would win a hit on), as a rect plus its children count
/// and the composed affine of any `Tf` brackets covering it.
pub fn poke_of(prims: &[LivePrim], on: &str) -> Option<PokeRect> {
    // (exclusive end index, composed matrix) — deepest last.
    let mut tfs: Vec<(usize, [f64; 6])> = Vec::new();
    let mut found = None;
    for (i, lp) in prims.iter().enumerate() {
        while tfs.last().is_some_and(|(end, _)| i >= *end) {
            tfs.pop();
        }
        match &lp.prim {
            DrawPrim::Tf { m, n } => {
                let cur = tfs
                    .last()
                    .map(|(_, c)| *c)
                    .unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
                tfs.push((i + n + 1, crate::mat_mul(cur, *m)));
            }
            DrawPrim::Poke {
                x,
                y,
                w,
                h,
                on: name,
                n,
            } if name == on => {
                found = Some(PokeRect {
                    x: *x,
                    y: *y,
                    w: *w,
                    h: *h,
                    at: i,
                    n: *n,
                    tf: tfs.last().map(|(_, m)| *m),
                });
            }
            _ => {}
        }
    }
    found
}

fn short(v: &Inspect) -> String {
    let s = format!("{v:?}");
    s.chars().take(60).collect()
}

impl DragSession {
    pub fn leaves(&self) -> &[DragLeaf] {
        &self.leaves
    }

    /// Draw `Vary` leaf `leaf` at parameters `p` through `DragSess.probe`.
    fn probe(&mut self, index: usize, p: &[f64]) -> Option<(Vec<LivePrim>, Option<PokeRect>)> {
        let fields = vary_fields(index, p);
        let on = self.on.clone();
        let img = with_probe_budget(&mut self.vm, |vm| {
            vm.resolve_for_call(NAME, "probe", &fields)
        })?;
        let mut prims = Vec::new();
        walk_image(&img, 0.0, 0.0, &mut prims);
        let poke = poke_of(&prims, &on);
        Some((prims, poke))
    }

    /// Steer `Vary` leaf `leaf`'s numbers so the grabbed region's centre
    /// lands on `(tx, ty)` (picture coordinates): a bounded Nelder–Mead from
    /// the last solve, at most [`VARY_EVALS`] draws. Returns the best point
    /// seen with its picture, the preview for this pointer frame.
    // r[impl program.livelit.drag.vary]
    pub fn vary(&mut self, leaf: usize, tx: f64, ty: f64) -> Result<VaryOut, String> {
        let l = self.leaves.get(leaf).ok_or("no such leaf")?;
        let v = l.vary.clone().ok_or("not a `Vary` leaf")?;
        let dims = v.at.len();
        let start = self.solved[leaf].clone().unwrap_or_else(|| v.at.clone());
        let mut search = Search {
            leaf: v.clone(),
            target: (tx, ty),
            evals: 0,
            best: None,
        };
        // initial simplex: the warm start plus one step along each axis,
        // sized to the box
        let mut simplex: Vec<(f64, Vec<f64>)> = Vec::with_capacity(dims + 1);
        let p0 = search.clamp(start);
        let c0 = search.cost(self, &p0);
        simplex.push((c0, p0.clone()));
        for k in 0..dims {
            let span = (v.hi[k] - v.lo[k]).abs().max(1e-9);
            let mut p = p0.clone();
            p[k] += if p[k] + span * 0.1 <= v.hi[k] {
                span * 0.1
            } else {
                -span * 0.1
            };
            let p = search.clamp(p);
            let c = search.cost(self, &p);
            simplex.push((c, p));
        }
        while search.evals < VARY_EVALS {
            simplex.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            if simplex[0].0 <= 0.25 {
                break; // within half a pixel
            }
            let n = simplex.len();
            let worst = simplex[n - 1].clone();
            let mut centroid = vec![0.0; dims];
            for (_, p) in &simplex[..n - 1] {
                for k in 0..dims {
                    centroid[k] += p[k] / (n - 1) as f64;
                }
            }
            let along = |t: f64| -> Vec<f64> {
                (0..dims)
                    .map(|k| centroid[k] + t * (worst.1[k] - centroid[k]))
                    .collect()
            };
            let reflected = search.clamp(along(-1.0));
            let cr = search.cost(self, &reflected);
            if cr < simplex[0].0 {
                let expanded = search.clamp(along(-2.0));
                let ce = search.cost(self, &expanded);
                simplex[n - 1] = if ce < cr {
                    (ce, expanded)
                } else {
                    (cr, reflected)
                };
            } else if cr < simplex[n - 2].0 {
                simplex[n - 1] = (cr, reflected);
            } else {
                let contracted = search.clamp(along(0.5));
                let cc = search.cost(self, &contracted);
                if cc < worst.0 {
                    simplex[n - 1] = (cc, contracted);
                } else {
                    // shrink toward the best
                    let best_p = simplex[0].1.clone();
                    for i in 1..n {
                        let p = search.clamp(
                            (0..dims)
                                .map(|k| best_p[k] + 0.5 * (simplex[i].1[k] - best_p[k]))
                                .collect(),
                        );
                        let c = search.cost(self, &p);
                        simplex[i] = (c, p);
                    }
                }
            }
            if simplex.iter().all(|(c, _)| !c.is_finite()) {
                break;
            }
        }
        let (_, p, prims, poke) = search.best.ok_or("the region never drew")?;
        self.solved[leaf] = Some(p.clone());
        Ok(VaryOut { p, prims, poke })
    }

    /// The drop: the state leaf `leaf` holds (a `Vary` leaf at its last
    /// solve) as the literal that replaces the `let`'s right-hand side.
    // r[impl program.livelit.drag.drop]
    pub fn drop(&mut self, leaf: usize) -> Result<RespondOut, String> {
        let l = self.leaves.get(leaf).ok_or("no such leaf")?;
        let text = match (&l.vary, &self.solved[leaf]) {
            (Some(v), Some(p)) => {
                let fields = vary_fields(v.index, p);
                let state = with_probe_budget(&mut self.vm, |vm| vm.resolve_for_call(NAME, "at", &fields))
                    .ok_or("the varied state couldn't be built")?;
                crate::repr_units(&state, &self.units).ok_or("the varied state has no literal form")?
            }
            _ => l
                .text
                .clone()
                .ok_or("the dropped state has no literal form")?,
        };
        Ok(RespondOut {
            text,
            span: self.span,
            fx: Vec::new(),
        })
    }
}

/// One `Vary` solve's running state: the leaf's box, the point to reach,
/// draws spent, and the best point seen with its picture.
struct Search {
    leaf: VaryLeaf,
    target: (f64, f64),
    evals: usize,
    best: Option<(f64, Vec<f64>, Vec<LivePrim>, Option<PokeRect>)>,
}

impl Search {
    fn clamp(&self, mut p: Vec<f64>) -> Vec<f64> {
        for k in 0..p.len().min(self.leaf.lo.len()) {
            p[k] = p[k].max(self.leaf.lo[k]).min(self.leaf.hi[k]);
        }
        p
    }

    /// Squared distance from the region's centre at `p` to the target —
    /// infinite when the region doesn't draw there. Remembers the best.
    fn cost(&mut self, session: &mut DragSession, p: &Vec<f64>) -> f64 {
        self.evals += 1;
        let Some((prims, poke)) = session.probe(self.leaf.index, p) else {
            return f64::INFINITY;
        };
        let d = match &poke {
            Some(h) => {
                // target is picture-space: the centre maps through the
                // region's covering affine when it sits in a bracket.
                let (cx, cy) = h
                    .tf
                    .map(|m| crate::mat_pt(m, h.x + h.w / 2.0, h.y + h.h / 2.0))
                    .unwrap_or((h.x + h.w / 2.0, h.y + h.h / 2.0));
                (cx - self.target.0).powi(2) + (cy - self.target.1).powi(2)
            }
            None => f64::INFINITY,
        };
        if self.best.as_ref().is_none_or(|b| d < b.0) {
            self.best = Some((d, p.clone(), prims, poke));
        }
        d
    }
}

impl std::fmt::Debug for DragSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DragSession")
            .field("on", &self.on)
            .field("span", &self.span)
            .field("leaves", &self.leaves.len())
            .finish()
    }
}

/// The `VaryQ` a probe passes: leaf index plus up to three numbers.
fn vary_fields(index: usize, p: &[f64]) -> Vec<(&'static str, ArgVal)> {
    vec![
        ("i", ArgVal::Int(index as i64)),
        ("p0", ArgVal::Float(p.first().copied().unwrap_or(0.0))),
        ("p1", ArgVal::Float(p.get(1).copied().unwrap_or(0.0))),
        ("p2", ArgVal::Float(p.get(2).copied().unwrap_or(0.0))),
    ]
}

#[allow(dead_code)]
fn _scene(_: SceneResult) {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{live_page, splice_includes};

    fn ev(on: &str, x: f64, y: f64, bake: bool) -> Vec<(String, ArgVal)> {
        let mut v: Vec<(String, ArgVal)> = vec![
            ("on".into(), ArgVal::Str(on.into())),
            ("kind".into(), ArgVal::Str("down".into())),
            ("x".into(), ArgVal::Float(x)),
            ("y".into(), ArgVal::Float(y)),
            ("dx".into(), ArgVal::Float(0.0)),
            ("dy".into(), ArgVal::Float(0.0)),
        ];
        if bake {
            v.push(("bake".into(), ArgVal::Bool(true)));
        }
        v
    }

    /// The card hand: dragging card 2 offers the five orders the hand can
    /// take with it moved, each drawn with the card's region where it lands;
    /// dropping on the first puts it first.
    // r[verify program.livelit.drag]
    // r[verify program.livelit.drag.drop]
    #[test]
    fn hand_drag_offers_every_order() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
        let own = std::fs::read_to_string(dir.join("cards.lina")).unwrap();
        let src = splice_includes(&own, crate::shipped::resolver()).unwrap();
        // `hand` is computed: the same refusal as a click, until `bake`
        let refused = drag_start(&src, "hand", &ev("c3s", 80.0, 10.0, false)).unwrap_err();
        assert!(refused.contains("is computed"), "{refused}");
        let (mut session, out) = drag_start(&src, "hand", &ev("c3s", 80.0, 10.0, true)).unwrap();
        assert_eq!(&src[out.span.0..out.span.1], "deal(deck(), 5)");
        assert_eq!(out.spec["op"], "snap", "{}", out.spec);
        assert_eq!(out.spec["kid"]["op"], "floating");
        assert_eq!(out.spec["kid"]["kid"]["op"], "closest");
        assert_eq!(out.leaves.len(), 5, "one drop state per slot");
        // every state draws the dragged card somewhere, at a distinct slot
        let mut xs: Vec<f64> = out
            .leaves
            .iter()
            .map(|l| l.poke.as_ref().expect("c2 drawn in every state").x)
            .collect();
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        xs.dedup();
        assert_eq!(xs.len(), 5, "{xs:?}");
        // the region knows its children (the card's prims follow it)
        assert!(out.leaves[0].poke.as_ref().unwrap().n >= 2);
        assert!(out.leaves.iter().all(|l| {
            l.text
                .as_deref()
                .is_some_and(|t| t.starts_with("Hand { cards = ["))
        }));
        // drop on the first slot: the baked hand leads with what was card 2
        let env0 = live_page(&src, true, None).unwrap().env;
        assert_eq!(nth_rank(&env0, 2), 3, "card 2 of a fresh deal is the 3 of spades");
        let r = session.drop(0).unwrap();
        assert!(
            r.text
                .starts_with("Hand { cards = [Card { rank = 3, suit = Suit::Spades"),
            "{}",
            r.text
        );
        let baked = format!("{}{}{}", &src[..r.span.0], r.text, &src[r.span.1..]);
        let env = live_page(&baked, true, None).unwrap().env;
        assert_eq!(nth_rank(&env, 0), 3);
        assert_eq!(nth_rank(&env, 1), 1, "the ace slides to second");
    }

    fn nth_rank(env: &[(String, Inspect)], i: usize) -> i64 {
        let hand = env.iter().find(|(n, _)| n == "hand").map(|(_, v)| v).unwrap();
        let Inspect::Instance { fields, .. } = hand else { panic!("{hand:?}") };
        let Some(Inspect::Array(cards)) = fields.iter().find(|(n, _)| n == "cards").map(|(_, v)| v) else { panic!() };
        let Inspect::Instance { fields, .. } = &cards[i] else { panic!() };
        let Some(Inspect::Int(r)) = fields.iter().find(|(n, _)| n == "rank").map(|(_, v)| v) else { panic!() };
        *r
    }

    const DOT: &str = r##"use "img";
struct Dot { x: float, y: float }
impl Draw for Dot {
    fn draw(self) -> [Img] {
        [Img::Poke { on = "d", at = (0.0px, 0.0px), children = [Img::Rect { x = self.x * 1.0px, y = self.y * 1.0px, w = 10.0px, h = 10.0px, fill = "#f00", stroke = "", stroke_w = 0.0px }] }]
    }
}
impl Drag for Dot {
    fn drag(self, ev: LitEv) -> DragSpec<Dot> {
        DragSpec::Vary { from = self, on = ev.on, at = [self.x, self.y], lo = [0.0, 0.0], hi = [100.0, 100.0] }
    }
    fn vary(self, v: VaryAt) -> Dot { Dot { x = v.p[0], y = v.p[1] } }
}
let d = Dot { x = 10.0, y = 10.0 }
"##;

    /// A `Vary` leaf: the solve puts the region's centre under the target
    /// (within the box), and the drop writes the varied state's literal.
    // r[verify program.livelit.drag.vary]
    #[test]
    fn vary_solves_for_the_pointer() {
        let src = splice_includes(DOT, crate::shipped::resolver()).unwrap();
        let (mut session, out) = drag_start(&src, "d", &ev("d", 15.0, 15.0, false)).unwrap();
        assert_eq!(out.spec["op"], "vary");
        let v = out.leaves[0].vary.as_ref().unwrap();
        assert_eq!(v.at, vec![10.0, 10.0]);
        let poke = out.leaves[0].poke.as_ref().unwrap();
        assert_eq!((poke.x, poke.y, poke.w, poke.h), (10.0, 10.0, 10.0, 10.0));
        // the region's centre is (x + 5, y + 5): a target of (60, 70) wants (55, 65)
        let o = session.vary(0, 60.0, 70.0).unwrap();
        assert!((o.p[0] - 55.0).abs() < 1.0 && (o.p[1] - 65.0).abs() < 1.0, "{:?}", o.p);
        let h = o.poke.unwrap();
        assert!((h.x + 5.0 - 60.0).abs() < 1.0, "{h:?}");
        // the box holds: a target past the edge clamps to it
        let o = session.vary(0, 500.0, 500.0).unwrap();
        assert!((o.p[0] - 100.0).abs() < 1e-6 && (o.p[1] - 100.0).abs() < 1e-6, "{:?}", o.p);
        let r = session.drop(0).unwrap();
        assert_eq!(&src[r.span.0..r.span.1], "Dot { x = 10.0, y = 10.0 }");
        assert!(r.text.starts_with("Dot { x = 100.0"), "{}", r.text);
    }

    /// A type without `drag` declines honestly, so the host can fall back
    /// to `respond`.
    #[test]
    fn no_drag_is_an_honest_error() {
        let src = splice_includes("use \"img\";\nstruct P { x: float }\nlet p = P { x = 1.0 }\n", crate::shipped::resolver()).unwrap();
        let e = drag_start(&src, "p", &ev("d", 0.0, 0.0, false)).unwrap_err();
        assert!(e.contains("no `drag"), "{e}");
    }

    /// `poke_of` records the composed affine of the `Tf` brackets that
    /// cover the region, so the host can map its rect into picture
    /// space; an uncovered region carries none.
    #[test]
    // r[verify game.scene.tf]
    fn poke_of_carries_its_tf() {
        let prim = |p| LivePrim { prim: p, node: "t".into() };
        let prims = vec![
            prim(DrawPrim::Tf {
                m: crate::trs_affine(10.0, 0.0, std::f64::consts::FRAC_PI_2, 2.0),
                n: 2,
            }),
            prim(DrawPrim::Poke {
                x: 0.0,
                y: 0.0,
                w: 5.0,
                h: 5.0,
                on: "d".into(),
                n: 1,
            }),
            prim(DrawPrim::Rect {
                x: 0.0,
                y: 0.0,
                w: 5.0,
                h: 5.0,
                fill: None,
                stroke: None,
                hatch: None,
            }),
            prim(DrawPrim::Poke {
                x: 0.0,
                y: 0.0,
                w: 1.0,
                h: 1.0,
                on: "e".into(),
                n: 0,
            }),
        ];
        let p = poke_of(&prims, "d").unwrap();
        let m = p.tf.expect("a bracket-covered region carries its affine");
        // local centre (2.5,2.5) under T(10,0)·R(π/2)·S(2) → (5,5)
        let (x, y) = crate::mat_pt(m, 2.5, 2.5);
        assert!((x - 5.0).abs() < 1e-9 && (y - 5.0).abs() < 1e-9, "{x} {y}");
        assert!(poke_of(&prims, "e").unwrap().tf.is_none());
    }
}
