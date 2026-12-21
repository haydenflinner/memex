//! Selection-driven refactorings over a resolved page.
//!
//! `simplify_range` backs the selection popover's "Simplify": the selection
//! names two near-identical statement runs, the shared part moves into a
//! fresh `fn` above the enclosing one, and each clone's run becomes a call,
//! the differing expressions become parameters, captured locals pass by name,
//! and writes to locals come back as a tuple return.
//!
//! `bool_to_enum` is the sibling for `fn` signatures: a `bool` param whose
//! two cases deserve names becomes an enum param. A `match` bridge keeps the
//! body untouched, callers get their `true`/`false` rewritten.

use std::collections::HashSet;

use parse::{
    components::{Pat, PatKind},
    walk_expr, Ast, Expr, ExprKind, FStringPart, Ident, ItemKind, Literal, Match, Stmt, StmtKind,
};
use shared::{Located, Span};
use solve::{Resolutions, ResolvedDeclKind};

/// Replace `source[start..end]` with `text`. Byte offsets here, UTF-16 at
/// the wasm boundary.
#[derive(Debug, Clone)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

/// What "Simplify" computed for a selection.
#[derive(Debug)]
pub struct SimplifyPlan {
    /// The new `fn`'s whole text.
    pub fn_text: String,
    /// Byte offset the fn inserts at (line start of the enclosing item).
    pub insert_at: usize,
    /// One edit per clone, replaces that clone's shared run with the call.
    pub calls: Vec<Edit>,
    /// `(name, ty?, arg text per clone)`, the popover's preview.
    pub params: Vec<(String, Option<String>, Vec<String>)>,
    /// Suggested fn name, the popover's input starts here.
    pub name: String,
    /// One-line summary, e.g. `2 copies · 3 params · returns (b, v)`.
    pub summary: String,
}

/// What a bool→enum refactor writes.
#[derive(Debug)]
pub struct EnumPlan {
    pub edits: Vec<Edit>,
    /// Call sites rewired.
    pub callers: usize,
    /// Fn-name occurrences that weren't calls (passed by value, …), counted
    /// for the warning.
    pub skipped: usize,
    pub summary: String,
}

fn load(source: &str) -> Result<(Ast, Resolutions), String> {
    let terminated;
    let src: &str = if source.ends_with('\n') {
        source
    } else {
        terminated = format!("{source}\n");
        &terminated
    };
    let loaded = crate::symbols::with_library(|lib| solve::load_files([("page", src)], lib));
    if !loaded.errors.is_empty() {
        let msgs: Vec<String> = loaded.errors.iter().map(|e| e.to_string()).collect();
        return Err(format!("{} error(s): {}", msgs.len(), msgs.join("; ")));
    }
    let Some(ast) = loaded.asts.into_iter().next() else {
        return Err("nothing parsed".into());
    };
    Ok((ast, Resolutions::from(loaded.solver)))
}

fn span_of(x: &impl Located) -> Span {
    x.location().span
}

fn line_start(src: &str, at: usize) -> usize {
    src[..at].rfind('\n').map_or(0, |i| i + 1)
}

/// Leading whitespace of the line `at` sits on.
fn indent_of(src: &str, at: usize) -> String {
    let ls = line_start(src, at);
    src[ls..at]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect()
}

fn same_dec(a: &Ident, b: &Ident, res: &Resolutions) -> bool {
    match (res.node_decs.get(&a.id), res.node_decs.get(&b.id)) {
        (Some(x), Some(y)) => x == y,
        _ => false,
    }
}

// ---------------------------------------------------------------------------
// the differ
// ---------------------------------------------------------------------------

/// `e` can hoist into a call's arg text without its structure mattering: no
/// statements, no control flow. (An arg like `serve(x)` still evaluates at the
/// call site, which is where it already sat.)
fn leafable(e: &Expr) -> bool {
    match e.kind() {
        ExprKind::Ident(_)
        | ExprKind::Literal(
            Literal::True
            | Literal::False
            | Literal::Null
            | Literal::Unit
            | Literal::String(_)
            | Literal::Int(_)
            | Literal::Float(_)
            | Literal::Hex(_),
        ) => true,
        ExprKind::Access(a) => match a {
            parse::Access::Identity { .. } => true,
            parse::Access::Dot { left, .. } => leafable(left),
            parse::Access::DoubleColon { left, .. } => leafable(left),
            parse::Access::Square { left, key, .. } => leafable(left) && leafable(key),
        },
        ExprKind::Call(c) => leafable(&c.left) && c.arguments.iter().all(|a| leafable(&a.value)),
        ExprKind::Evaluation(x) => leafable(&x.left) && leafable(&x.right),
        ExprKind::Logical(x) => leafable(&x.left) && leafable(&x.right),
        ExprKind::Equality(x) => leafable(&x.left) && leafable(&x.right),
        ExprKind::Coalescence(x) => leafable(&x.left) && leafable(&x.right),
        ExprKind::In(x) => leafable(&x.left) && leafable(&x.right),
        ExprKind::Unary(x) => leafable(&x.right),
        ExprKind::Grouping(x) => leafable(&x.inner),
        ExprKind::Range(x) => leafable(&x.start) && leafable(&x.end),
        ExprKind::Propagate(x) => leafable(&x.expr),
        ExprKind::Unwrap(x) => leafable(&x.expr),
        ExprKind::Raise(x) => leafable(&x.value),
        ExprKind::FString(f) => f.parts.iter().all(|p| match p {
            FStringPart::Literal(_) => true,
            FStringPart::Expr(e) => leafable(e),
        }),
        ExprKind::Literal(Literal::Array(es) | Literal::Tuple(es)) => es.iter().all(leafable),
        ExprKind::Literal(Literal::Struct(s)) => {
            leafable(&s.name) && s.fields.iter().all(|(_, v)| leafable(v))
        }
        ExprKind::Literal(Literal::Record(fs)) => fs.iter().all(|(_, v)| leafable(v)),
        _ => false,
    }
}

/// Both sides differ but each is hoistable → one parameter slot.
fn leaf_pair(a: &Expr, b: &Expr) -> Option<Vec<(Span, Span)>> {
    (leafable(a) && leafable(b)).then(|| vec![(span_of(a), span_of(b))])
}

fn merge(mut a: Vec<(Span, Span)>, b: Vec<(Span, Span)>) -> Vec<(Span, Span)> {
    a.extend(b);
    a
}

/// Structurally identical modulo leaf diffs → the differing `(a, b)` spans.
/// `None`: incompatible. The pair can't merge.
fn cmp_expr(a: &Expr, b: &Expr, res: &Resolutions) -> Option<Vec<(Span, Span)>> {
    if a.to_string() == b.to_string() {
        return Some(vec![]);
    }
    Some(match (a.kind(), b.kind()) {
        (ExprKind::Ident(x), ExprKind::Ident(y)) => {
            if same_dec(x, y, res) {
                return Some(vec![]);
            }
            return leaf_pair(a, b);
        }
        (ExprKind::Call(x), ExprKind::Call(y)) => {
            if x.left.to_string() != y.left.to_string() || x.arguments.len() != y.arguments.len() {
                return leaf_pair(a, b);
            }
            let mut d = vec![];
            for (i, j) in x.arguments.iter().zip(&y.arguments) {
                if i.name.as_ref().map(|n| &n.lexeme) != j.name.as_ref().map(|n| &n.lexeme) {
                    return leaf_pair(a, b);
                }
                d = merge(d, cmp_expr(&i.value, &j.value, res)?);
            }
            d
        }
        (ExprKind::Evaluation(x), ExprKind::Evaluation(y)) => {
            if x.op != y.op {
                return leaf_pair(a, b);
            }
            merge(
                cmp_expr(&x.left, &y.left, res)?,
                cmp_expr(&x.right, &y.right, res)?,
            )
        }
        (ExprKind::Logical(x), ExprKind::Logical(y)) => {
            if x.op != y.op {
                return leaf_pair(a, b);
            }
            merge(
                cmp_expr(&x.left, &y.left, res)?,
                cmp_expr(&x.right, &y.right, res)?,
            )
        }
        (ExprKind::Equality(x), ExprKind::Equality(y)) => {
            if x.op != y.op {
                return leaf_pair(a, b);
            }
            merge(
                cmp_expr(&x.left, &y.left, res)?,
                cmp_expr(&x.right, &y.right, res)?,
            )
        }
        (ExprKind::Coalescence(x), ExprKind::Coalescence(y)) => merge(
            cmp_expr(&x.left, &y.left, res)?,
            cmp_expr(&x.right, &y.right, res)?,
        ),
        (ExprKind::In(x), ExprKind::In(y)) => merge(
            cmp_expr(&x.left, &y.left, res)?,
            cmp_expr(&x.right, &y.right, res)?,
        ),
        (ExprKind::Unary(x), ExprKind::Unary(y)) => {
            if format!("{:?}", x.op) != format!("{:?}", y.op) {
                return leaf_pair(a, b);
            }
            cmp_expr(&x.right, &y.right, res)?
        }
        (ExprKind::Grouping(x), ExprKind::Grouping(y)) => cmp_expr(&x.inner, &y.inner, res)?,
        (ExprKind::Range(x), ExprKind::Range(y)) => {
            if x.inclusive != y.inclusive {
                return leaf_pair(a, b);
            }
            merge(
                cmp_expr(&x.start, &y.start, res)?,
                cmp_expr(&x.end, &y.end, res)?,
            )
        }
        (ExprKind::If(x), ExprKind::If(y)) => {
            // whole-if merge: the cond may leaf-diff; both bodies must pair off
            if x.binding.is_some() || y.binding.is_some() {
                return None;
            }
            let mut d = cmp_expr(&x.condition, &y.condition, res)?;
            d = merge(d, cmp_block(&x.main_body, &y.main_body, res)?);
            match (&x.else_expr, &y.else_expr) {
                (None, None) => {}
                (Some(p), Some(q)) => d = merge(d, cmp_expr(p, q, res)?),
                _ => return None,
            }
            d
        }
        (ExprKind::Literal(Literal::Array(x)), ExprKind::Literal(Literal::Array(y)))
        | (ExprKind::Literal(Literal::Tuple(x)), ExprKind::Literal(Literal::Tuple(y))) => {
            if x.len() != y.len() {
                return leaf_pair(a, b);
            }
            let mut d = vec![];
            for (p, q) in x.iter().zip(y.iter()) {
                d = merge(d, cmp_expr(p, q, res)?);
            }
            d
        }
        _ => return leaf_pair(a, b),
    })
}

/// A statement slot: a real `Stmt`, or a block's `yielded_expr`, which sits
/// in statement position (a trailing `if …` with no `;`) but never parses as
/// a `Stmt`, so it needs the wrapper to participate in selection/diffing.
#[derive(Clone, Copy)]
enum Slot<'a> {
    S(&'a Stmt),
    E(&'a Expr),
}

fn slot_span(s: Slot) -> Span {
    match s {
        Slot::S(s) => span_of(s),
        Slot::E(e) => span_of(e),
    }
}

/// The expr of an expression-position slot (`Expr` stmt or yielded tail).
fn slot_expr<'a>(s: Slot<'a>) -> Option<&'a Expr> {
    match s {
        Slot::S(s) => match s.kind() {
            StmtKind::Expr(e) => Some(e),
            _ => None,
        },
        Slot::E(e) => Some(e),
    }
}

/// `if` of a slot whose expr is one (stmt or yielded).
fn slot_if<'a>(s: Slot<'a>) -> Option<&'a parse::expr::If> {
    match slot_expr(s)?.kind() {
        ExprKind::If(i) => Some(i),
        _ => None,
    }
}

/// A block's statement slots. Body stmts plus the yielded tail.
fn block_slots<'a>(b: &'a parse::expr::Block) -> Vec<Slot<'a>> {
    let mut v: Vec<Slot<'a>> = b.body.iter().map(Slot::S).collect();
    if let Some(e) = &b.yielded_expr {
        v.push(Slot::E(e));
    }
    v
}

/// Strict whole-block merge. Every slot pairs off, equal length.
fn cmp_block(a: &Expr, b: &Expr, res: &Resolutions) -> Option<Vec<(Span, Span)>> {
    let (ExprKind::Block(x), ExprKind::Block(y)) = (a.kind(), b.kind()) else {
        return None;
    };
    let (x, y) = (block_slots(x), block_slots(y));
    if x.len() != y.len() {
        return None;
    }
    let mut d = vec![];
    for (p, q) in x.iter().zip(&y) {
        d = merge(d, cmp_slot(*p, *q, res)?);
    }
    Some(d)
}

/// Slots mergeable *whole* → diff spans. `None` = kept at the call site.
fn cmp_slot(a: Slot, b: Slot, res: &Resolutions) -> Option<Vec<(Span, Span)>> {
    match (a, b) {
        (Slot::S(x), Slot::S(y)) => cmp_stmt(x, y, res),
        _ => match (slot_expr(a), slot_expr(b)) {
            (Some(x), Some(y)) => cmp_expr(x, y, res),
            _ => None,
        },
    }
}

/// Statements mergeable *whole* → diff spans. `None` = kept at the call site.
fn cmp_stmt(a: &Stmt, b: &Stmt, res: &Resolutions) -> Option<Vec<(Span, Span)>> {
    if a.to_string() == b.to_string() {
        return Some(vec![]);
    }
    match (a.kind(), b.kind()) {
        (StmtKind::Expr(x), StmtKind::Expr(y)) => cmp_expr(x, y, res),
        (StmtKind::Assignment(x), StmtKind::Assignment(y)) => {
            // the write target must be the same place, `s1 +=` vs `s2 +=`
            // is what stays behind
            if x.op != y.op || x.left.to_string() != y.left.to_string() {
                return None;
            }
            cmp_expr(&x.right, &y.right, res)
        }
        (StmtKind::Let(x), StmtKind::Let(y)) => {
            if x.left.to_string() != y.left.to_string()
                || x.else_branch.is_some()
                || y.else_branch.is_some()
            {
                return None;
            }
            cmp_expr(&x.right, &y.right, res)
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// selection → clone lists
// ---------------------------------------------------------------------------

/// Every stmt list directly inside `e`, `if` arms, loop bodies, bare blocks,
/// match arms, fn/closure bodies. (Visitor lifetimes don't let us collect
/// `&Vec<Stmt>`, so the kinds walk by hand.)
fn child_lists<'a>(e: &'a Expr, out: &mut Vec<Vec<Slot<'a>>>) {
    match e.kind() {
        ExprKind::Block(b) => {
            out.push(block_slots(b));
            if let Some(y) = &b.yielded_expr {
                child_lists(y, out);
            }
        }
        ExprKind::If(x) => {
            child_lists(&x.condition, out);
            child_lists(&x.main_body, out);
            if let Some(el) = &x.else_expr {
                child_lists(el, out);
            }
        }
        ExprKind::While(x) => {
            child_lists(&x.header, out);
            child_lists(&x.body, out);
        }
        ExprKind::For(x) => {
            child_lists(&x.iterator, out);
            child_lists(&x.body, out);
        }
        ExprKind::Loop(x) => child_lists(&x.body, out),
        ExprKind::Match(x) => {
            child_lists(&x.identity, out);
            for c in &x.cases {
                if let Some(g) = c.guard() {
                    child_lists(g, out);
                }
                child_lists(c.body(), out);
            }
        }
        ExprKind::Call(x) => {
            child_lists(&x.left, out);
            for a in &x.arguments {
                child_lists(&a.value, out);
            }
        }
        ExprKind::Evaluation(x) => {
            child_lists(&x.left, out);
            child_lists(&x.right, out);
        }
        ExprKind::Logical(x) => {
            child_lists(&x.left, out);
            child_lists(&x.right, out);
        }
        ExprKind::Equality(x) => {
            child_lists(&x.left, out);
            child_lists(&x.right, out);
        }
        ExprKind::Coalescence(x) => {
            child_lists(&x.left, out);
            child_lists(&x.right, out);
        }
        ExprKind::In(x) => {
            child_lists(&x.left, out);
            child_lists(&x.right, out);
        }
        ExprKind::Unary(x) => child_lists(&x.right, out),
        ExprKind::Grouping(x) => child_lists(&x.inner, out),
        ExprKind::Range(x) => {
            child_lists(&x.start, out);
            child_lists(&x.end, out);
        }
        ExprKind::Closure(x) => child_lists(&x.body, out),
        ExprKind::Collect(x) => child_lists(&x.value, out),
        ExprKind::Return(x) => {
            if let Some(v) = &x.value {
                child_lists(v, out);
            }
        }
        ExprKind::Raise(x) => child_lists(&x.value, out),
        ExprKind::Propagate(x) => child_lists(&x.expr, out),
        ExprKind::Unwrap(x) => child_lists(&x.expr, out),
        ExprKind::Absolve(x) => {
            child_lists(&x.left, out);
            child_lists(&x.handler, out);
        }
        ExprKind::Catch(x) => {
            child_lists(&x.body, out);
            child_lists(&x.handler, out);
        }
        ExprKind::Literal(Literal::Array(es) | Literal::Tuple(es)) => {
            for e in es {
                child_lists(e, out);
            }
        }
        ExprKind::Literal(Literal::Struct(s)) => {
            child_lists(&s.name, out);
            for (_, v) in &s.fields {
                child_lists(v, out);
            }
        }
        ExprKind::Literal(Literal::Record(fs)) => {
            for (_, v) in fs {
                child_lists(v, out);
            }
        }
        _ => {}
    }
}

fn slot_child_lists<'a>(s: Slot<'a>, out: &mut Vec<Vec<Slot<'a>>>) {
    match s {
        Slot::S(s) => stmt_child_lists(s, out),
        Slot::E(e) => child_lists(e, out),
    }
}

fn stmt_child_lists<'a>(s: &'a Stmt, out: &mut Vec<Vec<Slot<'a>>>) {
    match s.kind() {
        StmtKind::Let(x) => {
            child_lists(&x.right, out);
            if let Some(e) = &x.else_branch {
                child_lists(e, out);
            }
        }
        StmtKind::Assignment(x) => {
            child_lists(&x.left, out);
            child_lists(&x.right, out);
        }
        StmtKind::Expr(e) => child_lists(e, out),
        StmtKind::Item(i) => {
            if let ItemKind::Function(f) = i.kind() {
                child_lists(&f.body, out);
            }
        }
        StmtKind::Module(_) | StmtKind::Unit(_) | StmtKind::Needs(_) => {}
    }
}

/// A whole-selected `if`/`else` whose two arms are the clones.
fn arm_pair(s: Slot) -> Option<(Vec<Slot>, Vec<Slot>)> {
    let i = slot_if(s)?;
    let el = i.else_expr.as_ref()?;
    let (ExprKind::Block(t), ExprKind::Block(f)) = (i.main_body.kind(), el.kind()) else {
        return None;
    };
    Some((block_slots(t), block_slots(f)))
}

enum Pick<'a> {
    /// slots at one level, clone groups get carved from these
    List(Vec<Slot<'a>>),
    /// an if's two arms are the clone pair
    Pair(Vec<Slot<'a>>, Vec<Slot<'a>>),
}

/// The slot list the selection names: the overlapped members of the deepest
/// block containing the range (or the pair of arms under a whole-selected
/// `if`).
fn pick<'a>(slots: &[Slot<'a>], lo: usize, hi: usize) -> Option<Pick<'a>> {
    let hits: Vec<Slot> = slots
        .iter()
        .copied()
        .filter(|s| {
            let sp = slot_span(*s);
            sp.start < hi && sp.end > lo
        })
        .collect();
    match hits.len() {
        0 => None,
        1 => {
            let s = hits[0];
            let sp = slot_span(s);
            if lo <= sp.start && hi >= sp.end {
                if let Some((a, b)) = arm_pair(s) {
                    return Some(Pick::Pair(a, b));
                }
                return Some(Pick::List(vec![s]));
            }
            // the range pokes inside this slot, descend to a deeper block
            let mut lists = vec![];
            slot_child_lists(s, &mut lists);
            for l in lists {
                if let Some(p) = pick(&l, lo, hi) {
                    return Some(p);
                }
            }
            Some(Pick::List(vec![s]))
        }
        _ => Some(Pick::List(hits)),
    }
}

// ---------------------------------------------------------------------------
// extraction
// ---------------------------------------------------------------------------

/// One shared region between two clones: clone0's run slots are the fn body,
/// `calls` are the spans each clone replaces with the call, `diffs` pair the
/// leaf exprs that became params (clone0's span first).
struct Share<'a> {
    body: Vec<Slot<'a>>,
    calls: [Span; 2],
    diffs: Vec<(Span, Span)>,
}

/// A contiguous run of pairwise-mergeable slots. The longest such run wins;
/// the rest stay put. When each clone is a lone `if`, the run lives one level
/// down, inside their bodies.
fn shared_run<'a>(a: &[Slot<'a>], b: &[Slot<'a>], res: &Resolutions) -> Option<Share<'a>> {
    let mut best: Option<(usize, usize, usize, Vec<(Span, Span)>)> = None;
    for i in 0..a.len() {
        for j in 0..b.len() {
            let mut diffs = vec![];
            let mut len = 0;
            while i + len < a.len() && j + len < b.len() {
                let Some(d) = cmp_slot(a[i + len], b[j + len], res) else {
                    break;
                };
                diffs.extend(d);
                len += 1;
            }
            if len > 0 && best.as_ref().is_none_or(|x| len > x.2) {
                best = Some((i, j, len, diffs));
            }
        }
    }
    if let Some((i, j, len, diffs)) = best {
        let ca = Span::new(slot_span(a[i]).start, slot_span(a[i + len - 1]).end);
        let cb = Span::new(slot_span(b[j]).start, slot_span(b[j + len - 1]).end);
        return Some(Share {
            body: a[i..i + len].to_vec(),
            calls: [ca, cb],
            diffs,
        });
    }
    if a.len() == 1 && b.len() == 1 {
        if let (Some(fa), Some(fb)) = (slot_if(a[0]), slot_if(b[0])) {
            if let (ExprKind::Block(ba), ExprKind::Block(bb)) =
                (fa.main_body.kind(), fb.main_body.kind())
            {
                return shared_run(&block_slots(ba), &block_slots(bb), res);
            }
        }
    }
    None
}

/// Idents that are variable references. The tree walk also visits member
/// names (`b.y`'s `y`, `m::f`'s `f`, `T { f = v }`/dict keys), which resolve
/// to field decls and would masquerade as captured locals; skip those.
struct Refs {
    refs: Vec<(parse::NodeId, Span)>,
    skip: HashSet<parse::NodeId>,
}

impl Refs {
    fn under(e: &Expr) -> Self {
        let mut v = Refs {
            refs: vec![],
            skip: HashSet::new(),
        };
        walk_expr(e, &mut v);
        v
    }
    fn under_stmts(stmts: &[Stmt]) -> Self {
        let mut v = Refs {
            refs: vec![],
            skip: HashSet::new(),
        };
        parse::walk_stmts(stmts, &mut v);
        v
    }
}

impl parse::Visitor for Refs {
    fn ident(&mut self, i: &Ident) {
        if !self.skip.contains(&i.id) {
            self.refs.push((i.id, i.location.span));
        }
    }
    fn expr(&mut self, e: &Expr) {
        // runs before descent, so the names are skipped when reached
        match e.kind() {
            ExprKind::Access(parse::Access::Dot { right, .. }) => {
                if let ExprKind::Ident(i) = right.kind() {
                    self.skip.insert(i.id);
                }
            }
            ExprKind::Access(
                parse::Access::DoubleColon { right, .. } | parse::Access::Identity { right, .. },
            ) => {
                self.skip.insert(right.id);
            }
            ExprKind::Literal(Literal::Record(fs)) => {
                for (k, _) in fs {
                    self.skip.insert(k.id);
                }
            }
            ExprKind::Literal(Literal::Struct(s)) => {
                for (k, _) in &s.fields {
                    if let parse::FieldKey::Ident(k) = k {
                        self.skip.insert(k.id);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Variable-reference idents under `e` as `(node, span)`.
fn idents_in(e: &Expr) -> Vec<(parse::NodeId, Span)> {
    Refs::under(e).refs
}

/// Idents a pattern binds — `(a, (b, c))` yields all three.
fn pat_leaves(p: &Pat, out: &mut Vec<(parse::NodeId, Span)>) {
    match p.kind() {
        PatKind::Ident(i) => out.push((i.id, i.location.span)),
        PatKind::Tuple(ps) | PatKind::TupleVariant(_, ps) | PatKind::Or(ps) => {
            for p in ps {
                pat_leaves(p, out);
            }
        }
        PatKind::Struct(_, fs) => {
            for p in fs.values() {
                pat_leaves(p, out);
            }
        }
        PatKind::NullBind(p) => pat_leaves(p, out),
        _ => {}
    }
}

/// The leftmost ident under an assignment target, `w.s1 = …` writes `w`.
fn write_root(e: &Expr) -> Option<&Ident> {
    match e.kind() {
        ExprKind::Ident(i) => Some(i),
        ExprKind::Access(parse::Access::Dot { left, .. })
        | ExprKind::Access(parse::Access::Square { left, .. }) => write_root(left),
        _ => None,
    }
}

/// A decl's identity for our purposes. Its decl span (`Span::SYNTHETIC`
/// never collides with a real one since those fail the bounds checks first).
fn dec_key(sp: Span) -> (usize, usize) {
    (sp.start, sp.end)
}

/// What the shared run captures from the enclosing scope.
struct Captures {
    /// `(name, ty, first-read pos)`, passed in by name.
    params: Vec<(String, Option<String>, usize)>,
    /// `(name, bound-inside-the-run?, bare-target?, ty, first-write pos)`,
    /// the fn returns these; callers `let`-bind or reassign.
    outputs: Vec<(String, bool, bool, Option<String>, usize)>,
    /// decs written but never read, the body re-`let`s them (a bare `v = …`
    /// on a name the fn doesn't take needs the binding keyword).
    write_only: HashSet<(usize, usize)>,
}

fn captures(run: &[Slot], diffs: &[(Span, Span)], ast: &Ast, res: &Resolutions) -> Captures {
    let run_span = Span::new(slot_span(run[0]).start, slot_span(run[run.len() - 1]).end);
    let in_diff = |sp: Span| {
        diffs
            .iter()
            .any(|(d, _)| d.start <= sp.start && sp.end <= d.end)
    };

    let mut reads: Vec<(usize, String, Option<String>, (usize, usize))> = vec![];
    let mut writes: Vec<(usize, String, bool, Option<String>, (usize, usize))> = vec![];
    let mut bound_inside: Vec<((usize, usize), String)> = vec![];

    for s in run {
        let mut pats = vec![];
        let mut idents: Vec<(parse::NodeId, Span)> = vec![];
        match s {
            Slot::E(e) => idents.extend(idents_in(e)),
            Slot::S(s) => match s.kind() {
                StmtKind::Let(l) => {
                    pat_leaves(&l.left, &mut pats);
                    idents.extend(idents_in(&l.right));
                }
                StmtKind::Assignment(a) => {
                    idents.extend(idents_in(&a.right));
                    if let Some(root) = write_root(&a.left) {
                        // `w.x = …` mutates through `w`, it has to arrive bound,
                        // so field writes force a param even when nothing reads it
                        let bare = matches!(a.left.kind(), ExprKind::Ident(_));
                        if let Some(&d) = res.node_decs.get(&root.id) {
                            let dec = &res.decs[d];
                            let outside = !(dec.location.span.start >= run_span.start
                                && dec.location.span.end <= run_span.end);
                            if outside && matches!(dec.kind, ResolvedDeclKind::Local) {
                                let key = dec_key(dec.location.span);
                                if !writes.iter().any(|w| w.4 == key) {
                                    writes.push((
                                        root.location.span.start,
                                        dec.name.clone(),
                                        bare,
                                        Some(dec.ty.display(res)),
                                        key,
                                    ));
                                }
                            }
                            // Global writes fly direct, globals are mutable in fns
                        }
                    }
                }
                StmtKind::Expr(e) => idents.extend(idents_in(e)),
                _ => {}
            },
        }
        for (id, _) in &pats {
            if let Some(&d) = res.node_decs.get(id) {
                bound_inside.push((dec_key(res.decs[d].location.span), res.decs[d].name.clone()));
            }
        }
        for (id, sp) in idents {
            if in_diff(sp) || pats.iter().any(|(_, p)| *p == sp) {
                continue;
            }
            let Some(&d) = res.node_decs.get(&id) else {
                continue;
            };
            let dec = &res.decs[d];
            let dsp = dec.location.span;
            if dsp.start >= run_span.start && dsp.end <= run_span.end {
                continue; // bound inside the run
            }
            if !matches!(dec.kind, ResolvedDeclKind::Local) {
                continue; // Global/Item/Constant resolve inside a fn already
            }
            let key = dec_key(dsp);
            if !reads.iter().any(|r| r.3 == key) {
                reads.push((sp.start, dec.name.clone(), Some(dec.ty.display(res)), key));
            }
        }
    }

    // a `let` inside the run that's used after it has to come back too
    let mut inner_used: Vec<(usize, String, (usize, usize))> = vec![];
    {
        let v = Refs::under_stmts(ast.own_stmts());
        for (id, sp) in v.refs {
            if sp.start >= run_span.start && sp.end <= run_span.end {
                continue;
            }
            let Some(&d) = res.node_decs.get(&id) else {
                continue;
            };
            let key = dec_key(res.decs[d].location.span);
            if let Some((_, name)) = bound_inside.iter().find(|(k, _)| *k == key) {
                if !inner_used.iter().any(|u| u.2 == key) {
                    inner_used.push((sp.start, name.clone(), key));
                }
            }
        }
    }

    reads.sort_by_key(|r| r.0);
    let read_keys: HashSet<(usize, usize)> = reads.iter().map(|r| r.3).collect();
    let mut outputs: Vec<(String, bool, bool, Option<String>, usize)> = writes
        .iter()
        .map(|(pos, name, bare, ty, _)| (name.clone(), false, *bare, ty.clone(), *pos))
        .chain(
            inner_used
                .iter()
                .map(|(pos, name, _)| (name.clone(), true, true, None, *pos)),
        )
        .collect();
    outputs.sort_by_key(|o| o.4);
    let write_only: HashSet<(usize, usize)> = writes
        .iter()
        .filter(|w| w.2 && !read_keys.contains(&w.4))
        .map(|w| w.4)
        .collect();
    Captures {
        params: reads
            .into_iter()
            .map(|(pos, n, t, _)| (n, t, pos))
            .collect(),
        outputs,
        write_only,
    }
}

// ---------------------------------------------------------------------------
// codegen
// ---------------------------------------------------------------------------

/// `src` text with the diff spans swapped for their param names.
fn emit_slot(src: &str, s: Slot, subs: &[(Span, &str)], indent: &str) -> String {
    let sp = slot_span(s);
    let mut text = src[sp.start..sp.end].to_string();
    // substitute right-to-left so offsets stay true
    let mut subs: Vec<((usize, usize), &str)> = subs
        .iter()
        .filter(|(d, _)| d.start >= sp.start && d.end <= sp.end)
        .map(|(d, n)| ((d.start, d.end), *n))
        .collect();
    subs.sort_by_key(|(r, _)| r.0);
    for ((a, b), name) in subs.into_iter().rev() {
        text.replace_range(a - sp.start..b - sp.start, name);
    }
    let base = indent_of(src, sp.start);
    text.lines()
        .map(|l| {
            let stripped = l.strip_prefix(base.as_str()).unwrap_or(l.trim_start());
            if stripped.is_empty() {
                String::new()
            } else {
                format!("{indent}{stripped}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// All `(item, fn)` pairs in the file, for name lookups.
fn fns_of<'a>(slots: &[Slot<'a>], out: &mut Vec<(&'a Stmt, &'a parse::Function)>) {
    for s in slots {
        let Slot::S(s) = s else { continue };
        match s.kind() {
            StmtKind::Item(i) => {
                if let ItemKind::Function(f) = i.kind() {
                    out.push((s, f));
                }
            }
            _ => {
                // items can nest inside blocks, keep looking
                let mut lists = vec![];
                stmt_child_lists(s, &mut lists);
                for l in lists {
                    fns_of(&l, out);
                }
            }
        }
    }
}

/// The whole file as a slot list.
fn top_slots(ast: &Ast) -> Vec<Slot<'_>> {
    ast.own_stmts().iter().map(Slot::S).collect()
}

fn walk_slot(s: Slot, v: &mut impl parse::Visitor) {
    match s {
        Slot::S(s) => parse::walk_stmt(s, v),
        Slot::E(e) => walk_expr(e, v),
    }
}

/// The name of param `k` (or `name`'d) of the fn `d` declares.
fn fn_param_name(ast: &Ast, dec_span: Span, arg: Option<&Ident>, k: usize) -> Option<String> {
    let mut fns = vec![];
    fns_of(&top_slots(ast), &mut fns);
    for (_, f) in fns {
        if f.name.location.span != dec_span {
            continue;
        }
        if let Some(named) = arg {
            return f
                .parameters
                .iter()
                .find_map(|p| p.left.as_ident())
                .filter(|i| i.lexeme == named.lexeme)
                .map(|i| i.lexeme.clone());
        }
        return f
            .parameters
            .get(k)
            .and_then(|p| p.left.as_ident())
            .map(|i| i.lexeme.clone());
    }
    None
}

/// A name for a diff param: when the slot is an argument of a resolved call
/// to a source fn, borrow the callee's own param name (`serve(false)` →
/// `toward_left`). Else the shorter side's trailing lowercase word, else `p{n}`.
fn diff_param_name(
    src: &str,
    sa: Span,
    sb: Span,
    a_run: &[Slot],
    ast: &Ast,
    res: &Resolutions,
    n: usize,
) -> String {
    // find the call in clone0's run whose k-th arg IS this slot, plus the
    // callee's ident id
    let mut callee: Option<(parse::NodeId, Option<Ident>, usize)> = None;
    {
        struct F<'x> {
            slot: Span,
            out: &'x mut Option<(parse::NodeId, Option<Ident>, usize)>,
        }
        impl parse::Visitor for F<'_> {
            fn expr(&mut self, e: &Expr) {
                if self.out.is_some() {
                    return;
                }
                if let ExprKind::Call(c) = e.kind() {
                    for (k, arg) in c.arguments.iter().enumerate() {
                        if span_of(&arg.value) == self.slot {
                            let mut ids: Vec<(parse::NodeId, usize)> = vec![];
                            struct I<'x>(&'x mut Vec<(parse::NodeId, usize)>);
                            impl parse::Visitor for I<'_> {
                                fn ident(&mut self, i: &Ident) {
                                    self.0.push((i.id, i.location.span.start));
                                }
                            }
                            walk_expr(&c.left, &mut I(&mut ids));
                            if let Some((id, _)) = ids.last().copied() {
                                *self.out = Some((id, arg.name.clone(), k));
                            }
                            return;
                        }
                    }
                }
            }
        }
        for s in a_run {
            let mut f = F {
                slot: sa,
                out: &mut callee,
            };
            walk_slot(*s, &mut f);
        }
    }
    if let Some((cid, named, k)) = callee {
        if let Some(&d) = res.node_decs.get(&cid) {
            let dsp = res.decs[d].location.span;
            if !dsp.is_empty() {
                if let Some(name) = fn_param_name(ast, dsp, named.as_ref(), k) {
                    return name;
                }
            }
        }
    }
    // trailing lowercase word of the shorter side, `b.x + BALL` vs `b.x`
    // → `x`
    if let Some(text) = [&src[sa.start..sa.end], &src[sb.start..sb.end]]
        .iter()
        .min_by_key(|t| t.len())
    {
        if let Some(m) = text
            .rsplit(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .find(|w| w.chars().next().is_some_and(|c| c.is_ascii_lowercase()))
        {
            let m = m.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_');
            if !m.is_empty() {
                return m.to_string();
            }
        }
    }
    format!("p{n}")
}

// ---------------------------------------------------------------------------
// simplify
// ---------------------------------------------------------------------------

/// The plan for a selection's repeated code, or `Ok(None)` when nothing
/// pairs. `name` is the fn name to emit (the popover's text field).
pub fn simplify_range(
    source: &str,
    start: usize,
    end: usize,
    name: &str,
) -> Result<Option<SimplifyPlan>, String> {
    let (ast, res) = load(source)?;
    let Some(pick) = pick(&top_slots(&ast), start, end) else {
        return Ok(None);
    };
    // carve the selection into two clone lists
    let pairs: Vec<(Vec<Slot>, Vec<Slot>)> = match pick {
        Pick::Pair(a, b) => vec![(a, b)],
        Pick::List(sel) => {
            let mut out = vec![];
            if sel.len() >= 2 {
                // g slots per clone, smaller groups = more copies
                for g in 1..=sel.len() / 2 {
                    if sel.len() % g != 0 {
                        continue;
                    }
                    let groups: Vec<Vec<Slot>> = sel.chunks(g).map(|c| c.to_vec()).collect();
                    if groups.len() >= 2 {
                        out.push((groups[0].clone(), groups[1].clone()));
                        break;
                    }
                }
            }
            out
        }
    };
    let Some((a, b)) = pairs.into_iter().next() else {
        return Ok(None);
    };
    let Some(share) = shared_run(&a, &b, &res) else {
        return Ok(None);
    };
    let run = &share.body;

    // ---- captures ----
    let caps = captures(run, &share.diffs, &ast, &res);

    // ---- param list: captures first (context), then diff slots in order ----
    let mut params: Vec<(String, Option<String>, Vec<String>)> = vec![];
    let mut used: HashSet<String> = HashSet::new();
    for (n, ty, _) in &caps.params {
        params.push((n.clone(), ty.clone(), vec![n.clone(), n.clone()]));
        used.insert(n.clone());
    }
    let mut subs: Vec<(Span, String)> = vec![];
    for (n, (sa, sb)) in share.diffs.iter().enumerate() {
        let mut pname = diff_param_name(source, *sa, *sb, &a, &ast, &res, n + 1);
        if pname.is_empty() || used.contains(&pname) {
            pname = format!("p{}", n + 1);
        }
        while used.contains(&pname) {
            pname.push('_');
        }
        used.insert(pname.clone());
        let ty = expr_ty_at(&res, run, *sa);
        params.push((
            pname.clone(),
            ty,
            vec![
                source[sa.start..sa.end].to_string(),
                source[sb.start..sb.end].to_string(),
            ],
        ));
        subs.push((*sa, pname));
    }

    // ---- the fn text ----
    let rets: Vec<&(String, bool, bool, Option<String>, usize)> = caps.outputs.iter().collect();
    let sig_params: Vec<String> = params
        .iter()
        .map(|(n, ty, _)| match ty {
            Some(t) => format!("{n}: {t}"),
            None => n.clone(),
        })
        .collect();
    let ret_ty = match rets.len() {
        0 => None,
        1 => rets[0].3.clone(),
        _ => {
            let tys: Option<Vec<String>> = rets.iter().map(|r| r.3.clone()).collect();
            tys.map(|t| format!("({})", t.join(", ")))
        }
    };
    let mut fn_text = format!("fn {}({})", name, sig_params.join(", "));
    if let Some(t) = &ret_ty {
        fn_text += &format!(" -> {t}");
    }
    fn_text += " {\n";
    // write-only outputs need a `let`, a bare `v = …` on a name the fn
    // never took in is unbound
    for (i, &s) in run.iter().enumerate() {
        let mut txt = emit_slot(
            source,
            s,
            &subs
                .iter()
                .map(|(sp, n)| (*sp, n.as_str()))
                .collect::<Vec<_>>(),
            "    ",
        );
        if let Slot::S(s) = s {
            if let StmtKind::Assignment(a) = s.kind() {
                if let Some(root) = write_root(&a.left) {
                    if let Some(&d) = res.node_decs.get(&root.id) {
                        if caps
                            .write_only
                            .contains(&dec_key(res.decs[d].location.span))
                        {
                            txt = txt.replacen("    ", "    let ", 1);
                        }
                    }
                }
            }
        }
        fn_text += &txt;
        // a yielded tail at the run's end keeps its position in the fn too,
        // else it just becomes a stmt
        let tail = matches!(s, Slot::E(_)) && i == run.len() - 1 && rets.is_empty();
        fn_text += if tail { "\n" } else { ";\n" };
    }
    match rets.len() {
        0 => {}
        1 => fn_text += &format!("    {}\n", rets[0].0),
        _ => {
            fn_text += &format!(
                "    ({})\n",
                rets.iter()
                    .map(|r| r.0.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        }
    }
    fn_text += "}";

    // ---- the calls ----
    let args_of = |clone: usize| -> String {
        params
            .iter()
            .map(|(_, _, args)| args[clone].clone())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut calls = vec![];
    for (c, sp) in share.calls.iter().enumerate() {
        let indent = indent_of(source, sp.start);
        let call = format!("{name}({})", args_of(c));
        let text = match rets.len() {
            0 => call,
            1 => {
                let (n, inner, _, _, _) = &rets[0];
                if *inner {
                    format!("let {n} = {call}")
                } else {
                    format!("{n} = {call}")
                }
            }
            _ => {
                let tmps: Vec<String> = rets.iter().map(|r| format!("n{}", r.0)).collect();
                let mut t = format!("let ({}) = {call};", tmps.join(", "));
                for ((n, inner, _, _, _), tmp) in rets.iter().zip(&tmps) {
                    t += &format!(" {}{n} = {tmp};", if *inner { "let " } else { "" });
                }
                t.trim_end_matches(';').to_string()
            }
        };
        calls.push(Edit {
            start: sp.start,
            end: sp.end,
            text: format!("{indent}{text}"),
        });
    }

    // insert before the top-level stmt containing the run, above `fn tick`
    // for pong, or right before a top-level clone
    let top = ast.own_stmts().iter().find(|s| {
        span_of(*s).start <= share.calls[0].start && share.calls[0].start < span_of(*s).end
    });
    let insert_at = top
        .map(|s| line_start(source, span_of(s).start))
        .unwrap_or_else(|| line_start(source, share.calls[0].start));

    let summary = format!(
        "2 copies · {} param{} · {}",
        params.len(),
        if params.len() == 1 { "" } else { "s" },
        match rets.len() {
            0 => "no returns".to_string(),
            _ => format!(
                "returns ({})",
                rets.iter()
                    .map(|r| r.0.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    );
    Ok(Some(SimplifyPlan {
        fn_text,
        insert_at,
        calls,
        params,
        name: name.to_string(),
        summary,
    }))
}

/// The type string of the expr at `sp` inside `run` (clone0 side).
fn expr_ty_at(res: &Resolutions, run: &[Slot], sp: Span) -> Option<String> {
    struct F<'x> {
        span: Span,
        out: &'x mut Option<String>,
        res: &'x Resolutions,
    }
    impl parse::Visitor for F<'_> {
        fn expr(&mut self, e: &Expr) {
            if span_of(e) == self.span {
                // units ride a side channel, `b.x + BALL` is a Float whose
                // Dim is px; annotate with the unit name, not `float`.
                // node_dims has the expr's computed dim; when it's Any
                // (Vec2 fields are dimless), want_dims has the dim the
                // slot demanded (`px` at a burst arg)
                *self.out = match self.res.node_dims.get(&e.id()) {
                    Some(d) if !d.is_none() => Some(d.name()),
                    _ => match self.res.want_dims.get(&e.id()) {
                        Some(d) if !d.is_none() => Some(d.name()),
                        _ => self
                            .res
                            .node_tys
                            .get(&e.id())
                            .map(|ty| ty.display(self.res))
                            .or_else(|| match e.kind() {
                                ExprKind::Literal(Literal::True | Literal::False) => {
                                    Some("bool".into())
                                }
                                ExprKind::Literal(Literal::Int(_)) => Some("int".into()),
                                ExprKind::Literal(Literal::Float(_)) => Some("float".into()),
                                _ => None,
                            }),
                    },
                };
            }
        }
    }
    let mut out = None;
    for s in run {
        walk_slot(
            *s,
            &mut F {
                span: sp,
                out: &mut out,
                res,
            },
        );
    }
    out
}

// ---------------------------------------------------------------------------
// bool → enum
// ---------------------------------------------------------------------------

/// The `(item, fn, param index)` whose param pat is `decl`. `None` when the
/// decl isn't a parameter at all (a `let`, a loop binding, …).
fn fn_param_of<'a>(
    slots: &[Slot<'a>],
    decl: Span,
) -> Option<(&'a Stmt, &'a parse::Function, usize)> {
    let mut fns = vec![];
    fns_of(slots, &mut fns);
    fns.into_iter().find_map(|(s, f)| {
        f.parameters
            .iter()
            .position(|p| p.left.as_ident().is_some_and(|i| i.location.span == decl))
            .map(|k| (s, f, k))
    })
}

/// Top-level comma-splits of the text between `(` … `)` starting at `open`.
/// Nesting ()[]{} and `"…"`/`//…` don't split. Returns value spans (named
/// args give just the value).
fn arg_spans(src: &str, open: usize) -> Option<Vec<Span>> {
    debug_assert_eq!(src.as_bytes()[open], b'(');
    let bytes = src.as_bytes();
    let mut args = vec![];
    let mut depth = 0usize;
    let mut start = open + 1;
    let mut i = open;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                i += 1;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth -= 1;
                if depth == 0 {
                    if src[start..i].trim().is_empty() && args.is_empty() {
                        return Some(vec![]); // f()
                    }
                    args.push(value_span(src, start, i));
                    return Some(args);
                }
            }
            b',' if depth == 1 => {
                args.push(value_span(src, start, i));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The span of `src[a..b]` trimmed, and if it names an argument `n = v`, the
/// `v` part only.
fn value_span(src: &str, a: usize, b: usize) -> Span {
    let mut lo = a;
    let mut hi = b;
    while lo < hi && src.as_bytes()[lo].is_ascii_whitespace() {
        lo += 1;
    }
    while hi > lo && src.as_bytes()[hi - 1].is_ascii_whitespace() {
        hi -= 1;
    }
    // `name = value` at top level → the value
    let mut depth = 0usize;
    let bytes = src.as_bytes();
    let mut i = lo;
    while i < hi {
        match bytes[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'=' if depth == 0 => {
                let mut v = i + 1;
                while v < hi && bytes[v].is_ascii_whitespace() {
                    v += 1;
                }
                return Span::new(v, hi);
            }
            _ => {}
        }
        i += 1;
    }
    Span::new(lo, hi)
}

/// `true`/`false` at `offset` names a `bool` param's cases → the enum-ification
/// plan: decl above the fn, the param renamed + retyped, a `match` bridge as
/// the body's first line, and every caller's arg rewritten.
pub fn bool_to_enum(
    source: &str,
    offset: usize,
    ename: &str,
    v_true: &str,
    v_false: &str,
    pname: &str,
) -> Result<Option<EnumPlan>, String> {
    let (ast, res) = load(source)?;
    let Some((node, _)) = ast.node_at(offset) else {
        return Ok(None);
    };
    let Some(&d) = res.node_decs.get(&node) else {
        return Ok(None);
    };
    let dec = &res.decs[d];
    if !matches!(dec.kind, ResolvedDeclKind::Local) || dec.ty.display(&res) != "bool" {
        return Ok(None);
    }
    let decl = dec.location.span;
    let Some((item, f, k)) = fn_param_of(&top_slots(&ast), decl) else {
        return Ok(None);
    };
    let orig = dec.name.clone();

    let mut edits = vec![];
    // 1. the enum above the fn
    let at = line_start(source, span_of(item).start);
    edits.push(Edit {
        start: at,
        end: at,
        text: format!("enum {ename} {{\n    {v_true},\n    {v_false}\n}}\n\n"),
    });
    // 2. param: rename + retype, scan `p : bool` past the pat
    edits.push(Edit {
        start: decl.start,
        end: decl.end,
        text: pname.to_string(),
    });
    let after = &source[decl.end..];
    let colon = after
        .char_indices()
        .find(|(_, c)| !c.is_whitespace())
        .map(|(i, _)| i);
    let Some(colon) = colon.filter(|&i| after.as_bytes()[i] == b':') else {
        return Err(format!("`{orig}` has no `: bool` to retype"));
    };
    let ty_start = decl.end + colon + 1;
    let ty_rest = &source[ty_start..];
    let ty_off = ty_rest
        .char_indices()
        .find(|(_, c)| !c.is_whitespace())
        .map(|(i, _)| i)
        .unwrap_or(0);
    let b = ty_start + ty_off;
    if !source[b..].starts_with("bool") {
        return Err(format!("`{orig}` isn't annotated `: bool`"));
    }
    edits.push(Edit {
        start: b,
        end: b + 4,
        text: ename.to_string(),
    });
    // 3. the bridge, first line of the body rebinds the old name
    let ExprKind::Block(body) = f.body.kind() else {
        return Err("fn body isn't a block".into());
    };
    let open = span_of(&f.body).start; // at `{`
    let bindent = indent_of(source, span_of(&f.body).start);
    edits.push(Edit {
        start: open + 1,
        end: open + 1,
        text: format!(
            "\n{bindent}    let {orig} = match {pname} {{ {ename}::{v_true} => true, {ename}::{v_false} => false }};"
        ),
    });
    let _ = body;

    // 4. callers, every ident resolving to this fn's decl
    let fdec = res.node_decs.get(&f.name.id).copied();
    let mut callers = 0;
    let mut skipped = 0;
    {
        struct All(Vec<(parse::NodeId, Span)>);
        impl parse::Visitor for All {
            fn ident(&mut self, i: &Ident) {
                self.0.push((i.id, i.location.span));
            }
        }
        let mut v = All(vec![]);
        parse::walk_stmts(ast.own_stmts(), &mut v);
        let mut sites: Vec<Span> =
            v.0.into_iter()
                .filter(|(id, _)| fdec.is_some() && res.node_decs.get(id) == fdec.as_ref())
                .map(|(_, s)| s)
                .collect();
        sites.retain(|s| *s != f.name.location.span); // not the decl
        sites.sort_by_key(|s| s.start);
        for sp in sites {
            let rest = &source[sp.end..];
            let paren = rest
                .char_indices()
                .find(|(_, c)| !c.is_whitespace())
                .map(|(i, _)| i);
            match paren {
                Some(i) if rest.as_bytes()[i] == b'(' => {
                    let open = sp.end + i;
                    if let Some(args) = arg_spans(source, open) {
                        if let Some(arg) = args.get(k) {
                            let text = source[arg.start..arg.end].trim();
                            let new = match text {
                            "true" => format!("{ename}::{v_true}"),
                            "false" => format!("{ename}::{v_false}"),
                            _ => format!("(if {text} {{ {ename}::{v_true} }} else {{ {ename}::{v_false} }})"),
                        };
                            edits.push(Edit {
                                start: arg.start,
                                end: arg.end,
                                text: new,
                            });
                            callers += 1;
                        }
                    }
                }
                _ => skipped += 1,
            }
        }
    }

    Ok(Some(EnumPlan {
        edits,
        callers,
        skipped,
        summary: format!(
            "{orig} : bool → {pname} : {ename} · {callers} caller{}",
            if callers == 1 { "" } else { "s" }
        ),
    }))
}

// ---------------------------------------------------------------------------
// match-arm fill
// ---------------------------------------------------------------------------

/// What "fill match arms" writes: replace `[from, to)` (the whitespace
/// inside the braces) with `text`; the caret lands at `cursor_at`, inside
/// the first arm's body.
#[derive(Debug)]
pub struct MatchArmsPlan {
    pub from: usize,
    pub to: usize,
    pub text: String,
    pub cursor_at: usize,
    /// How many arms the splice adds, the popover's label.
    pub count: usize,
}

/// Skeleton the match containing `offset`: every pattern the solver's
/// exhaustiveness analysis reports as uncovered becomes an arm. `Ok(None)`
/// when `offset` isn't inside a match, the match already covers its
/// scrutinee, the `!` terminator discharges it, or the scrutinee's type
/// never got recorded. Solve errors elsewhere don't matter, the scrutinee
/// only needs to have typed, which is exactly the state a "non-exhaustive
/// match" diagnostic leaves behind.
pub fn match_arms(source: &str, offset: usize) -> Result<Option<MatchArmsPlan>, String> {
    let terminated;
    let src: &str = if source.ends_with('\n') {
        source
    } else {
        terminated = format!("{source}\n");
        &terminated
    };
    let loaded = crate::symbols::with_library(|lib| solve::load_files([("page", src)], lib));
    let Some(ast) = loaded.asts.into_iter().next() else {
        return Ok(None);
    };
    // the innermost match whose span holds the caret
    struct Finder {
        at: usize,
        found: Option<(Span, Match)>,
    }
    impl parse::Visitor for Finder {
        fn expr(&mut self, e: &Expr) {
            let ExprKind::Match(m) = e.kind() else {
                return;
            };
            if m.panic_terminator {
                return;
            }
            let sp = e.location().span;
            if sp.start <= self.at
                && self.at <= sp.end
                && self
                    .found
                    .as_ref()
                    .map_or(true, |(have, _)| sp.end - sp.start < have.end - have.start)
            {
                self.found = Some((sp, m.clone()));
            }
        }
    }
    let mut finder = Finder {
        at: offset,
        found: None,
    };
    parse::walk_stmts(ast.own_stmts(), &mut finder);
    let Some((span, m)) = finder.found else {
        return Ok(None);
    };
    let Some(ty) = loaded.solver.node_ty(m.identity.id()) else {
        return Ok(None);
    };
    let Some(pats) = solve::missing_patterns(&m.cases, &ty, &loaded.solver) else {
        return Ok(None);
    };
    // `}` is the match's last byte (`!`-terminated matches were skipped);
    // `{` is the first one after the scrutinee's span.
    let Some(close) = source[..span.end].rfind('}') else {
        return Ok(None);
    };
    let scrut_end = m.identity.location().span.end;
    let Some(open) = source[scrut_end..span.end].find('{').map(|i| scrut_end + i) else {
        return Ok(None);
    };
    // the replaced span, the whitespace run before `}`: everything for an
    // empty match, the run after the last arm for a partial one. Either way
    // a stray caret indent gets swallowed, not left dangling after `}`.
    let mut from = close;
    while from > open + 1 && source.as_bytes()[from - 1].is_ascii_whitespace() {
        from -= 1;
    }
    let mpad = indent_of(source, span.start);
    let apad = format!("{mpad}    ");
    let bpad = format!("{apad}    ");
    let mut text = String::new();
    let mut cursor_rel = 0;
    for (i, pat) in pats.iter().enumerate() {
        if i == 0 {
            cursor_rel = "\n".len() + apad.len() + pat.len() + " => {\n".len() + bpad.len();
        }
        text.push_str(&format!("\n{apad}{pat} => {{\n{bpad}\n{apad}}},"));
    }
    text.push_str(&format!("\n{mpad}"));
    Ok(Some(MatchArmsPlan {
        from,
        to: close,
        text,
        cursor_at: from + cursor_rel,
        count: pats.len(),
    }))
}

// ---------------------------------------------------------------------------
// wasm-facing utf16 wrappers
// ---------------------------------------------------------------------------

/// [`simplify_range`] with UTF-16 offsets in and out.
pub fn simplify_utf16(
    source: &str,
    start: usize,
    end: usize,
    name: &str,
) -> Result<Option<SimplifyPlan>, String> {
    let Some(mut p) = simplify_range(
        source,
        crate::symbols::byte_at(source, start),
        crate::symbols::byte_at(source, end),
        name,
    )?
    else {
        return Ok(None);
    };
    p.insert_at = crate::symbols::utf16_at(source, p.insert_at);
    for e in &mut p.calls {
        e.start = crate::symbols::utf16_at(source, e.start);
        e.end = crate::symbols::utf16_at(source, e.end);
    }
    Ok(Some(p))
}

/// [`bool_to_enum`] with UTF-16 offsets in and out.
pub fn bool_to_enum_utf16(
    source: &str,
    offset: usize,
    ename: &str,
    v_true: &str,
    v_false: &str,
    pname: &str,
) -> Result<Option<EnumPlan>, String> {
    let Some(mut p) = bool_to_enum(
        source,
        crate::symbols::byte_at(source, offset),
        ename,
        v_true,
        v_false,
        pname,
    )?
    else {
        return Ok(None);
    };
    for e in &mut p.edits {
        e.start = crate::symbols::utf16_at(source, e.start);
        e.end = crate::symbols::utf16_at(source, e.end);
    }
    Ok(Some(p))
}

/// [`match_arms`] with UTF-16 offsets in and out.
pub fn match_arms_utf16(source: &str, offset: usize) -> Result<Option<MatchArmsPlan>, String> {
    let Some(mut p) = match_arms(source, crate::symbols::byte_at(source, offset))? else {
        return Ok(None);
    };
    let from = crate::symbols::utf16_at(source, p.from);
    // `cursor_at` indexes the post-splice text: it can sit beyond
    // `source.len()`, so its utf16 form splits at `from`.
    p.cursor_at = from + crate::symbols::utf16_at(&p.text, p.cursor_at - p.from);
    p.to = crate::symbols::utf16_at(source, p.to);
    p.from = from;
    Ok(Some(p))
}

// ---------------------------------------------------------------------------
// loop / tail-recursion -> `tail_recurse`
// ---------------------------------------------------------------------------

/// What a `loop → tail_recurse` or self-tail-recursion → `tail_recurse`
/// refactor writes.
#[derive(Debug)]
pub struct TailRecursePlan {
    pub edits: Vec<Edit>,
    /// `"while"` or `"tail-fn"`.
    pub kind: &'static str,
    /// Names of loop-carried state variables threaded through `Recur::Next`.
    pub state_vars: Vec<String>,
    /// Names of outer locals read inside the loop/fn that stay invariant.
    pub invariants: Vec<String>,
    /// One-line summary shown in the editor popover / status bar.
    pub summary: String,
}

fn apply_edits_bytes(src: &str, edits: &[Edit]) -> String {
    let mut out = src.to_string();
    let mut es = edits.to_vec();
    es.sort_by_key(|e| std::cmp::Reverse(e.start));
    for e in es {
        out.replace_range(e.start..e.end, &e.text);
    }
    out
}

fn tuple_or_single(items: &[String]) -> String {
    if items.len() == 1 {
        items[0].clone()
    } else {
        format!("({})", items.join(", "))
    }
}

/// Extract inner text of a `{ ... }` block expression (between the outer braces),
/// trimmed of leading/trailing blank lines.
fn block_inner(source: &str, block_span: Span) -> Option<&str> {
    let raw = &source[block_span.start..block_span.end];
    let open = raw.find('{')?;
    let close = raw.rfind('}')?;
    if close <= open {
        return None;
    }
    Some(&raw[open + 1..close])
}

fn reindent_lines(text: &str, target_indent: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let min_indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.chars().take_while(|c| *c == ' ' || *c == '\t').count())
        .min()
        .unwrap_or(0);
    let mut out = Vec::new();
    for l in lines {
        if l.trim().is_empty() {
            continue;
        }
        let stripped = l.get(min_indent..).unwrap_or(l.trim_start());
        out.push(format!("{target_indent}{stripped}"));
    }
    out.join("\n")
}

/// Analyze outer locals written vs only read inside `w`.
fn while_state_and_invariants(
    w: &parse::While,
    w_span: Span,
    res: &Resolutions,
) -> Result<(Vec<((usize, usize), String)>, Vec<String>), String> {
    struct Scan<'a> {
        w_span: Span,
        res: &'a Resolutions,
        writes: Vec<(usize, (usize, usize), String)>,
        reads: Vec<(usize, (usize, usize), String)>,
        has_unsupported_cf: bool,
        has_field_write: bool,
    }
    impl parse::Visitor for Scan<'_> {
        fn stmt(&mut self, s: &Stmt) {
            if let StmtKind::Assignment(a) = s.kind() {
                if let Some(root) = write_root(&a.left) {
                    if let Some(&d) = self.res.node_decs.get(&root.id) {
                        let dec = &self.res.decs[d];
                        let dsp = dec.location.span;
                        let outside = !(dsp.start >= self.w_span.start && dsp.end <= self.w_span.end);
                        if outside && matches!(dec.kind, ResolvedDeclKind::Local) {
                            if !matches!(a.left.kind(), ExprKind::Ident(_)) {
                                self.has_field_write = true;
                            }
                            let key = dec_key(dsp);
                            if !self.writes.iter().any(|w| w.1 == key) {
                                self.writes.push((dsp.start, key, dec.name.clone()));
                            }
                        }
                    }
                }
            }
        }
        fn expr(&mut self, e: &Expr) {
            if matches!(
                e.kind(),
                ExprKind::Break(_) | ExprKind::Continue(_) | ExprKind::Return(_)
            ) {
                self.has_unsupported_cf = true;
            }
        }
        fn ident(&mut self, i: &Ident) {
            if let Some(&d) = self.res.node_decs.get(&i.id) {
                let dec = &self.res.decs[d];
                let dsp = dec.location.span;
                let outside = !(dsp.start >= self.w_span.start && dsp.end <= self.w_span.end);
                if outside && matches!(dec.kind, ResolvedDeclKind::Local) {
                    let key = dec_key(dsp);
                    if !self.reads.iter().any(|r| r.1 == key) {
                        self.reads.push((dsp.start, key, dec.name.clone()));
                    }
                }
            }
        }
    }
    let mut scan = Scan {
        w_span,
        res,
        writes: vec![],
        reads: vec![],
        has_unsupported_cf: false,
        has_field_write: false,
    };
    walk_expr(&w.header, &mut scan);
    walk_expr(&w.body, &mut scan);
    if scan.has_unsupported_cf {
        return Err("loop contains `break`, `continue`, or `return`".into());
    }
    if scan.has_field_write {
        return Err("loop mutates a field/index directly; rebind the whole value first".into());
    }
    scan.writes.sort_by_key(|w| w.0);
    scan.reads.sort_by_key(|r| r.0);
    let write_keys: HashSet<(usize, usize)> = scan.writes.iter().map(|w| w.1).collect();
    let state: Vec<((usize, usize), String)> =
        scan.writes.into_iter().map(|(_, k, n)| (k, n)).collect();
    let invariants: Vec<String> = scan
        .reads
        .into_iter()
        .filter(|(_, k, _)| !write_keys.contains(k))
        .map(|(_, _, n)| n)
        .collect();
    Ok((state, invariants))
}

/// Try to rewrite a `while cond { body }` at `w_span` (optionally folding its
/// enclosing block's preceding `let` initializers and trailing return expr).
fn plan_while_to_tail_recurse(
    source: &str,
    w: &parse::While,
    w_span: Span,
    enclosing_block: Option<&parse::Block>,
    res: &Resolutions,
) -> Result<Option<TailRecursePlan>, String> {
    if w.binding.is_some() {
        return Ok(None);
    }
    let (state, invariants) = while_state_and_invariants(w, w_span, res)?;
    if state.is_empty() {
        return Ok(None);
    }
    let cond = source[span_of(&w.header).start..span_of(&w.header).end].trim();
    let Some(body_raw) = block_inner(source, span_of(&w.body)) else {
        return Ok(None);
    };
    let state_names: Vec<String> = state.iter().map(|(_, n)| n.clone()).collect();
    let state_keys: HashSet<(usize, usize)> = state.iter().map(|(k, _)| *k).collect();
    let state_pat = tuple_or_single(&state_names);

    // Fast-path: enclosing block is `[let s_i = init_i..., while cond { ... }]`
    // yielding `ret_expr`, where every state var is initialized directly above
    // the loop and nothing else stands between them.
    if let Some(blk) = enclosing_block {
        if let Some(ret_expr) = blk.yielded_expr.as_ref() {
            if let Some(w_idx) = blk.body.iter().position(|st| {
                matches!(st.kind(), StmtKind::Expr(e) if span_of(e) == w_span)
            }) {
                let is_last_stmt = w_idx + 1 == blk.body.len();
                let init_stmts = &blk.body[..w_idx];
                if is_last_stmt && init_stmts.len() == state.len() {
                    let mut inits: Vec<((usize, usize), String, String)> = vec![];
                    let mut all_simple = true;
                    for st in init_stmts {
                        if let StmtKind::Let(l) = st.kind() {
                            if let Some(id) = l.left.as_ident() {
                                if let Some(&d) = res.node_decs.get(&id.id) {
                                    let key = dec_key(res.decs[d].location.span);
                                    if state_keys.contains(&key) && l.annotation.is_none() {
                                        let rhs = source
                                            [span_of(&l.right).start..span_of(&l.right).end]
                                            .trim()
                                            .to_string();
                                        inits.push((key, id.lexeme.clone(), rhs));
                                        continue;
                                    }
                                }
                            }
                        }
                        all_simple = false;
                        break;
                    }
                    // Ensure init expressions do not reference each other.
                    if all_simple && inits.len() == state.len() {
                        let init_map: std::collections::HashMap<(usize, usize), String> =
                            inits.into_iter().map(|(k, _, rhs)| (k, rhs)).collect();
                        let seeds: Vec<String> = state
                            .iter()
                            .filter_map(|(k, _)| init_map.get(k).cloned())
                            .collect();
                        if seeds.len() == state.len() {
                            let seed_expr = tuple_or_single(&seeds);
                            let ret_text = source
                                [span_of(ret_expr).start..span_of(ret_expr).end]
                                .trim();
                            let start = span_of(&blk.body[0]).start;
                            let end = span_of(ret_expr).end;
                            let pad = indent_of(source, start);
                            let ip = format!("{pad}    ");
                            let body_indented = reindent_lines(body_raw, &ip);
                            let replacement = format!(
                                "tail_recurse({seed_expr}, |__st| {{\n\
                                 {ip}let {state_pat} = __st;\n\
                                 {ip}if !({cond}) {{\n\
                                 {ip}    return Recur::Done({ret_text});\n\
                                 {ip}}}\n\
                                 {body_indented}\n\
                                 {ip}Recur::Next({state_pat})\n\
                                 {pad}}})"
                            );
                            let edits = vec![Edit {
                                start,
                                end,
                                text: replacement,
                            }];
                            let rewritten = apply_edits_bytes(source, &edits);
                            if load(&rewritten).is_ok() {
                                let summary = format!(
                                    "while → tail_recurse · state: {}{}",
                                    state_names.join(", "),
                                    if invariants.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" · invariant: {}", invariants.join(", "))
                                    }
                                );
                                return Ok(Some(TailRecursePlan {
                                    edits,
                                    kind: "while",
                                    state_vars: state_names,
                                    invariants,
                                    summary,
                                }));
                            }
                        }
                    }
                }
            }
        }
    }

    // General form: replace only the `while` loop itself and write back state vars.
    let pad = indent_of(source, w_span.start);
    let ip = format!("{pad}    ");
    let body_indented = reindent_lines(body_raw, &ip);
    let call = format!(
        "tail_recurse({state_pat}, |__st| {{\n\
         {ip}let {state_pat} = __st;\n\
         {ip}if !({cond}) {{\n\
         {ip}    return Recur::Done({state_pat});\n\
         {ip}}}\n\
         {body_indented}\n\
         {ip}Recur::Next({state_pat})\n\
         {pad}}})"
    );
    let replacement = if state_names.len() == 1 {
        format!("{} = {call};", state_names[0])
    } else {
        let tmps: Vec<String> = (0..state_names.len()).map(|i| format!("__r{i}")).collect();
        let assign_lines: Vec<String> = state_names
            .iter()
            .zip(tmps.iter())
            .map(|(n, t)| format!("{pad}{n} = {t};"))
            .collect();
        format!(
            "let ({}) = {call};\n{}",
            tmps.join(", "),
            assign_lines.join("\n")
        )
    };
    let edits = vec![Edit {
        start: w_span.start,
        end: w_span.end,
        text: replacement,
    }];
    let rewritten = apply_edits_bytes(source, &edits);
    load(&rewritten).map_err(|e| format!("rewritten loop failed typecheck: {e}"))?;
    let summary = format!(
        "while → tail_recurse · state: {}{}",
        state_names.join(", "),
        if invariants.is_empty() {
            String::new()
        } else {
            format!(" · invariant: {}", invariants.join(", "))
        }
    );
    Ok(Some(TailRecursePlan {
        edits,
        kind: "while",
        state_vars: state_names,
        invariants,
        summary,
    }))
}

/// Try to rewrite a self-tail-recursive `fn f(p1, ..., pk) -> R` into
/// `tail_recurse((p1, ...), |__st| { let (p1, ...) = __st; ... })`.
fn plan_tail_fn_to_tail_recurse(
    source: &str,
    f: &parse::Function,
    res: &Resolutions,
) -> Result<Option<TailRecursePlan>, String> {
    let Some(&fdec) = res.node_decs.get(&f.name.id) else {
        return Ok(None);
    };
    let fdec_span = res.decs[fdec].location.span;
    let is_fdec = |id: parse::NodeId, res: &Resolutions| -> bool {
        res.node_decs
            .get(&id)
            .is_some_and(|&d| res.decs[d].location.span == fdec_span)
    };
    let ExprKind::Block(_) = f.body.kind() else {
        return Ok(None);
    };
    let mut params: Vec<String> = vec![];
    for p in &f.parameters {
        let Some(id) = p.left.as_ident() else {
            return Ok(None);
        };
        if id.lexeme == "self" {
            return Ok(None);
        }
        params.push(id.lexeme.clone());
    }
    if params.is_empty() {
        return Ok(None);
    }

    // Count all references to `fdec` inside `f.body`.
    let mut all_refs: Vec<Span> = vec![];
    {
        struct RefCount<'a> {
            fdec_span: Span,
            res: &'a Resolutions,
            out: &'a mut Vec<Span>,
        }
        impl parse::Visitor for RefCount<'_> {
            fn ident(&mut self, i: &Ident) {
                if self
                    .res
                    .node_decs
                    .get(&i.id)
                    .is_some_and(|&d| self.res.decs[d].location.span == self.fdec_span)
                {
                    self.out.push(i.location.span);
                }
            }
        }
        let mut rc = RefCount {
            fdec_span,
            res,
            out: &mut all_refs,
        };
        walk_expr(&f.body, &mut rc);
    }
    let _ = is_fdec;
    if all_refs.is_empty() {
        return Ok(None);
    }

    // Collect every tail-position leaf expression inside `f.body`, distinguishing
    // direct self-calls (`f(args...)`) from base-case returns (`expr`).
    enum TailLeaf {
        SelfCall { span: Span, callee_span: Span, args: Vec<Span> },
        Done { span: Span },
    }
    fn collect_tail(
        e: &Expr,
        fdec_span: Span,
        res: &Resolutions,
        arity: usize,
        out: &mut Vec<TailLeaf>,
    ) {
        match e.kind() {
            ExprKind::Block(b) => {
                for st in &b.body {
                    collect_returns_in_stmt(st, fdec_span, res, arity, out);
                }
                if let Some(y) = &b.yielded_expr {
                    collect_tail(y, fdec_span, res, arity, out);
                }
            }
            ExprKind::If(i) => {
                collect_tail(&i.main_body, fdec_span, res, arity, out);
                if let Some(el) = &i.else_expr {
                    collect_tail(el, fdec_span, res, arity, out);
                }
            }
            ExprKind::Match(m) => {
                for c in &m.cases {
                    collect_tail(c.body(), fdec_span, res, arity, out);
                }
            }
            ExprKind::Return(r) => {
                if let Some(v) = &r.value {
                    collect_tail(v, fdec_span, res, arity, out);
                }
            }
            ExprKind::Call(c) => {
                if let ExprKind::Ident(id) = c.left.kind() {
                    if res
                        .node_decs
                        .get(&id.id)
                        .is_some_and(|&d| res.decs[d].location.span == fdec_span)
                        && c.arguments.len() == arity
                    {
                        let args = c.arguments.iter().map(|a| span_of(&a.value)).collect();
                        out.push(TailLeaf::SelfCall {
                            span: span_of(e),
                            callee_span: id.location.span,
                            args,
                        });
                        return;
                    }
                }
                out.push(TailLeaf::Done { span: span_of(e) });
            }
            _ => out.push(TailLeaf::Done { span: span_of(e) }),
        }
    }
    fn collect_returns_in_stmt(
        st: &Stmt,
        fdec_span: Span,
        res: &Resolutions,
        arity: usize,
        out: &mut Vec<TailLeaf>,
    ) {
        struct RetWalk {
            closures: Vec<Span>,
            returns: Vec<(Span, Expr)>,
        }
        impl parse::Visitor for RetWalk {
            fn expr(&mut self, e: &Expr) {
                let sp = span_of(e);
                match e.kind() {
                    ExprKind::Closure(_) => self.closures.push(sp),
                    ExprKind::Return(r) => {
                        if let Some(v) = &r.value {
                            self.returns.push((sp, v.clone()));
                        }
                    }
                    _ => {}
                }
            }
        }
        let mut rw = RetWalk {
            closures: vec![],
            returns: vec![],
        };
        parse::walk_stmt(st, &mut rw);
        for (rsp, v) in rw.returns {
            if !rw
                .closures
                .iter()
                .any(|c| c.start <= rsp.start && rsp.end <= c.end)
            {
                collect_tail(&v, fdec_span, res, arity, out);
            }
        }
    }

    let mut leaves = vec![];
    collect_tail(&f.body, fdec_span, res, params.len(), &mut leaves);
    let tail_callees: HashSet<Span> = leaves
        .iter()
        .filter_map(|l| match l {
            TailLeaf::SelfCall { callee_span, .. } => Some(*callee_span),
            TailLeaf::Done { .. } => None,
        })
        .collect();
    if tail_callees.len() != all_refs.len() {
        return Err(format!(
            "`{}` has a non-tail recursive call; make it tail-recursive first",
            f.name.lexeme
        ));
    }
    if tail_callees.is_empty() {
        return Err(format!("`{}` has no tail-position self-call", f.name.lexeme));
    }

    // Build inner body text with tail leaves rewritten to Recur::Next / Recur::Done.
    let body_span = span_of(&f.body);
    let Some(raw_inner) = block_inner(source, body_span) else {
        return Ok(None);
    };
    let inner_base = source[body_span.start..body_span.end]
        .find('{')
        .map(|i| body_span.start + i + 1)
        .unwrap();
    let mut inner_edits: Vec<Edit> = vec![];
    for leaf in leaves {
        match leaf {
            TailLeaf::SelfCall { span, args, .. } => {
                let arg_texts: Vec<String> = args
                    .iter()
                    .map(|s| source[s.start..s.end].trim().to_string())
                    .collect();
                inner_edits.push(Edit {
                    start: span.start - inner_base,
                    end: span.end - inner_base,
                    text: format!("Recur::Next({})", tuple_or_single(&arg_texts)),
                });
            }
            TailLeaf::Done { span } => {
                let txt = source[span.start..span.end].trim();
                inner_edits.push(Edit {
                    start: span.start - inner_base,
                    end: span.end - inner_base,
                    text: format!("Recur::Done({txt})"),
                });
            }
        }
    }
    let rewritten_inner = apply_edits_bytes(raw_inner, &inner_edits);
    let fn_pad = indent_of(source, body_span.start);
    let outer_pad = format!("{fn_pad}    ");
    let closure_pad = format!("{outer_pad}    ");
    let body_indented = reindent_lines(&rewritten_inner, &closure_pad);
    let param_pat = tuple_or_single(&params);
    let new_body = format!(
        "{{\n\
         {outer_pad}tail_recurse({param_pat}, |__st| {{\n\
         {closure_pad}let {param_pat} = __st;\n\
         {body_indented}\n\
         {outer_pad}}})\n\
         {fn_pad}}}"
    );
    let edits = vec![Edit {
        start: body_span.start,
        end: body_span.end,
        text: new_body,
    }];
    let rewritten = apply_edits_bytes(source, &edits);
    load(&rewritten).map_err(|e| format!("rewritten fn failed typecheck: {e}"))?;
    let summary = format!(
        "{} → tail_recurse · state: {}",
        f.name.lexeme,
        params.join(", ")
    );
    Ok(Some(TailRecursePlan {
        edits,
        kind: "tail-fn",
        state_vars: params,
        invariants: vec![],
        summary,
    }))
}

/// Rewrite a `while` loop or self-tail-recursive `fn` at byte `offset` into
/// structured `tail_recurse(seed, |__st| ...)` returning `Recur::Next` / `Recur::Done`.
/// Every generated edit is verified by re-solving the rewritten source.
pub fn loop_to_tail_recurse(source: &str, offset: usize) -> Result<Option<TailRecursePlan>, String> {
    let (ast, res) = load(source)?;

    // 1. Collect all blocks and `while` loops in one pass (non-recursive Visitor),
    // then pick the innermost `while` containing `offset` and its enclosing block.
    struct WhileFinder {
        blocks: Vec<(Span, parse::Block)>,
        whiles: Vec<(Span, parse::While)>,
    }
    impl parse::Visitor for WhileFinder {
        fn expr(&mut self, e: &Expr) {
            let sp = span_of(e);
            match e.kind() {
                ExprKind::Block(b) => self.blocks.push((sp, b.clone())),
                ExprKind::While(w) => self.whiles.push((sp, w.clone())),
                _ => {}
            }
        }
    }
    let mut wf = WhileFinder {
        blocks: vec![],
        whiles: vec![],
    };
    parse::walk_stmts(ast.own_stmts(), &mut wf);
    if let Some((w_span, w)) = wf
        .whiles
        .into_iter()
        .filter(|(sp, _)| sp.start <= offset && offset <= sp.end)
        .min_by_key(|(sp, _)| sp.end - sp.start)
    {
        let enclosing_blk = wf
            .blocks
            .into_iter()
            .filter(|(bsp, _)| {
                bsp.start <= w_span.start && w_span.end <= bsp.end && *bsp != w_span
            })
            .min_by_key(|(bsp, _)| bsp.end - bsp.start)
            .map(|(_, b)| b);
        return plan_while_to_tail_recurse(source, &w, w_span, enclosing_blk.as_ref(), &res);
    }

    // 2. Otherwise check if `offset` sits inside a `fn`:
    //    - if the fn is self-tail-recursive, convert it directly;
    //    - else if the fn body contains a single top-level `while`, convert that `while`.
    let mut fns = vec![];
    fns_of(&top_slots(&ast), &mut fns);
    let enclosing_fn = fns
        .into_iter()
        .filter(|(item, _)| {
            let sp = span_of(*item);
            sp.start <= offset && offset <= sp.end
        })
        .min_by_key(|(item, _)| {
            let sp = span_of(*item);
            sp.end - sp.start
        });

    if let Some((_, f)) = enclosing_fn {
        if let Some(plan) = plan_tail_fn_to_tail_recurse(source, f, &res)? {
            return Ok(Some(plan));
        }
        if let ExprKind::Block(b) = f.body.kind() {
            let whiles: Vec<(Span, &parse::While)> = b
                .body
                .iter()
                .filter_map(|st| match st.kind() {
                    StmtKind::Expr(e) => match e.kind() {
                        ExprKind::While(w) if w.binding.is_none() => Some((span_of(e), w)),
                        _ => None,
                    },
                    _ => None,
                })
                .collect();
            if whiles.len() == 1 {
                let (w_span, w) = whiles[0];
                return plan_while_to_tail_recurse(source, w, w_span, Some(b), &res);
            }
        }
    }

    Ok(None)
}

/// [`loop_to_tail_recurse`] with UTF-16 offsets in and out.
pub fn loop_to_tail_recurse_utf16(
    source: &str,
    offset: usize,
) -> Result<Option<TailRecursePlan>, String> {
    let Some(mut p) = loop_to_tail_recurse(source, crate::symbols::byte_at(source, offset))? else {
        return Ok(None);
    };
    for e in &mut p.edits {
        e.start = crate::symbols::utf16_at(source, e.start);
        e.end = crate::symbols::utf16_at(source, e.end);
    }
    Ok(Some(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Apply edits back-to-front so offsets stay true.
    fn apply(src: &str, edits: &[Edit]) -> String {
        let mut s = src.to_string();
        let mut es = edits.to_vec();
        es.sort_by_key(|e| std::cmp::Reverse(e.start));
        for e in es {
            s.replace_range(e.start..e.end, &e.text);
        }
        s
    }

    /// The transformed source compiles clean.
    fn compiles(src: &str) {
        let r = load(src);
        assert!(r.is_ok(), "reparse failed: {}", r.err().unwrap_or_default());
    }

    // ---- loop / tail-recursion -> tail_recurse -------------------------

    #[test]
    fn while_sum_to_folds_inits_and_return_into_tail_recurse() {
        let src = r#"fn sum_to(n: int) -> int {
    let i = 0;
    let total = 0;
    while i < n {
        total = total + i;
        i = i + 1;
    }
    total
}
check sum_to(10) == 45
"#;
        let at = src.find("while").unwrap() + 2;
        let plan = loop_to_tail_recurse(src, at)
            .unwrap()
            .expect("while loop should produce a plan");
        assert_eq!(plan.kind, "while");
        assert_eq!(plan.state_vars, vec!["i", "total"]);
        assert_eq!(plan.invariants, vec!["n"]);
        let out = apply(src, &plan.edits);
        assert!(out.contains("tail_recurse((0, 0)"), "got:\n{out}");
        assert!(out.contains("Recur::Done(total)"), "got:\n{out}");
        assert!(out.contains("Recur::Next((i, total))"), "got:\n{out}");
        compiles(&out);
        let report = crate::run_source(&out);
        assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
        assert!(report.results.iter().all(|r| r.ok), "{:?}", report.results);
    }

    #[test]
    fn while_mid_block_rewrites_with_writeback() {
        let src = r#"fn count_steps(limit: int) -> int {
    let x = 1;
    let steps = 0;
    let bonus = 10;
    while x < limit {
        x = x * 2;
        steps = steps + 1;
    }
    steps + bonus
}
check count_steps(16) == 14
"#;
        let at = src.find("while").unwrap();
        let plan = loop_to_tail_recurse(src, at)
            .unwrap()
            .expect("mid-block while should convert");
        assert_eq!(plan.state_vars, vec!["x", "steps"]);
        assert_eq!(plan.invariants, vec!["limit"]);
        let out = apply(src, &plan.edits);
        compiles(&out);
        let report = crate::run_source(&out);
        assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
        assert!(report.results.iter().all(|r| r.ok), "{:?}", report.results);
    }

    #[test]
    fn tail_recursive_gcd_rewrites_to_tail_recurse() {
        let src = r#"fn gcd(a: int, b: int) -> int {
    if b == 0 {
        a
    } else {
        gcd(b, a mod b)
    }
}
check gcd(48, 18) == 6
check gcd(17, 5) == 1
"#;
        let at = src.find("gcd").unwrap() + 1;
        let plan = loop_to_tail_recurse(src, at)
            .unwrap()
            .expect("tail-recursive fn should convert");
        assert_eq!(plan.kind, "tail-fn");
        assert_eq!(plan.state_vars, vec!["a", "b"]);
        let out = apply(src, &plan.edits);
        assert!(out.contains("tail_recurse((a, b)"), "got:\n{out}");
        assert!(out.contains("Recur::Done(a)"), "got:\n{out}");
        assert!(out.contains("Recur::Next((b, a mod b))"), "got:\n{out}");
        compiles(&out);
        let report = crate::run_source(&out);
        assert!(report.compile_error.is_none(), "{:?}", report.compile_error);
        assert!(report.results.iter().all(|r| r.ok), "{:?}", report.results);
    }

    #[test]
    fn non_tail_recursive_fn_is_rejected_with_helpful_error() {
        let src = r#"fn fact(n: int) -> int {
    if n <= 1 {
        1
    } else {
        n * fact(n - 1)
    }
}
"#;
        let at = src.find("fact").unwrap() + 1;
        let err = loop_to_tail_recurse(src, at).expect_err("non-tail recursion should error");
        assert!(err.contains("non-tail"), "unexpected error: {err}");
    }

    #[test]
    fn loop_to_tail_recurse_utf16_handles_unicode_prefix() {
        let src = "// λ → τ\nfn f(n: int) -> int {\n    let k = n;\n    while k > 0 {\n        k = k - 1;\n    }\n    k\n}\n";
        let byte_at = src.find("while").unwrap();
        let u16_at = crate::symbols::utf16_at(src, byte_at);
        let plan = loop_to_tail_recurse_utf16(src, u16_at)
            .unwrap()
            .expect("utf16 while should convert");
        assert_eq!(plan.edits.len(), 1);
        assert!(plan.edits[0].start <= u16_at);
    }

    // ---- match-arm fill ------------------------------------------------

    /// Splice `p` into `src` the way the editor would.
    fn apply_arms(src: &str, p: &MatchArmsPlan) -> String {
        let mut s = src.to_string();
        s.replace_range(p.from..p.to, &p.text);
        s
    }

    // r[verify app.match-fill]
    const ARMS_SRC: &str = r#"enum Dir { L, R, U(int), D { dx: int, dy: int } }
fn f(d: Dir) {
    match d {
    }
}
"#;

    #[test]
    fn arms_empty_match_fills_every_variant() {
        let m = ARMS_SRC.find("match").unwrap();
        let at = m + ARMS_SRC[m..].find('{').unwrap() + 2;
        let p = match_arms(ARMS_SRC, at)
            .unwrap()
            .expect("empty match should fill");
        for pat in [
            "Dir::L => {",
            "Dir::R => {",
            "Dir::U(x0) => {",
            "Dir::D { dx, dy } => {",
        ] {
            assert!(p.text.contains(pat), "missing arm `{pat}` in:\n{}", p.text);
        }
        let filled = apply_arms(ARMS_SRC, &p);
        assert!(
            filled.contains("match d {\n        Dir::L => {"),
            "arms should sit one level in:\n{filled}"
        );
        // the caret lands inside the first arm's body
        let body_line = filled[..p.cursor_at].rsplit('\n').next().unwrap();
        assert_eq!(
            body_line, "            ",
            "caret should ride the body's indent"
        );
        compiles(&filled);
    }

    #[test]
    fn arms_partial_match_adds_only_missing() {
        let src = ARMS_SRC.replace(
            "    match d {\n    }",
            "    match d {\n        Dir::L => { print(0) }\n    }",
        );
        let at = src.rfind('}').unwrap() - 1; // inside the match's closing line
        let p = match_arms(&src, at)
            .unwrap()
            .expect("partial match should fill");
        assert!(
            !p.text.contains("Dir::L"),
            "L is already covered:\n{}",
            p.text
        );
        assert!(
            p.text.contains("Dir::R") && p.text.contains("Dir::U(x0)") && p.text.contains("Dir::D")
        );
        compiles(&apply_arms(&src, &p));
    }

    #[test]
    fn arms_exhaustive_and_terminated_matches_offer_nothing() {
        let src = ARMS_SRC.replace(
            "    match d {\n    }",
            "    match d {\n        Dir::L => { print(0) }\n        Dir::R => { print(0) }\n        Dir::U(_) => { print(0) }\n        Dir::D { .. } => { print(0) }\n    }",
        );
        let at = src.find("Dir::R").unwrap();
        assert!(
            match_arms(&src, at).unwrap().is_none(),
            "exhaustive match has nothing to add"
        );
        let bang = ARMS_SRC.replace("    match d {\n    }", "    match d {\n        !\n    }");
        let at = bang.rfind('}').unwrap() - 1;
        assert!(
            match_arms(&bang, at).unwrap().is_none(),
            "`!` discharges the arms"
        );
    }

    #[test]
    fn arms_wildcard_when_the_space_cant_enumerate() {
        let src = "fn f(n: int) {\n    match n {\n    }\n}\n";
        let at = src.find("n {\n").unwrap() + 3;
        let p = match_arms(src, at)
            .unwrap()
            .expect("int match needs the wildcard");
        assert!(
            p.text.contains("_ => {"),
            "expected a catch-all arm:\n{}",
            p.text
        );
    }

    #[test]
    fn arms_option_and_bool_scutinees() {
        // the option arm's non-exhaustive error stops the solve, bool
        // needs its own source to be reached
        let src = "fn f(x: int?) {\n    match x {\n    }\n}\n";
        let at = src.find("x {\n").unwrap() + 3;
        let p = match_arms(src, at)
            .unwrap()
            .expect("option match should fill");
        assert!(
            p.text.contains("null => {") && p.text.contains("x? => {"),
            "option arms:\n{}",
            p.text
        );
        let src = "fn f(y: bool) {\n    match y {\n    }\n}\n";
        let at = src.find("y {\n").unwrap() + 3;
        let p = match_arms(src, at)
            .unwrap()
            .expect("bool match should fill");
        assert!(
            p.text.contains("true => {") && p.text.contains("false => {"),
            "bool arms:\n{}",
            p.text
        );
    }

    #[test]
    fn arms_outside_a_match_is_none() {
        let at = ARMS_SRC.find("enum").unwrap();
        assert!(match_arms(ARMS_SRC, at).unwrap().is_none());
    }

    #[test]
    fn arms_utf16_cursor_can_pass_the_source_end() {
        // a match at the tail: the caret lands inside inserted text past
        // `source.len()`, utf16 conversion must index the plan's text,
        // not the pre-splice source (panicked before)
        let m = ARMS_SRC.find("match").unwrap();
        let at = m + ARMS_SRC[m..].find('{').unwrap() + 2;
        let p = match_arms_utf16(ARMS_SRC, at)
            .unwrap()
            .expect("empty match should fill");
        assert!(p.cursor_at > ARMS_SRC.len(), "cursor rides past EOF: {p:?}");
        assert_eq!(p.from, 78);
        assert_eq!(p.to, 83);
    }

    const SRC: &str = r#"fn burst(x: float, y: float) {}
fn serve(toward_left: bool) -> float {
    if toward_left { -200.0 } else { 200.0 }
}

fn tick() {
    let b = 1.0;
    let v = 0.0;
    let s1 = 0;
    let s2 = 0;
    if b < -8.0 {
        s2 += 1;
        burst(b + 24.0, b * 2.0);
        b = 0.0;
        v = serve(false);
    }
    if b > 8.0 {
        s1 += 1;
        burst(b, b * 2.0);
        b = 0.0;
        v = serve(true);
    }
}
"#;

    fn score_sel() -> (usize, usize) {
        let lo = SRC.find("if b < -8.0").unwrap();
        let hi = SRC.find("v = serve(true);").unwrap() + "v = serve(true);\n    }".len();
        (lo, hi)
    }

    #[test]
    fn simplify_pong_scoring() {
        let (lo, hi) = score_sel();
        let plan = simplify_range(SRC, lo, hi, "scored").unwrap().unwrap();
        // params: the read-write local `b`, then the two leaf diffs, named
        // after the callee params they fill
        let names: Vec<&str> = plan.params.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(names, ["b", "x", "toward_left"]);
        assert_eq!(plan.calls.len(), 2);

        let out = apply(
            SRC,
            &plan
                .calls
                .clone()
                .into_iter()
                .chain([Edit {
                    start: plan.insert_at,
                    end: plan.insert_at,
                    text: format!("{}\n\n", plan.fn_text),
                }])
                .collect::<Vec<_>>(),
        );
        println!("{out}");
        assert!(out.contains("fn scored(b: float, x: float, toward_left: bool) -> (float, float)"));
        assert!(out.contains("let v = serve(toward_left);"));
        assert!(out.contains("let (nb, nv) = scored(b, b + 24.0, false); b = nb; v = nv"));
        assert!(out.contains("let (nb, nv) = scored(b, b, true); b = nb; v = nv"));
        assert!(out.contains("s2 += 1;") && out.contains("s1 += 1;"));
        compiles(&out);
    }

    #[test]
    fn bool_param_to_enum() {
        let off = SRC.find("toward_left: bool").unwrap();
        let plan = bool_to_enum(SRC, off, "Side", "Left", "Right", "dir")
            .unwrap()
            .unwrap();
        let out = apply(SRC, &plan.edits);
        println!("{out}");
        assert!(out.contains("enum Side {\n    Left,\n    Right\n}"));
        assert!(out.contains("fn serve(dir: Side) -> float {"));
        assert!(out
            .contains("let toward_left = match dir { Side::Left => true, Side::Right => false };"));
        assert!(out.contains("serve(Side::Right)") && out.contains("serve(Side::Left)"));
        compiles(&out);
    }

    #[test]
    fn simplify_then_enum_compose() {
        let (lo, hi) = score_sel();
        let p1 = simplify_range(SRC, lo, hi, "scored").unwrap().unwrap();
        let mut edits = p1.calls.clone();
        edits.push(Edit {
            start: p1.insert_at,
            end: p1.insert_at,
            text: format!("{}\n\n", p1.fn_text),
        });
        let mid = apply(SRC, &edits);
        let off = mid.find("toward_left: bool").unwrap();
        let p2 = bool_to_enum(&mid, off, "Side", "Left", "Right", "dir")
            .unwrap()
            .unwrap();
        let out = apply(&mid, &p2.edits);
        println!("{out}");
        assert!(out.contains("fn serve(dir: Side)"));
        // the extracted fn's `serve(toward_left)` becomes an if-expr arg
        assert!(out.contains("serve((if toward_left { Side::Left } else { Side::Right }))"));
        compiles(&out);
    }

    /// The real pong scoring arms, `b.y + …` inside a call arg must not
    /// capture the field name `y` as a local read.
    const SRC_PONG: &str = r##"use game;
use music;

fn sfxScore() -> Voice { music::synth(4.0, 0.0, 0s, 0.1s, 1.0, 0.3s, 0Hz) }
fn serve(toward_left: bool) -> Vec2 {
    if toward_left { Vec2 { x = -1.0, y = 0.0 } } else { Vec2 { x = 1.0, y = 0.0 } }
}

fn tick(w: W) -> W {
    let b = w.b + w.v;
    let v = w.v;
    let s1 = w.s1;
    let s2 = w.s2;
    if b.x < MISS_LEFT {
        s2 += 1;
        music::sfx(sfxScore());
        game::burst(b.x + BALL, b.y + BALL / 2.0, 24.0, 180.0px/s, 4.0px, 0.8s, 160.0px/s^2,
            [COLOR_BALL, G_WHITE]);
        b = SERVE_POS;
        v = serve(false);
    }
    if b.x > MISS_RIGHT {
        s1 += 1;
        music::sfx(sfxScore());
        game::burst(b.x, b.y + BALL / 2.0, 24.0, 180.0px/s, 4.0px, 0.8s, 160.0px/s^2,
            [COLOR_BALL, G_WHITE]);
        b = SERVE_POS;
        v = serve(true);
    }
    w
}

struct W {
    b: Vec2, v: Vec2, s1: int, s2: int,
}
const BALL = 18.0px;
const COLOR_BALL = "#ffd166";
const SERVE_POS = Vec2 { x = 0.0px, y = 400.0px };
const MISS_(LEFT, RIGHT) = (-20.0px, 1020.0px);
const G_WHITE = "#fff";
"##;

    #[test]
    fn simplify_real_pong_arms() {
        let lo = SRC_PONG.find("if b.x < MISS_LEFT").unwrap();
        let hi = SRC_PONG.find("v = serve(true);").unwrap() + "v = serve(true);\n    }".len();
        let plan = simplify_range(SRC_PONG, lo, hi, "scored").unwrap().unwrap();
        let names: Vec<&str> = plan.params.iter().map(|p| p.0.as_str()).collect();
        // `b` (read+write local), then the two leaf diffs, no `y`
        assert_eq!(names, ["b", "x", "toward_left"], "{:?}", plan.params);
        let out = apply(
            SRC_PONG,
            &plan
                .calls
                .clone()
                .into_iter()
                .chain([Edit {
                    start: plan.insert_at,
                    end: plan.insert_at,
                    text: format!("{}\n\n", plan.fn_text),
                }])
                .collect::<Vec<_>>(),
        );
        println!("{out}");
        compiles(&out);
    }

    #[test]
    fn no_repetition_no_plan() {
        let src = "fn a() {}\nfn b() -> int { 3 }\n";
        let lo = src.find("fn a").unwrap();
        let hi = src.find("fn b").unwrap() + 6;
        assert!(simplify_range(src, lo, hi, "x").unwrap().is_none());
    }
}

// ---------------------------------------------------------------------------
// code drags, refactorings as drop targets
// ---------------------------------------------------------------------------
//
// Declarative dragging over code (after Horowitz, Blinn & Heer, *Declarative
// Dragging*, UIST 2026, their Hazel integration makes refactorings
// draggable): the thing under the pointer names the edits that could move
// it, and each candidate's result is solved before it is offered, so a drop
// zone is a program that still checks. The app draws the zones where the
// dragged text would land and applies the nearest one's edits on release.
// r[impl app.code-drag]

/// One place a dragged piece of code may land.
#[derive(Debug, Clone)]
pub struct CodeDrag {
    /// What the drop does, the marker's tooltip and the status line.
    pub label: String,
    /// `move` (a statement to another slot of its block), `arg` (an
    /// argument to another position of its call), `param` (a parameter,
    /// every call site rewired), `extract` (an expression to a `let` above
    /// an enclosing statement).
    pub kind: &'static str,
    pub edits: Vec<Edit>,
    /// Byte offset in the *current* source where the dragged text would
    /// start after the drop, the zone's anchor.
    pub lands: usize,
}

/// What a press on code can drag: the grabbed span, a word for it, and
/// where it may go.
#[derive(Debug)]
pub struct CodeDrags {
    pub grab: Span,
    pub what: String,
    pub cands: Vec<CodeDrag>,
}

/// Statement-move slots offered on each side of the grabbed statement.
const MOVE_REACH: usize = 6;
/// Enclosing statements an expression may extract above.
const EXTRACT_DEPTH: usize = 3;

/// The drags available for the code at byte `offset`. `Ok(None)` when
/// nothing draggable is there (a blank, a keyword), `Err` when the page
/// doesn't solve as it stands, a drop zone is a program that checks, and
/// there is no baseline to check against.
pub fn code_drags(source: &str, offset: usize) -> Result<Option<CodeDrags>, String> {
    let (ast, res) = load(source)?;
    let map = SpanMap::of(&ast);
    // innermost call argument under the pointer: the narrowest drag
    if let Some(d) = arg_drags(source, &map, offset) {
        return Ok(Some(d));
    }
    if let Some(d) = param_drags(source, &ast, &res, &map, offset)? {
        return Ok(Some(d));
    }
    if let Some(d) = extract_drags(source, &map, offset) {
        return Ok(Some(d));
    }
    Ok(stmt_drags(source, &ast, &map, offset))
}

/// Byte spans of every statement, block, call (with its arguments) and
/// expression in the program, what the drags are computed from. A
/// visitor can't hand out `&'a` nodes, so the spans are the model.
struct SpanMap {
    stmts: Vec<Span>,
    blocks: Vec<Span>,
    /// `(call span, argument spans, any argument is named)`
    calls: Vec<(Span, Vec<Span>, bool)>,
    /// `(span, extractable)` of every expression
    exprs: Vec<(Span, bool)>,
}

impl SpanMap {
    fn of(ast: &Ast) -> Self {
        struct V(SpanMap);
        impl parse::Visitor for V {
            fn stmt(&mut self, s: &Stmt) {
                self.0.stmts.push(span_of(s));
            }
            fn expr(&mut self, e: &Expr) {
                let sp = span_of(e);
                match e.kind() {
                    ExprKind::Block(_) => self.0.blocks.push(sp),
                    ExprKind::Call(c) => self.0.calls.push((
                        sp,
                        c.arguments.iter().map(|a| span_of(&a.value)).collect(),
                        c.arguments.iter().any(|a| a.name.is_some()),
                    )),
                    _ => {}
                }
                self.0.exprs.push((sp, extractable(e)));
            }
        }
        let mut v = V(SpanMap {
            stmts: vec![],
            blocks: vec![],
            calls: vec![],
            exprs: vec![],
        });
        parse::walk_stmts(ast.own_stmts(), &mut v);
        v.0
    }

    /// The innermost block covering `offset`, or the whole file.
    fn block_at(&self, offset: usize, len: usize) -> Span {
        self.blocks
            .iter()
            .copied()
            .filter(|b| covers(*b, offset))
            .min_by_key(|b| b.len())
            .unwrap_or(Span::new(0, len))
    }

    /// The statements directly inside `block` (not in a nested block), in order.
    fn children(&self, block: Span, whole_file: bool) -> Vec<Span> {
        let mut out: Vec<Span> = self
            .stmts
            .iter()
            .copied()
            .filter(|s| within(*s, block) && (whole_file || *s != block))
            .filter(|s| {
                !self
                    .blocks
                    .iter()
                    .any(|b| *b != block && within(*b, block) && within(*s, *b) && *s != *b)
            })
            .collect();
        out.sort_by_key(|s| s.start);
        out.dedup();
        out
    }
}

fn covers(sp: Span, offset: usize) -> bool {
    sp.start <= offset && offset < sp.end
}

fn within(inner: Span, outer: Span) -> bool {
    outer.start <= inner.start && inner.end <= outer.end
}

/// An expression worth lifting into a `let`: computed, not a name, a
/// literal, a path or a block-shaped construct.
fn extractable(e: &Expr) -> bool {
    matches!(
        e.kind(),
        ExprKind::Call(_)
            | ExprKind::Evaluation(_)
            | ExprKind::Logical(_)
            | ExprKind::Equality(_)
            | ExprKind::FString(_)
            | ExprKind::Grouping(_)
            | ExprKind::Unary(_)
            | ExprKind::Range(_)
            | ExprKind::Coalescence(_)
            | ExprKind::If(_)
            | ExprKind::Access(parse::Access::Square { .. })
    )
}

/// `source` with `edits` applied (non-overlapping; applied last-first).
fn apply_edits(source: &str, edits: &[Edit]) -> String {
    let mut out = source.to_string();
    let mut sorted: Vec<&Edit> = edits.iter().collect();
    sorted.sort_by_key(|e| std::cmp::Reverse(e.start));
    for e in sorted {
        out.replace_range(e.start..e.end, &e.text);
    }
    out
}

/// Keep the candidates whose result still solves.
fn checked(source: &str, cands: Vec<CodeDrag>) -> Vec<CodeDrag> {
    cands
        .into_iter()
        .filter(|c| load(&apply_edits(source, &c.edits)).is_ok())
        .collect()
}

/// The byte after the line `at` sits on ends (past its `\n`), or the file's end.
fn next_line_start(src: &str, at: usize) -> usize {
    src[at..].find('\n').map_or(src.len(), |i| at + i + 1)
}

/// `sp` with its trailing `;` and the rest of its line, when the statement
/// owns whole lines (nothing but blanks, a `;` or a comment share them);
/// `None` when another statement sits on the same line.
fn whole_lines(src: &str, sp: Span) -> Option<Span> {
    let ls = line_start(src, sp.start);
    if !src[ls..sp.start].trim().is_empty() {
        return None;
    }
    let le = next_line_start(src, sp.end.min(src.len()));
    let tail = src[sp.end..le].trim();
    if !(tail.is_empty() || tail == ";" || tail.starts_with("//") || tail.starts_with("; //")) {
        return None;
    }
    Some(Span::new(ls, le))
}

/// A statement to another slot of its block.
fn stmt_drags(source: &str, _ast: &Ast, map: &SpanMap, offset: usize) -> Option<CodeDrags> {
    // the deepest statement list holding the offset
    let mut block = map.block_at(offset, source.len());
    let mut whole = block == Span::new(0, source.len());
    let mut sibs = map.children(block, whole);
    while !sibs.iter().any(|s| covers(*s, offset)) {
        // in a block's tail expression, or a block with no statement here:
        // climb to the enclosing block
        let outer = map
            .blocks
            .iter()
            .copied()
            .filter(|b| *b != block && within(block, *b))
            .min_by_key(|b| b.len());
        match outer {
            Some(b) if !whole => {
                block = b;
                sibs = map.children(block, false);
            }
            _ => {
                if whole {
                    return None;
                }
                block = Span::new(0, source.len());
                whole = true;
                sibs = map.children(block, true);
            }
        }
    }
    let i = sibs.iter().position(|s| covers(*s, offset))?;
    let lines = whole_lines(source, sibs[i])?;
    let text = &source[lines.start..lines.end];
    let text = if text.ends_with('\n') {
        text.to_string()
    } else {
        format!("{text}\n")
    };
    let n = sibs.len();
    let mut cands = vec![];
    let lo = i.saturating_sub(MOVE_REACH);
    let hi = (i + 1 + MOVE_REACH).min(n);
    for k in lo..=hi {
        if k == i || k == i + 1 {
            continue; // where it already is
        }
        // insertion point: the line start of sibling k, or past the last one
        let at = if k < n {
            line_start(source, sibs[k].start)
        } else {
            whole_lines(source, sibs[n - 1]).map_or(sibs[n - 1].end, |l| l.end)
        };
        let edits = vec![
            Edit {
                start: lines.start,
                end: lines.end,
                text: String::new(),
            },
            Edit {
                start: at,
                end: at,
                text: text.clone(),
            },
        ];
        let line_no = source[..at].matches('\n').count() + 1;
        let label = if k < n {
            format!("move above line {line_no}")
        } else {
            "move to the end of the block".to_string()
        };
        // the dragged lines land at `at`, less their own length when they
        // come from above it
        let lands = if at > lines.start {
            at - (lines.end - lines.start)
        } else {
            at
        };
        cands.push(CodeDrag {
            label,
            kind: "move",
            edits,
            lands,
        });
    }
    let what = source[sibs[i].start..sibs[i].end]
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .chars()
        .take(40)
        .collect();
    Some(CodeDrags {
        grab: sibs[i],
        what,
        cands: checked(source, cands),
    })
}

/// A call argument to another position of its call.
fn arg_drags(source: &str, map: &SpanMap, offset: usize) -> Option<CodeDrags> {
    let (_, args, named) = map
        .calls
        .iter()
        .filter(|(_, args, _)| args.iter().any(|a| covers(*a, offset)))
        .min_by_key(|(c, _, _)| c.len())?;
    if *named || args.len() < 2 {
        return None;
    }
    let i = args.iter().position(|a| covers(*a, offset))?;
    let grab = args[i];
    let mut cands = vec![];
    for j in 0..args.len() {
        if j == i {
            continue;
        }
        let (a, b) = (args[i], args[j]);
        let edits = vec![
            Edit {
                start: a.start,
                end: a.end,
                text: source[b.start..b.end].to_string(),
            },
            Edit {
                start: b.start,
                end: b.end,
                text: source[a.start..a.end].to_string(),
            },
        ];
        cands.push(CodeDrag {
            label: format!("swap with argument {}", j + 1),
            kind: "arg",
            edits,
            lands: b.start,
        });
    }
    Some(CodeDrags {
        grab,
        what: source[grab.start..grab.end].chars().take(40).collect(),
        cands: checked(source, cands),
    })
}

/// A parameter to another position of its signature, every call site's
/// arguments swap the same way.
fn param_drags(
    source: &str,
    ast: &Ast,
    res: &Resolutions,
    _map: &SpanMap,
    offset: usize,
) -> Result<Option<CodeDrags>, String> {
    let mut fns = vec![];
    fns_of(&top_slots(ast), &mut fns);
    for (_, f) in fns {
        // the signature's parens: right after the name (and type params)
        let after = f.name.location.span.end;
        let Some(open) = source[after..].find('(').map(|i| after + i) else {
            continue;
        };
        if source[after..open].contains('{') {
            continue;
        }
        let Some(params) = arg_spans(source, open) else {
            continue;
        };
        let Some(i) = params.iter().position(|p| covers(*p, offset)) else {
            continue;
        };
        let is_self = |p: &Span| source[p.start..p.end].trim() == "self";
        if is_self(&params[i]) || params.len() < 2 {
            return Ok(None);
        }
        // call sites: every ident resolving to this fn, followed by `(`
        let fdec = res.node_decs.get(&f.name.id).copied();
        struct All(Vec<(parse::NodeId, Span)>);
        impl parse::Visitor for All {
            fn ident(&mut self, i: &Ident) {
                self.0.push((i.id, i.location.span));
            }
        }
        let mut v = All(vec![]);
        parse::walk_stmts(ast.own_stmts(), &mut v);
        let mut sites: Vec<Vec<Span>> = vec![];
        for (id, sp) in v.0 {
            if fdec.is_none()
                || res.node_decs.get(&id) != fdec.as_ref()
                || sp == f.name.location.span
            {
                continue;
            }
            let rest = &source[sp.end..];
            let Some(k) = rest
                .char_indices()
                .find(|(_, c)| !c.is_whitespace())
                .map(|(k, _)| k)
            else {
                continue;
            };
            if rest.as_bytes()[k] != b'(' {
                continue;
            }
            if let Some(args) = arg_spans(source, sp.end + k) {
                sites.push(args);
            }
        }
        // `self` leads a method's params but not its call's args
        let skip = usize::from(is_self(&params[0]));
        let mut cands = vec![];
        for j in 0..params.len() {
            if j == i || is_self(&params[j]) {
                continue;
            }
            let swap = |a: Span, b: Span| {
                vec![
                    Edit {
                        start: a.start,
                        end: a.end,
                        text: source[b.start..b.end].to_string(),
                    },
                    Edit {
                        start: b.start,
                        end: b.end,
                        text: source[a.start..a.end].to_string(),
                    },
                ]
            };
            let mut edits = swap(params[i], params[j]);
            for args in &sites {
                if let (Some(a), Some(b)) = (args.get(i - skip), args.get(j - skip)) {
                    edits.extend(swap(*a, *b));
                }
            }
            cands.push(CodeDrag {
                label: format!(
                    "swap with parameter {} · {} call{} rewired",
                    j + 1 - skip,
                    sites.len(),
                    if sites.len() == 1 { "" } else { "s" }
                ),
                kind: "param",
                edits,
                lands: params[j].start,
            });
        }
        let grab = params[i];
        return Ok(Some(CodeDrags {
            grab,
            what: source[grab.start..grab.end].chars().take(40).collect(),
            cands: checked(source, cands),
        }));
    }
    Ok(None)
}

/// An expression to a `let` above an enclosing statement, one zone per
/// enclosing statement, out to [`EXTRACT_DEPTH`] levels.
fn extract_drags(source: &str, map: &SpanMap, offset: usize) -> Option<CodeDrags> {
    // the innermost extractable expression that isn't a whole statement
    let stmt_here = map
        .stmts
        .iter()
        .copied()
        .filter(|s| covers(*s, offset))
        .min_by_key(|s| s.len())?;
    let (grab, _) = map
        .exprs
        .iter()
        .copied()
        .filter(|(sp, ok)| *ok && covers(*sp, offset) && sp.len() > 1 && *sp != stmt_here)
        .filter(|(sp, _)| {
            // not the whole right-hand side of a `let` -- that's already a binding
            let rhs = source[stmt_here.start..sp.start].trim_end();
            !(rhs.starts_with("let ") && rhs.ends_with('='))
        })
        .min_by_key(|(sp, _)| sp.len())?;
    let text = &source[grab.start..grab.end];
    // a call names its `let` after the callee (`area(..)` → `area_value`),
    // anything else is `value`; either made unique in the file
    let head: String = text
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    let base = if !head.is_empty()
        && text[head.len()..].starts_with('(')
        && !head.chars().next().unwrap().is_ascii_digit()
    {
        format!("{}_value", head.to_lowercase())
    } else {
        "value".to_string()
    };
    let mut name = base.clone();
    let mut k = 1;
    while source.contains(&format!("let {name} ")) || source.contains(&format!(" {name} ")) {
        k += 1;
        name = format!("{base}{k}");
    }
    // the chain of statements enclosing the expression, innermost first
    let mut chain: Vec<Span> = map
        .stmts
        .iter()
        .copied()
        .filter(|s| within(grab, *s))
        .collect();
    chain.sort_by_key(|s| s.len());
    chain.truncate(EXTRACT_DEPTH);
    let mut cands = vec![];
    for s in chain {
        // a statement that opens its line takes the `let` on a line of its
        // own above; one sharing a line (`for … { s = s + x; }`) takes it
        // inline, just before itself, so it stays in the same scope
        let ls = line_start(source, s.start);
        let opens_line = source[ls..s.start].trim().is_empty();
        let at = if opens_line { ls } else { s.start };
        let indent = indent_of(source, s.start);
        let line_no = source[..at].matches('\n').count() + 1;
        let decl = if opens_line {
            format!("let {name} = {text};\n{indent}")
        } else {
            format!("let {name} = {text}; ")
        };
        let edits = vec![
            Edit {
                start: at,
                end: at,
                text: decl,
            },
            Edit {
                start: grab.start,
                end: grab.end,
                text: name.clone(),
            },
        ];
        cands.push(CodeDrag {
            label: format!("extract as `let {name}` above line {line_no}"),
            kind: "extract",
            edits,
            lands: at,
        });
    }
    Some(CodeDrags {
        grab,
        what: text.chars().take(40).collect(),
        cands: checked(source, cands),
    })
}

/// [`code_drags`] with UTF-16 offsets at the boundary.
pub fn code_drags_utf16(source: &str, offset: usize) -> Result<Option<CodeDrags>, String> {
    let Some(mut d) = code_drags(source, crate::symbols::byte_at(source, offset))? else {
        return Ok(None);
    };
    let u = |b: usize| crate::symbols::utf16_at(source, b);
    d.grab = Span::new(u(d.grab.start), u(d.grab.end));
    for c in &mut d.cands {
        c.lands = u(c.lands);
        for e in &mut c.edits {
            e.start = u(e.start);
            e.end = u(e.end);
        }
    }
    Ok(Some(d))
}

#[cfg(test)]
mod drag_tests {
    use super::*;

    fn at(src: &str, needle: &str) -> usize {
        src.find(needle).expect(needle)
    }

    fn applied(src: &str, c: &CodeDrag) -> String {
        apply_edits(src, &c.edits)
    }

    /// A statement moves to the slots of its block that still solve: a
    /// `let` can't go above what it reads, nor below what reads it.
    // r[verify app.code-drag]
    #[test]
    fn statement_moves_where_the_program_still_checks() {
        let src = "let a = 1;\nlet b = a + 1;\nlet c = 2;\nlet d = b + c;\nprint(d);\n";
        let d = code_drags(src, at(src, "let c")).unwrap().unwrap();
        assert_eq!(d.what, "let c = 2");
        let labels: Vec<&str> = d.cands.iter().map(|c| c.label.as_str()).collect();
        // above `let a` (line 1) and above `let b` (line 2): fine; below
        // `let d`, which reads `c`: not offered
        assert_eq!(
            labels,
            ["move above line 1", "move above line 2"],
            "{labels:?}"
        );
        assert_eq!(
            applied(src, &d.cands[0]),
            "let c = 2;\nlet a = 1;\nlet b = a + 1;\nlet d = b + c;\nprint(d);\n"
        );
        assert_eq!(d.cands[0].lands, 0);
        // `let b` can only go below `let a`
        let d = code_drags(src, at(src, "let b")).unwrap().unwrap();
        let labels: Vec<&str> = d.cands.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["move above line 4"], "{labels:?}");
    }

    #[test]
    fn statement_moves_inside_a_block() {
        let src = "fn f() -> int {\n    let x = 1;\n    let y = 2;\n    x + y\n}\nprint(f());\n";
        let d = code_drags(src, at(src, "let y")).unwrap().unwrap();
        let labels: Vec<&str> = d.cands.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels, ["move above line 2"], "{labels:?}");
        assert_eq!(
            applied(src, &d.cands[0]),
            "fn f() -> int {\n    let y = 2;\n    let x = 1;\n    x + y\n}\nprint(f());\n"
        );
    }

    /// An argument swaps with another position when the types allow it.
    #[test]
    fn argument_swaps_where_types_allow() {
        let src = "fn f(a: int, b: str) -> int { a }\nfn g(a: int, b: int) -> int { a - b }\nlet p = f(1, \"s\");\nlet q = g(3, 4);\n";
        assert!(
            code_drags(src, at(src, "\"s\""))
                .unwrap()
                .unwrap()
                .cands
                .is_empty(),
            "int/str won't swap"
        );
        let d = code_drags(src, at(src, "3, 4")).unwrap().unwrap();
        assert_eq!(d.what, "3");
        assert_eq!(d.cands.len(), 1);
        assert_eq!(d.cands[0].kind, "arg");
        assert!(applied(src, &d.cands[0]).contains("g(4, 3)"));
    }

    /// A parameter swap rewires every call.
    #[test]
    fn parameter_swap_rewires_calls() {
        let src =
            "fn sub(a: int, b: int) -> int { a - b }\nlet x = sub(5, 2);\nlet y = sub(x, 1);\n";
        let d = code_drags(src, at(src, "a: int")).unwrap().unwrap();
        assert_eq!(d.what, "a: int");
        assert_eq!(d.cands.len(), 1);
        assert_eq!(d.cands[0].kind, "param");
        assert!(
            d.cands[0].label.contains("2 calls rewired"),
            "{}",
            d.cands[0].label
        );
        assert_eq!(
            applied(src, &d.cands[0]),
            "fn sub(b: int, a: int) -> int { a - b }\nlet x = sub(2, 5);\nlet y = sub(1, x);\n"
        );
    }

    /// An expression extracts to a `let` above each enclosing statement.
    #[test]
    fn expression_extracts_above_enclosing_statements() {
        let src = "fn f(n: int) -> int {\n    let s = 0;\n    for i in 0 .. n { s = s + i * 2; }\n    s\n}\nprint(f(3));\n";
        let d = code_drags(src, at(src, "i * 2")).unwrap().unwrap();
        assert_eq!(d.what, "i * 2");
        let kinds: Vec<&str> = d.cands.iter().map(|c| c.kind).collect();
        assert!(kinds.iter().all(|k| *k == "extract"), "{kinds:?}");
        // above the assignment (inside the loop) solves; above the `for`
        // (outside, where `i` isn't bound) doesn't
        assert_eq!(
            d.cands.len(),
            1,
            "{:?}",
            d.cands.iter().map(|c| &c.label).collect::<Vec<_>>()
        );
        assert_eq!(
            applied(src, &d.cands[0]),
            "fn f(n: int) -> int {\n    let s = 0;\n    for i in 0 .. n { let value = i * 2; s = s + value; }\n    s\n}\nprint(f(3));\n"
        );
    }

    #[test]
    fn nothing_to_drag_on_a_blank() {
        let src = "let a = 1;\n\nlet b = 2;\n";
        assert!(code_drags(src, at(src, "\n\n") + 1).unwrap().is_none());
    }
}

#[cfg(test)]
mod load_timing {
    //! How long a solve costs with and without the cached library,
    //! run with `--nocapture` to read the numbers.
    use super::*;

    #[test]
    #[ignore = "timing probe: cargo test -p literate-eval --lib load_timing -- --ignored --nocapture"]
    fn library_versus_page() {
        let src = "let a = 1;\nlet b = a + 1;\nlet c = 2;\nlet d = b + c;\nprint(d);\nfn g(x: int, y: int) -> int { x - y }\nlet q = g(3, 4);\n";
        let t = std::time::Instant::now();
        let lib = crate::symbols::library();
        let built = t.elapsed();
        let t = std::time::Instant::now();
        for _ in 0..5 {
            let loaded = solve::load_files([("page", src)], &lib);
            assert!(loaded.errors.is_empty());
        }
        let solved = t.elapsed() / 5;
        let t = std::time::Instant::now();
        for _ in 0..3 {
            let _ = load(src).unwrap();
        }
        let cached = t.elapsed() / 3;
        let t = std::time::Instant::now();
        let _ = solve::load_files([("page", src)], &crate::symbols::library());
        let uncached = t.elapsed();
        // the fixed cost: an empty page, and a big one (the wost kit)
        let t = std::time::Instant::now();
        for _ in 0..5 {
            let _ = solve::load_files([("page", "")], &lib);
        }
        let empty = t.elapsed() / 5;
        let big = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/lessons/wost-kit.lina"),
        )
        .unwrap();
        let big = crate::splice_includes(&big, crate::shipped::resolver()).unwrap();
        // `MIMAS_PROFILE_LOOPS=n` repeats the big solve n times, enough
        // wall time for a sampling profiler (`samply record`) to see it
        let loops: u32 = std::env::var("LINA_PROFILE_LOOPS").or_else(|_| std::env::var("MIMAS_PROFILE_LOOPS"))
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3);
        let t = std::time::Instant::now();
        for _ in 0..loops {
            let _ = solve::load_files([("page", big.as_str())], &lib);
        }
        let big_t = t.elapsed() / loops;
        eprintln!(
            "TIMING library() = {built:?} · solve 7-line page = {solved:?} · load (cached) = {cached:?} · library()+solve = {uncached:?} · solve EMPTY page = {empty:?} · solve {}-line wost-kit = {big_t:?}",
            big.lines().count()
        );
    }
}
