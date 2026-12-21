//! Structural coverage for Mimas pages. The DO-178C ladder:
//!
//! - **statement**. Every statement (and block tail) ran;
//! - **decision/branch** (DAL C). Every `if`/`while`/guard/standalone
//!   `&&`/`||` evaluated both ways, every `match` arm and both sides of
//!   an `if let`/`while let` taken;
//! - **control coupling**. Every static call edge between user fns ran;
//! - **data coupling**. Every (writer fn, reader fn, field) pair: a fn
//!   that builds/assigns a struct field and another that reads it (by
//!   field name) both ran their sites;
//! - **MC/DC** (DAL A). Every condition of every boolean decision was
//!   shown to independently flip the outcome (unique-cause, masking
//!   allowed where short-circuit skipped a condition).
//!
//! DAL B = statement + decision + both couplings; DAL A adds MC/DC.
//!
//! [`instrument`] parses the source and rewrites it in place with probe
//! calls into the `cov` native module. Inline only, so line numbers
//! and `check` names stay put. Running the rewritten program fills a
//! [`CovHits`] fixture; [`Plan::report`] folds [`Hits`] back onto the
//! static plan. Hits merge, so many runs (checks, fuzz seeds, explorer
//! branches) accumulate into one report.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashSet, VecDeque};

use lina::native;
use lina::vm::{anon, api::Api, Ctx, RtResult};
use parse::{
    lex::Lexer, Access, Expr, ExprKind, FStringPart, FieldKey, Item, ItemKind, Literal, Parser,
    Stmt, StmtKind,
};
use serde::{Deserialize, Serialize};
use shared::{Located, Span};

// ── static plan ─────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PointKind {
    /// A statement or block tail.
    Stmt,
    /// A `match` arm's body.
    Arm { decision: usize },
    /// An `if let`/`while let` body.
    Then { decision: usize },
    /// An `if let`/`while let` scrutinee evaluation.
    Reach { decision: usize },
    /// A call from the enclosing fn to a user fn.
    Call { callee: String },
    /// A struct field read.
    Read { field: String },
    /// A struct field write (literal field or `x.f = …`).
    Write { field: String },
}

#[derive(Debug, Clone, Serialize)]
pub struct Point {
    #[serde(flatten)]
    pub kind: PointKind,
    pub span: (usize, usize),
    pub line: usize,
    pub func: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DecisionKind {
    If,
    While,
    Guard,
    /// A `&&`/`||` expression outside any branch condition.
    Bool,
    Match,
    IfLet,
}

#[derive(Debug, Clone, Serialize)]
pub struct Cond {
    pub span: (usize, usize),
    pub line: usize,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Decision {
    pub kind: DecisionKind,
    pub span: (usize, usize),
    pub line: usize,
    pub func: String,
    pub text: String,
    /// Leaf conditions, left to right, boolean decisions only.
    pub conds: Vec<Cond>,
    /// Arm points (`Match`) or `[reach, then]` (`IfLet`).
    pub points: Vec<usize>,
    /// Connective joining the leaves. `&&` sums leaf distances toward
    /// true, `||` toward false; `Mixed`/`Single` take the nearest leaf.
    pub conj: Conj,
    /// Bodies the true / false outcome leads into, a line target
    /// resolves to the innermost enclosing branch.
    pub then_span: Option<(usize, usize)>,
    pub else_span: Option<(usize, usize)>,
    /// The innermost enclosing branch `(decision, outcome)` that must
    /// be taken to reach this one, the search's approach level.
    pub parent: Option<(usize, bool)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Conj {
    Single,
    And,
    Or,
    Mixed,
}

/// The rewritten source plus everything its probes can report.
#[derive(Debug, Clone)]
pub struct Plan {
    /// The instrumented program, compile this instead of the page.
    pub text: String,
    pub points: Vec<Point>,
    pub decisions: Vec<Decision>,
    /// The bytes of the source the plan probes, the page's own text;
    /// anything outside it (the spliced includes ahead of it) runs
    /// uninstrumented.
    pub own: std::ops::Range<usize>,
}

fn span_of(x: &impl Located) -> Span {
    x.location().span
}

struct Edit {
    pos: usize,
    suffix: bool,
    seq: usize,
    text: String,
}

struct Inst<'a> {
    src: &'a str,
    own: std::ops::Range<usize>,
    /// Line starts of `src`, every probe point records its line, and a
    /// scan from byte 0 per point is quadratic on a big page.
    lines: crate::LineTable,
    edits: Vec<Edit>,
    points: Vec<Point>,
    decisions: Vec<Decision>,
    func: String,
    /// User fn names (bare and `Type::name`) and method names.
    fns: HashSet<String>,
    methods: HashSet<String>,
    /// Fields some user code writes, reads of other fields are host
    /// data and can't couple two user fns.
    written: HashSet<String>,
    /// True while inside a function (or top-level script) that calls
    /// `.zip(...)`: length guards and `.zip` operands must keep their raw
    /// AST shape so `ZipPolicy`'s static equal-length prover can see them.
    has_zip: bool,
    /// True while walking an expression whose AST shape feeds `ZipPolicy`'s
    /// symbolic length prover: suppress `cov::pass` wrappers and nested
    /// boolean decision wrappers.
    preserve_len: bool,
}

impl<'a> Inst<'a> {
    /// 1-based line of byte `pos`.
    fn line_of(&self, pos: usize) -> usize {
        self.lines.line_of(pos.min(self.src.len())) + 1
    }

    fn ok(&self, s: Span) -> bool {
        !s.is_synthetic()
            && s.start <= s.end
            && s.start >= self.own.start
            && s.end <= self.own.end
            && s.end <= self.src.len()
    }

    fn insert(&mut self, pos: usize, suffix: bool, text: String) {
        let seq = self.edits.len();
        self.edits.push(Edit {
            pos,
            suffix,
            seq,
            text,
        });
    }

    fn wrap(&mut self, s: Span, pre: String, post: &str) {
        self.insert(s.start, false, pre);
        self.insert(s.end, true, post.to_string());
    }

    /// Probe `p` on a value that fills a typed slot (a field, a body, a
    /// branch): `{ cov::hit(p); v }`. A block hands the slot's type on to
    /// its last expression, so a bare variant (`[ArrowUp, Key::W]`), a
    /// whole number in a `float` field or an atom still resolves there. A
    /// generic `cov::pass(p, v)` would hide that type from `v`.
    fn probe_value(&mut self, s: Span, p: usize) {
        self.wrap(s, format!("{{ cov::hit({p}); "), " }");
    }

    fn point(&mut self, kind: PointKind, s: Span) -> usize {
        self.points.push(Point {
            kind,
            span: (s.start, s.end),
            line: self.line_of(s.start),
            func: self.func.clone(),
        });
        self.points.len() - 1
    }

    fn text(&self, s: Span) -> String {
        self.src[s.start..s.end].to_string()
    }

    // ── items ──

    fn item(&mut self, item: &Item, prefix: &str) {
        if !self.ok(span_of(item)) {
            return;
        }
        match item.kind() {
            ItemKind::Function(f) => {
                let outer = std::mem::replace(&mut self.func, format!("{prefix}{}", f.name.lexeme));
                let outer_zip = std::mem::replace(&mut self.has_zip, expr_has_zip(&f.body));
                let outer_preserve = std::mem::replace(&mut self.preserve_len, false);
                self.body(&f.body);
                self.preserve_len = outer_preserve;
                self.has_zip = outer_zip;
                self.func = outer;
            }
            ItemKind::Impl(imp) => {
                let p = format!("{}::", imp.target.lexeme);
                for it in &imp.items {
                    self.item(it, &p);
                }
            }
            _ => {}
        }
    }

    /// A fn or closure body: a block gets statement probes, a bare
    /// expression counts as one statement.
    fn body(&mut self, e: &Expr) {
        // a generator `subscript` lowers to `__generator(|..| { body })`,
        // spanned from the `subscript` keyword: walk into the closure,
        // never wrap the declaration
        let generated = matches!(e.kind(), ExprKind::Call(c)
            if matches!(c.left.kind(), ExprKind::Ident(id) if id.lexeme == "__generator"));
        if generated {
            self.expr(e, false);
        } else if let ExprKind::Block(_) = e.kind() {
            self.expr(e, false);
        } else if self.ok(span_of(e)) {
            let p = self.point(PointKind::Stmt, span_of(e));
            self.probe_value(span_of(e), p);
            self.expr(e, false);
        }
    }

    fn stmts(&mut self, body: &[Stmt], tail: Option<&Expr>) {
        for st in body {
            let s = span_of(st);
            if let StmtKind::Item(it) = st.kind() {
                self.item(it, "");
                continue;
            }
            if matches!(st.kind(), StmtKind::Module(_) | StmtKind::Needs(_)) || !self.ok(s) {
                continue;
            }
            let p = self.point(PointKind::Stmt, s);
            self.insert(s.start, false, format!("cov::hit({p}); "));
            self.stmt(st);
        }
        if let Some(t) = tail {
            let s = span_of(t);
            if self.ok(s) {
                let p = self.point(PointKind::Stmt, s);
                self.insert(s.start, false, format!("cov::hit({p}); "));
            }
            self.expr(t, false);
        }
    }

    fn stmt(&mut self, st: &Stmt) {
        match st.kind() {
            StmtKind::Let(l) => {
                let prev = self.preserve_len;
                if self.has_zip && is_len_tracked_expr(&l.right) {
                    self.preserve_len = true;
                }
                self.expr(&l.right, false);
                self.preserve_len = prev;
                if let Some(e) = &l.else_branch {
                    self.expr(e, false);
                }
            }
            StmtKind::Assignment(a) => {
                if let Some(f) = dot_field(&a.left) {
                    if self.ok(span_of(&a.right)) {
                        let p = self.point(PointKind::Write { field: f }, span_of(&a.right));
                        self.probe_value(span_of(&a.right), p);
                    }
                }
                self.expr(&a.left, true);
                self.expr(&a.right, false);
            }
            StmtKind::Expr(e) => {
                if self.early_exit_len_guard(st, e) {
                    return;
                }
                self.expr(e, false);
            }
            StmtKind::Item(_) | StmtKind::Module(_) | StmtKind::Unit(_) | StmtKind::Needs(_) => {}
        }
    }

    fn record_len_decision(&mut self, kind: DecisionKind, cond: &Expr) -> usize {
        let s = span_of(cond);
        let d = self.opaque_decision(kind, s);
        let line = self.line_of(s.start);
        let text = self.text(s);
        self.decisions[d].conds.push(Cond {
            span: (s.start, s.end),
            line,
            text,
        });
        d
    }

    fn walk_len_expr(&mut self, e: &Expr) {
        let prev = self.preserve_len;
        self.preserve_len = true;
        self.expr(e, false);
        self.preserve_len = prev;
    }

    fn insert_branch_dec(&mut self, d: usize, body: &Expr, outcome: bool) {
        let span = span_of(body);
        let probe = format!(" cov::dec({d}, cov::begin({d}) && cov::cond({d}, 0, {outcome})); ");
        if matches!(body.kind(), ExprKind::Block(_)) && self.src[span.start..].starts_with('{') {
            self.insert(span.start + 1, false, probe);
        } else {
            self.wrap(span, format!("{{{probe}"), " }");
        }
    }

    /// Early-exit length guard (`if a.len() != b.len() { panic(...); }`) in a
    /// scope containing `.zip(...)`. `zip_check` requires both the raw
    /// condition AST and `else_expr.is_none()`, so record the decision's true
    /// outcome inside the exiting body and its false outcome right after the
    /// `if` statement on the fall-through path.
    fn early_exit_len_guard(&mut self, st: &Stmt, e: &Expr) -> bool {
        if !self.has_zip || self.desugared(e) {
            return false;
        }
        let ExprKind::If(i) = e.kind() else {
            return false;
        };
        if i.binding.is_some()
            || i.else_expr.is_some()
            || !has_len_cmp(&i.condition)
            || !always_exits(&i.main_body)
        {
            return false;
        }
        let cond_span = span_of(&i.condition);
        let body_span = span_of(&i.main_body);
        let st_span = span_of(st);
        if !self.ok(cond_span) || !self.ok(body_span) || !self.ok(st_span) {
            return false;
        }
        let d = self.record_len_decision(DecisionKind::If, &i.condition);
        self.bodies(d, &i.main_body, None);
        self.walk_len_expr(&i.condition);
        self.insert_branch_dec(d, &i.main_body, true);
        let rest = &self.src[st_span.end..];
        let ws = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        let after = if rest[ws..].starts_with(';') {
            st_span.end + ws + 1
        } else {
            st_span.end
        };
        self.insert(
            after,
            true,
            format!(" cov::dec({d}, cov::begin({d}) && cov::cond({d}, 0, false));"),
        );
        let prev = self.preserve_len;
        self.preserve_len = false;
        self.expr(&i.main_body, false);
        self.preserve_len = prev;
        true
    }

    // ── decisions ──

    /// Wrap a boolean decision: `cov::dec(D, cov::begin(D) && (…))`
    /// with each leaf condition as `cov::cond(D, k, leaf)`.
    fn decision(&mut self, kind: DecisionKind, e: &Expr) -> usize {
        let s = span_of(e);
        if !self.ok(s) {
            self.expr(e, false);
            return usize::MAX;
        }
        let mut leaves = Vec::new();
        flatten(e, &mut leaves);
        let d = self.decisions.len();
        self.decisions.push(Decision {
            kind,
            span: (s.start, s.end),
            line: self.line_of(s.start),
            func: self.func.clone(),
            text: self.text(s),
            conds: Vec::new(),
            points: Vec::new(),
            conj: conj(e),
            then_span: None,
            else_span: None,
            parent: None,
        });
        // The solver sees through dec's last argument. Open the row in
        // the first argument so an extra && cannot hide the false path
        // of a null guard or a disjunction.
        if leaves.iter().any(|leaf| match leaf.kind() {
            ExprKind::Is(_) => true,
            ExprKind::Equality(eq) => {
                matches!(eq.left.kind(), ExprKind::Literal(Literal::Null))
                    || matches!(eq.right.kind(), ExprKind::Literal(Literal::Null))
            }
            _ => false,
        }) {
            self.wrap(s, format!("cov::dec({{ cov::begin({d}); {d} }}, ("), "))");
        } else {
            self.wrap(s, format!("cov::dec({d}, cov::begin({d}) && ("), "))");
        }
        for (k, leaf) in leaves.iter().enumerate() {
            let ls = span_of(*leaf);
            let cond = Cond {
                span: (ls.start, ls.end),
                line: self.line_of(ls.start),
                text: self.text(ls),
            };
            self.decisions[d].conds.push(cond);
            // numeric comparisons also report how far they were from
            // flipping, the explorer's branch distance
            match leaf.kind() {
                // Null and `is` tests are type-system narrowing syntax, not
                // ordinary branch data. Keep their shape direct; the parent
                // decision still records the branch outcome.
                ExprKind::Equality(eq)
                    if matches!(eq.left.kind(), ExprKind::Literal(Literal::Null))
                        || matches!(eq.right.kind(), ExprKind::Literal(Literal::Null)) => {}
                ExprKind::Is(_) => {}
                ExprKind::Equality(eq)
                    if self.ok(span_of(&eq.left)) && self.ok(span_of(&eq.right)) =>
                {
                    let op = eq.op as u8;
                    self.wrap(ls, format!("cov::cmp({d}, {k}, {op}, "), ")");
                    self.wrap(span_of(&eq.left), "cov::lhs(".into(), ")");
                    self.wrap(span_of(&eq.right), "cov::rhs(".into(), ")");
                }
                _ => self.wrap(ls, format!("cov::cond({d}, {k}, "), ")"),
            }
            self.expr(leaf, false);
        }
        d
    }

    fn opaque_decision(&mut self, kind: DecisionKind, s: Span) -> usize {
        self.decisions.push(Decision {
            kind,
            span: (s.start, s.end),
            line: self.line_of(s.start),
            func: self.func.clone(),
            text: self.text(s).lines().next().unwrap_or("").to_string(),
            conds: Vec::new(),
            points: Vec::new(),
            conj: Conj::Single,
            then_span: None,
            else_span: None,
            parent: None,
        });
        self.decisions.len() - 1
    }

    fn bodies(&mut self, d: usize, then: &Expr, els: Option<&Expr>) {
        if let Some(dec) = self.decisions.get_mut(d) {
            let t = span_of(then);
            dec.then_span = Some((t.start, t.end));
            dec.else_span = els.map(|e| {
                let s = span_of(e);
                (s.start, s.end)
            });
        }
    }

    /// Probe at the top of a branch body, inside the `{` of a block,
    /// else wrapping the expression.
    fn branch_probe(&mut self, kind: PointKind, body: &Expr) -> Option<usize> {
        let s = span_of(body);
        if !self.ok(s) {
            return None;
        }
        let p = self.point(kind, s);
        if matches!(body.kind(), ExprKind::Block(_)) && self.src[s.start..].starts_with('{') {
            self.insert(s.start + 1, false, format!(" cov::hit({p});"));
        } else {
            self.probe_value(s, p);
        }
        Some(p)
    }

    /// `if let`/`while let`: the scrutinee counts reaches, the body its
    /// takes, the else outcome is `reach > then`.
    fn let_decision(&mut self, whole: Span, scrutinee: &Expr, body: &Expr) {
        if !self.ok(whole) || !self.ok(span_of(scrutinee)) {
            self.expr(scrutinee, false);
            self.expr(body, false);
            return;
        }
        let d = self.opaque_decision(DecisionKind::IfLet, whole);
        self.bodies(d, body, None);
        let r = self.point(PointKind::Reach { decision: d }, span_of(scrutinee));
        self.wrap(span_of(scrutinee), format!("cov::pass({r}, "), ")");
        self.expr(scrutinee, false);
        let t = self.branch_probe(PointKind::Then { decision: d }, body);
        self.decisions[d].points = vec![r];
        if let Some(t) = t {
            self.decisions[d].points.push(t);
        }
        self.expr(body, false);
    }

    // ── expressions ──

    /// `lvalue`: `e` is (part of) an assignment target, its field
    /// chain must stay a place, so no read probes wrap it.
    fn expr(&mut self, e: &Expr, lvalue: bool) {
        let s = span_of(e);
        if self.desugared(e) {
            return;
        }
        match e.kind() {
            ExprKind::If(i) => {
                let prev = self.preserve_len;
                self.preserve_len = false;
                if i.binding.is_some() {
                    self.let_decision(s, &i.condition, &i.main_body);
                } else if self.has_zip
                    && has_len_cmp(&i.condition)
                    && self.ok(span_of(&i.condition))
                    && self.ok(span_of(&i.main_body))
                    && i.else_expr.as_ref().is_none_or(|el| self.ok(span_of(el)))
                {
                    let d = self.record_len_decision(DecisionKind::If, &i.condition);
                    self.bodies(d, &i.main_body, i.else_expr.as_ref());
                    self.walk_len_expr(&i.condition);
                    self.insert_branch_dec(d, &i.main_body, true);
                    if let Some(el) = &i.else_expr {
                        self.insert_branch_dec(d, el, false);
                    } else {
                        self.insert(
                            span_of(&i.main_body).end,
                            true,
                            format!(
                                " else {{ cov::dec({d}, cov::begin({d}) && cov::cond({d}, 0, false)); }}"
                            ),
                        );
                    }
                    self.expr(&i.main_body, false);
                } else {
                    let d = self.decision(DecisionKind::If, &i.condition);
                    self.bodies(d, &i.main_body, i.else_expr.as_ref());
                    self.expr(&i.main_body, false);
                }
                if let Some(el) = &i.else_expr {
                    self.expr(el, false);
                }
                self.preserve_len = prev;
            }
            ExprKind::While(w) => {
                let prev = self.preserve_len;
                self.preserve_len = false;
                if w.binding.is_some() {
                    self.let_decision(s, &w.header, &w.body);
                } else if self.has_zip
                    && has_len_cmp(&w.header)
                    && self.ok(span_of(&w.header))
                    && self.ok(span_of(&w.body))
                {
                    let d = self.record_len_decision(DecisionKind::While, &w.header);
                    self.bodies(d, &w.body, None);
                    self.walk_len_expr(&w.header);
                    self.insert_branch_dec(d, &w.body, true);
                    self.expr(&w.body, false);
                } else {
                    let d = self.decision(DecisionKind::While, &w.header);
                    self.bodies(d, &w.body, None);
                    self.expr(&w.body, false);
                }
                self.preserve_len = prev;
            }
            ExprKind::Match(m) => {
                let prev = self.preserve_len;
                self.preserve_len = false;
                self.expr(&m.identity, false);
                let d = if self.ok(s) {
                    Some(self.opaque_decision(DecisionKind::Match, s))
                } else {
                    None
                };
                for case in &m.cases {
                    if let Some(g) = case.guard() {
                        if self.has_zip
                            && has_len_cmp(g)
                            && self.ok(span_of(g))
                            && self.ok(span_of(case.body()))
                        {
                            let gd = self.record_len_decision(DecisionKind::Guard, g);
                            self.walk_len_expr(g);
                            self.insert_branch_dec(gd, case.body(), true);
                        } else {
                            self.decision(DecisionKind::Guard, g);
                        }
                    }
                    if let Some(d) = d {
                        if let Some(p) =
                            self.branch_probe(PointKind::Arm { decision: d }, case.body())
                        {
                            self.decisions[d].points.push(p);
                        }
                    }
                    self.expr(case.body(), false);
                }
                self.preserve_len = prev;
            }
            ExprKind::Logical(l) => {
                if self.preserve_len {
                    self.expr(&l.left, false);
                    self.expr(&l.right, false);
                } else {
                    self.decision(DecisionKind::Bool, e);
                }
            }
            ExprKind::Block(b) => {
                let prev = self.preserve_len;
                self.preserve_len = false;
                self.stmts(&b.body, b.yielded_expr.as_ref());
                self.preserve_len = prev;
            }
            ExprKind::Closure(c) => {
                let prev = self.preserve_len;
                self.preserve_len = false;
                self.body(&c.body);
                self.preserve_len = prev;
            }
            // `&place` parses as `__borrow_place(place)`: the operand is a
            // place, so it walks as one (a probe there is not a place).
            ExprKind::Call(c) if matches!(c.left.kind(), ExprKind::Ident(id) if id.lexeme == "__borrow_place") => {
                for a in &c.arguments {
                    self.expr(&a.value, true);
                }
            }
            ExprKind::Call(c) => {
                if !self.preserve_len {
                    if let Some(callee) = self.callee(&c.left) {
                        if self.ok(s) {
                            let p = self.point(PointKind::Call { callee }, s);
                            self.wrap(s, format!("cov::pass({p}, "), ")");
                        }
                    }
                }
                let zip_call = self.has_zip && is_zip_call(c);
                match c.left.kind() {
                    // a method call: the receiver stays a place (a
                    // mutating method must see the real field)
                    ExprKind::Access(Access::Dot { left, .. }) => {
                        let prev = self.preserve_len;
                        if zip_call {
                            self.preserve_len = true;
                        }
                        self.expr(left, true);
                        self.preserve_len = prev;
                    }
                    _ => {
                        let prev = self.preserve_len;
                        self.preserve_len = false;
                        self.expr(&c.left, false);
                        self.preserve_len = prev;
                    }
                }
                for (idx, a) in c.arguments.iter().enumerate() {
                    let prev = self.preserve_len;
                    self.preserve_len = zip_call && idx == 0;
                    self.expr(&a.value, false);
                    self.preserve_len = prev;
                }
            }
            ExprKind::Access(a) => match a {
                Access::Dot { left, right, kind } => {
                    if !lvalue && !self.preserve_len && matches!(kind, parse::AccessKind::Direct) {
                        if let ExprKind::Ident(id) = right.kind() {
                            if self.written.contains(&id.lexeme) && self.ok(s) {
                                let p = self.point(
                                    PointKind::Read {
                                        field: id.lexeme.clone(),
                                    },
                                    s,
                                );
                                self.wrap(s, format!("cov::pass({p}, "), ")");
                            }
                        }
                    }
                    self.expr(left, lvalue);
                }
                Access::DoubleColon { left, .. } => self.expr(left, false),
                Access::Square { left, key, .. } => {
                    self.expr(left, lvalue);
                    let prev = self.preserve_len;
                    self.preserve_len = false;
                    self.expr(key, false);
                    self.preserve_len = prev;
                }
                Access::Identity { .. } => {}
            },
            ExprKind::Literal(l) => {
                let prev = self.preserve_len;
                self.preserve_len = false;
                match l {
                    Literal::Array(xs) | Literal::Tuple(xs) => {
                        for x in xs {
                            self.expr(x, false);
                        }
                    }
                    Literal::Record(fields) => {
                        for (_, v) in fields {
                            self.expr(v, false);
                        }
                    }
                    Literal::Struct(st) => {
                        for (key, v) in &st.fields {
                            if let FieldKey::Ident(k) = key {
                                let vs = span_of(v);
                                let ks = k.location.span;
                                let field = k.lexeme.clone();
                                if vs.start > ks.end && self.ok(vs) {
                                    let p = self.point(PointKind::Write { field }, vs);
                                    self.probe_value(vs, p);
                                } else if self.ok(ks) {
                                    // `W { net }` → `W { net = { cov::hit(p); net } }`
                                    let p = self.point(
                                        PointKind::Write {
                                            field: field.clone(),
                                        },
                                        ks,
                                    );
                                    self.wrap(ks, format!("{field} = {{ cov::hit({p}); "), " }");
                                }
                            }
                            self.expr(v, false);
                        }
                    }
                    _ => {}
                }
                self.preserve_len = prev;
            }
            ExprKind::Absolve(x) => {
                self.expr(&x.left, false);
                self.expr(&x.handler, false);
            }
            ExprKind::Catch(x) => {
                self.expr(&x.body, false);
                self.expr(&x.handler, false);
            }
            ExprKind::Break(x) => {
                if let Some(v) = &x.value {
                    self.expr(v, false);
                }
            }
            ExprKind::Return(x) => {
                if let Some(v) = &x.value {
                    self.expr(v, false);
                }
            }
            ExprKind::Collect(x) => self.expr(&x.value, false),
            ExprKind::Raise(x) => self.expr(&x.value, false),
            ExprKind::Equality(x) => {
                self.expr(&x.left, false);
                self.expr(&x.right, false);
            }
            ExprKind::Evaluation(x) => {
                self.expr(&x.left, false);
                self.expr(&x.right, false);
            }
            ExprKind::In(x) => {
                self.expr(&x.left, false);
                self.expr(&x.right, false);
            }
            ExprKind::Is(x) => self.expr(&x.left, false),
            ExprKind::Coalescence(x) => {
                self.expr(&x.left, false);
                self.expr(&x.right, false);
            }
            ExprKind::Range(x) => {
                self.expr(&x.start, false);
                self.expr(&x.end, false);
            }
            ExprKind::For(x) => {
                self.expr(&x.iterator, false);
                self.expr(&x.body, false);
            }
            ExprKind::Loop(x) => self.expr(&x.body, false),
            ExprKind::FString(x) => {
                for part in &x.parts {
                    if let FStringPart::Expr(v) = part {
                        self.expr(v, false);
                    }
                }
            }
            ExprKind::Grouping(x) => self.expr(&x.inner, lvalue),
            ExprKind::Unary(x) => self.expr(&x.right, false),
            ExprKind::Unwrap(x) => self.expr(&x.expr, lvalue),
            ExprKind::Propagate(x) => self.expr(&x.expr, false),
            ExprKind::Ident(_)
            | ExprKind::Continue(_)
            | ExprKind::Poison(_)
            | ExprKind::Atom(_) => {}
        }
    }

    /// Macro output (`assert!` → `{ if … }`) carries the call site's
    /// span on nodes the text doesn't spell — probing inside would
    /// splice into the macro's arguments. It runs as one opaque
    /// statement.
    fn desugared(&self, e: &Expr) -> bool {
        let s = span_of(e);
        if s.start >= self.src.len() {
            return false;
        }
        let head = &self.src[s.start..];
        let kw = match e.kind() {
            ExprKind::Block(_) => "{",
            ExprKind::If(_) => "if",
            ExprKind::While(_) => "while",
            ExprKind::Match(_) => "match",
            ExprKind::Loop(_) => "loop",
            ExprKind::For(_) => "for",
            _ => return false,
        };
        !head.starts_with(kw)
    }

    fn callee(&self, left: &Expr) -> Option<String> {
        match left.kind() {
            ExprKind::Ident(id) if self.fns.contains(&id.lexeme) => Some(id.lexeme.clone()),
            ExprKind::Access(Access::DoubleColon { left, right }) => {
                let ExprKind::Ident(t) = left.kind() else {
                    return None;
                };
                let name = format!("{}::{}", t.lexeme, right.lexeme);
                self.fns.contains(&name).then_some(name)
            }
            ExprKind::Access(Access::Dot { right, .. }) => match right.kind() {
                ExprKind::Ident(m) if self.methods.contains(&m.lexeme) => {
                    Some(format!(".{}", m.lexeme))
                }
                _ => None,
            },
            _ => None,
        }
    }
}

/// `x.f` / `x.y.f` as an assignment target → `f`.
fn dot_field(e: &Expr) -> Option<String> {
    match e.kind() {
        ExprKind::Access(Access::Dot { right, .. }) => match right.kind() {
            ExprKind::Ident(id) => Some(id.lexeme.clone()),
            _ => None,
        },
        ExprKind::Grouping(g) => dot_field(&g.inner),
        _ => None,
    }
}

/// Leaf conditions of a boolean decision: split `&&`/`||`, see through
/// parens and `!` that enclose further connectives.
fn flatten<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    match e.kind() {
        ExprKind::Logical(l) => {
            flatten(&l.left, out);
            flatten(&l.right, out);
        }
        ExprKind::Grouping(g) if has_logical(&g.inner) => flatten(&g.inner, out),
        ExprKind::Unary(u) if has_logical(&u.right) => flatten(&u.right, out),
        _ => out.push(e),
    }
}

fn conj(e: &Expr) -> Conj {
    fn ops(e: &Expr, out: &mut BTreeSet<bool>) {
        match e.kind() {
            ExprKind::Logical(l) => {
                out.insert(matches!(l.op, parse::LogicalOp::And));
                ops(&l.left, out);
                ops(&l.right, out);
            }
            ExprKind::Grouping(g) => ops(&g.inner, out),
            // `!` flips which connective a leaf sits under
            ExprKind::Unary(u) if has_logical(&u.right) => {
                out.insert(true);
                out.insert(false);
            }
            _ => {}
        }
    }
    let mut set = BTreeSet::new();
    ops(e, &mut set);
    match (set.contains(&true), set.contains(&false)) {
        (false, false) => Conj::Single,
        (true, false) => Conj::And,
        (false, true) => Conj::Or,
        (true, true) => Conj::Mixed,
    }
}

fn has_logical(e: &Expr) -> bool {
    match e.kind() {
        ExprKind::Logical(_) => true,
        ExprKind::Grouping(g) => has_logical(&g.inner),
        ExprKind::Unary(u) => has_logical(&u.right),
        _ => false,
    }
}

/// Pass 1: names a call or field probe can resolve against.
fn collect_names(stmts: &[Stmt], fns: &mut HashSet<String>, methods: &mut HashSet<String>) {
    fn item(it: &Item, prefix: &str, fns: &mut HashSet<String>, methods: &mut HashSet<String>) {
        match it.kind() {
            ItemKind::Function(f) => {
                fns.insert(format!("{prefix}{}", f.name.lexeme));
                if !prefix.is_empty() {
                    methods.insert(f.name.lexeme.clone());
                }
            }
            ItemKind::Impl(imp) => {
                let p = format!("{}::", imp.target.lexeme);
                for i in &imp.items {
                    item(i, &p, fns, methods);
                }
            }
            _ => {}
        }
    }
    for st in stmts {
        if let StmtKind::Item(it) = st.kind() {
            item(it, "", fns, methods);
        }
    }
}

struct Writes(HashSet<String>);

impl parse::Visitor for Writes {
    fn stmt(&mut self, st: &Stmt) {
        if let StmtKind::Assignment(a) = st.kind() {
            if let Some(f) = dot_field(&a.left) {
                self.0.insert(f);
            }
        }
    }
    fn expr(&mut self, e: &Expr) {
        if let ExprKind::Literal(Literal::Struct(st)) = e.kind() {
            for (k, _) in &st.fields {
                if let FieldKey::Ident(k) = k {
                    self.0.insert(k.lexeme.clone());
                }
            }
        }
    }
}

struct ZipScan(bool);

impl parse::Visitor for ZipScan {
    fn expr(&mut self, e: &Expr) {
        if let ExprKind::Call(c) = e.kind() {
            if is_zip_call(c) {
                self.0 = true;
            }
        }
    }
}

fn is_zip_call(c: &parse::Call) -> bool {
    matches!(
        c.left.kind(),
        ExprKind::Access(Access::Dot { right, .. })
            if matches!(
                right.kind(),
                ExprKind::Ident(id) if matches!(id.lexeme.as_str(), "zip" | "zip_with_policy")
            )
    )
}

fn expr_has_zip(e: &Expr) -> bool {
    let mut scan = ZipScan(false);
    parse::walk_expr(e, &mut scan);
    scan.0
}

fn is_len_access(e: &Expr) -> bool {
    match e.kind() {
        ExprKind::Grouping(g) => is_len_access(&g.inner),
        ExprKind::Access(Access::Dot { right, .. }) => {
            matches!(right.kind(), ExprKind::Ident(id) if id.lexeme == "len")
        }
        ExprKind::Call(c) if c.arguments.is_empty() => matches!(
            c.left.kind(),
            ExprKind::Access(Access::Dot { right, .. })
                if matches!(right.kind(), ExprKind::Ident(id) if id.lexeme == "len")
        ),
        _ => false,
    }
}

fn has_len_cmp(e: &Expr) -> bool {
    match e.kind() {
        ExprKind::Grouping(g) => has_len_cmp(&g.inner),
        ExprKind::Unary(u) if matches!(u.op, parse::UnaryOp::Not) => has_len_cmp(&u.right),
        ExprKind::Logical(l) => has_len_cmp(&l.left) || has_len_cmp(&l.right),
        ExprKind::Equality(eq) => is_len_access(&eq.left) || is_len_access(&eq.right),
        _ => false,
    }
}

fn always_exits(e: &Expr) -> bool {
    match e.kind() {
        ExprKind::Return(_) | ExprKind::Raise(_) => true,
        ExprKind::Grouping(g) => always_exits(&g.inner),
        ExprKind::Block(b) => {
            b.body.iter().any(|st| match st.kind() {
                StmtKind::Expr(inner) => always_exits(inner),
                _ => false,
            }) || b
                .yielded_expr
                .as_ref()
                .is_some_and(|tail| always_exits(tail))
        }
        ExprKind::Call(c) => matches!(c.left.kind(), ExprKind::Ident(id) if id.lexeme == "panic"),
        _ => false,
    }
}

fn is_len_tracked_expr(e: &Expr) -> bool {
    match e.kind() {
        ExprKind::Grouping(g) => is_len_tracked_expr(&g.inner),
        ExprKind::Unary(u) if matches!(u.op, parse::UnaryOp::Negative) => {
            is_len_tracked_expr(&u.right)
        }
        ExprKind::Range(_) | ExprKind::Access(Access::Dot { .. }) => true,
        ExprKind::Call(c) => matches!(
            c.left.kind(),
            ExprKind::Access(Access::Dot { right, .. })
                if matches!(
                    right.kind(),
                    ExprKind::Ident(id) if matches!(
                        id.lexeme.as_str(),
                        "list"
                            | "map"
                            | "each"
                            | "mapi"
                            | "running"
                            | "running_back"
                            | "reversed"
                            | "reverse"
                            | "sorted"
                            | "sorted_by"
                            | "shuffled"
                            | "integrate"
                            | "integrate_from"
                            | "differentiate_from"
                            | "delay"
                            | "delay_from"
                            | "neg"
                            | "iter"
                            | "before"
                            | "after"
                            | "forward_difference"
                            | "shift"
                            | "differentiate"
                            | "sum_before"
                            | "sum_before_from"
                            | "slice"
                            | "zip"
                            | "zip_with_policy"
                    )
                )
        ),
        _ => false,
    }
}

/// Parse `source` and rewrite it with coverage probes. Only the `own`
/// byte range (the page itself, the splice's suffix, after its
/// includes) is probed; `None` probes everything.
pub fn instrument(source: &str, own: Option<std::ops::Range<usize>>) -> Result<Plan, String> {
    let own = own
        .map(|r| r.start.min(source.len())..r.end.min(source.len()))
        .unwrap_or(0..source.len());
    let (ast, errs) = Parser::new_extending(Lexer::new(source, 0, "page".to_owned())).into_ast();
    if let Some(e) = errs.first() {
        return Err(format!("parse: {e}"));
    }
    let mut fns = HashSet::new();
    let mut methods = HashSet::new();
    collect_names(ast.own_stmts(), &mut fns, &mut methods);
    let mut w = Writes(HashSet::new());
    parse::walk_stmts(ast.own_stmts(), &mut w);
    let top_has_zip = ast.own_stmts().iter().any(|st| {
        if matches!(st.kind(), StmtKind::Item(_)) {
            return false;
        }
        let mut scan = ZipScan(false);
        parse::walk_stmt(st, &mut scan);
        scan.0
    });
    let mut inst = Inst {
        src: source,
        own: own.clone(),
        lines: crate::LineTable::new(source),
        edits: Vec::new(),
        points: Vec::new(),
        decisions: Vec::new(),
        func: "<top>".into(),
        fns,
        methods,
        written: w.0,
        has_zip: top_has_zip,
        preserve_len: false,
    };
    // top level: fn items get walked, loose statements (script pages)
    // count as statements, `check`s and consts stay untouched.
    for st in ast.own_stmts() {
        match st.kind() {
            StmtKind::Item(it) => inst.item(it, ""),
            StmtKind::Module(_) | StmtKind::Unit(_) | StmtKind::Needs(_) => {}
            _ => inst.stmts(std::slice::from_ref(st), None),
        }
    }
    let Inst {
        mut edits,
        points,
        mut decisions,
        ..
    } = inst;
    for d in 0..decisions.len() {
        let (a, b) = decisions[d].span;
        let mut best: Option<(usize, bool, usize)> = None;
        for (p, dec) in decisions.iter().enumerate() {
            for (span, want) in [(dec.then_span, true), (dec.else_span, false)] {
                if let Some((x, y)) = span {
                    if p != d && x <= a && b <= y && best.is_none_or(|q| y - x < q.2) {
                        best = Some((p, want, y - x));
                    }
                }
            }
        }
        decisions[d].parent = best.map(|(p, w, _)| (p, w));
    }
    edits.sort_by(|a, b| {
        a.pos.cmp(&b.pos).then_with(|| match (a.suffix, b.suffix) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            (true, true) => b.seq.cmp(&a.seq),
            (false, false) => a.seq.cmp(&b.seq),
        })
    });
    let mut text = String::with_capacity(source.len() * 2);
    // `use cov;` rides the first code line so every line number
    // survives: line 1, or the line after a leading ``` prose island
    // (inside the island it would be prose).
    let head = island_end(source);
    let mut at = 0;
    let mut used = false;
    for ed in &edits {
        if !used && ed.pos >= head {
            text.push_str(&source[at..head]);
            text.push_str("use cov; ");
            at = head;
            used = true;
        }
        text.push_str(&source[at..ed.pos]);
        text.push_str(&ed.text);
        at = ed.pos;
    }
    if !used {
        text.push_str(&source[at..head]);
        text.push_str("use cov; ");
        at = head;
    }
    text.push_str(&source[at..]);
    Ok(Plan {
        text,
        points,
        decisions,
        own,
    })
}

/// The byte offset just past a leading ``` prose island's closing
/// fence line, 0 when the source does not open with one.
fn island_end(source: &str) -> usize {
    if !source.starts_with("```") {
        return 0;
    }
    let mut off = source.find('\n').map_or(source.len(), |i| i + 1);
    while off < source.len() {
        let end = source[off..]
            .find('\n')
            .map_or(source.len(), |i| off + i + 1);
        if source[off..end].trim_end() == "```" {
            return end;
        }
        off = end;
    }
    0
}

// ── runtime ─────────────────────────────────────────────────────────

/// One evaluation of a boolean decision: each leaf's value (`-1` =
/// short-circuited) and the outcome.
pub type Row = (Vec<i8>, bool);

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecHits {
    pub t: u64,
    pub f: u64,
    pub rows: BTreeSet<Row>,
}

/// Plain-data probe counts, mergeable across runs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Hits {
    pub points: Vec<u64>,
    pub decs: Vec<DecHits>,
    /// Per `(decision, leaf)`: the closest the leaf came to evaluating
    /// `(true, false)`. 0 once it did. Numeric comparisons measure
    /// the operand gap; other leaves are 0/1.
    pub dist: BTreeMap<(usize, usize), (f64, f64)>,
    /// Point→point transition counts, in order, AFL's edge bitmap:
    /// a cell is `(edge, hit-count bucket)`, so the count has to be
    /// kept, not just the transition's presence. Finer than per-point
    /// coverage: two runs can hit the same statements along different
    /// paths.
    pub edges: BTreeMap<(usize, usize), u64>,
    /// Distinct values passed to `fuzz::set`, IJON's `IJON_SET`: each
    /// new value is its own obligation, so state the code's branches
    /// can't tell apart (which coin was grabbed) still reads as progress.
    #[serde(default)]
    pub sets: BTreeSet<String>,
}

/// A coverage obligation met, the explorer's novelty key.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Item_ {
    Point(usize),
    Outcome(usize, bool),
    Row(usize, Row),
    /// A `fuzz::set` value (its display form).
    Set(String),
}
pub use Item_ as CovItem;

impl Hits {
    pub fn merge(&mut self, o: &Hits) {
        if self.points.len() < o.points.len() {
            self.points.resize(o.points.len(), 0);
        }
        for (a, b) in self.points.iter_mut().zip(&o.points) {
            *a += b;
        }
        if self.decs.len() < o.decs.len() {
            self.decs.resize(o.decs.len(), DecHits::default());
        }
        for (a, b) in self.decs.iter_mut().zip(&o.decs) {
            a.t += b.t;
            a.f += b.f;
            a.rows.extend(b.rows.iter().cloned());
        }
        for (&k, &(t, f)) in &o.dist {
            near(&mut self.dist, k, t, f);
        }
        for (&e, &n) in &o.edges {
            *self.edges.entry(e).or_insert(0) += n;
        }
        self.sets.extend(o.sets.iter().cloned());
    }

    /// Branch distance of decision `d` from producing `want`. 0 once
    /// it has, `None` if no leaf of it was ever evaluated.
    pub fn distance(&self, d: usize, want: bool, conj: Conj, leaves: usize) -> Option<f64> {
        if let Some(dh) = self.decs.get(d) {
            if (want && dh.t > 0) || (!want && dh.f > 0) {
                return Some(0.0);
            }
        }
        // 1 - 1.001^-x: bounded like x/(x+1) but keeps a usable slope
        // out to gaps in the hundreds (positions, speeds, timers)
        let norm = |x: f64| 1.0 - 1.001f64.powf(-x);
        let per: Vec<Option<f64>> = (0..leaves.max(1))
            .map(|k| {
                self.dist
                    .get(&(d, k))
                    .map(|&(t, f)| norm(if want { t } else { f }))
            })
            .collect();
        if per.iter().all(Option::is_none) {
            return None;
        }
        let all = (conj == Conj::And && want) || (conj == Conj::Or && !want);
        Some(if all {
            per.iter().map(|x| x.unwrap_or(1.0)).sum()
        } else {
            per.iter().flatten().fold(f64::INFINITY, |a, &b| a.min(b))
        })
    }

    pub fn is_empty(&self) -> bool {
        self.points.iter().all(|&n| n == 0)
            && self.dist.is_empty()
            && self.edges.is_empty()
            && self.sets.is_empty()
            && self.decs.iter().all(|d| d.t == 0 && d.f == 0)
    }

    /// Every obligation this run touched.
    pub fn items(&self) -> Vec<CovItem> {
        let mut out = Vec::new();
        for (i, &n) in self.points.iter().enumerate() {
            if n > 0 {
                out.push(CovItem::Point(i));
            }
        }
        for (i, d) in self.decs.iter().enumerate() {
            if d.t > 0 {
                out.push(CovItem::Outcome(i, true));
            }
            if d.f > 0 {
                out.push(CovItem::Outcome(i, false));
            }
            for r in &d.rows {
                out.push(CovItem::Row(i, r.clone()));
            }
        }
        out.extend(self.sets.iter().cloned().map(CovItem::Set));
        out
    }
}

/// One completed `cov::cmp`, the `(decision, leaf)` site, the
/// `EqualityOp` (as `i64`), and both operands. AFL++ cmplog ships this
/// to a side channel; here it just accumulates in the fixture until a
/// fuzzer drains it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CmpRec {
    pub decision: usize,
    pub leaf: usize,
    pub op: i64,
    pub a: f64,
    pub b: f64,
}

/// The VM-side sink the `cov` natives write.
pub struct CovHits {
    hits: RefCell<Hits>,
    /// Open decision evaluations, innermost last: `(decision, leaves)`.
    open: RefCell<Vec<(usize, Vec<i8>)>>,
    /// Comparison operands awaiting their `cov::cmp`.
    operands: RefCell<Vec<Option<f64>>>,
    /// Recent completed comparisons, the cmplog buffer. Ring-bounded;
    /// survives `take` (a fuzzer drains it at its own pace).
    cmps: RefCell<VecDeque<CmpRec>>,
    /// The last point probe fired, edge tracking for `cov::hit`/`pass`.
    last_point: Cell<usize>,
    /// Whether `fuzz::` hints record, on only in instrumented programs,
    /// so a plain run never accumulates them.
    hints: Cell<bool>,
}

/// How many `CmpRec`s the ring holds before the oldest are dropped.
const CMP_LOG_CAP: usize = 4096;

impl Default for CovHits {
    fn default() -> Self {
        CovHits {
            hits: RefCell::default(),
            open: RefCell::default(),
            operands: RefCell::default(),
            cmps: RefCell::default(),
            last_point: Cell::new(usize::MAX),
            hints: Cell::new(false),
        }
    }
}

impl CovHits {
    /// Turn `fuzz::` hint recording on (instrumented compiles).
    pub fn record_hints(&self) {
        self.hints.set(true);
    }

    pub fn take(&self) -> Hits {
        self.open.borrow_mut().clear();
        self.operands.borrow_mut().clear();
        self.last_point.set(usize::MAX);
        std::mem::take(&mut *self.hits.borrow_mut())
    }

    /// Edge tracking for `hit`/`pass`: `(prev point, p)` counts up.
    fn edge(&self, p: usize) {
        let last = self.last_point.replace(p);
        if last != usize::MAX && last != p {
            *self.hits.borrow_mut().edges.entry((last, p)).or_insert(0) += 1;
        }
    }

    /// Record one comparison's operands, called by `cov::cmp` after the
    /// gap is taken.
    fn log_cmp(&self, r: CmpRec) {
        let mut cmps = self.cmps.borrow_mut();
        if cmps.len() >= CMP_LOG_CAP {
            cmps.pop_front();
        }
        cmps.push_back(r);
    }

    /// Drain the comparison log, the fuzzer's cmplog harvest.
    pub fn take_cmps(&self) -> Vec<CmpRec> {
        std::mem::take(&mut *self.cmps.borrow_mut()).into()
    }
}

pub(crate) fn near(
    m: &mut BTreeMap<(usize, usize), (f64, f64)>,
    k: (usize, usize),
    t: f64,
    f: f64,
) {
    let e = m.entry(k).or_insert((f64::INFINITY, f64::INFINITY));
    e.0 = e.0.min(t);
    e.1 = e.1.min(f);
}

/// A leaf with no numeric gap: reached, or infinitely far (normalizes
/// to 1).
fn flag(v: bool) -> (f64, f64) {
    if v {
        (0.0, f64::INFINITY)
    } else {
        (f64::INFINITY, 0.0)
    }
}

fn num(v: &lina::vm::Val) -> Option<f64> {
    match v {
        lina::vm::Val::Int(i) => Some(*i as f64),
        lina::vm::Val::Float(f) => Some(*f),
        _ => None,
    }
}

/// `(to_true, to_false)` for `a op b`, `op` is `EqualityOp as u8`.
fn gap(op: parse::EqualityOp, a: f64, b: f64) -> (f64, f64) {
    use parse::EqualityOp as E;
    const EPS: f64 = 1e-9;
    let pos = |x: f64| x.max(0.0);
    match op {
        E::Equal => ((a - b).abs(), if a == b { EPS } else { 0.0 }),
        E::NotEqual => (if a == b { EPS } else { 0.0 }, (a - b).abs()),
        E::Greater => (pos(b - a) + if a <= b { EPS } else { 0.0 }, pos(a - b)),
        E::GreaterOrEqual => (pos(b - a), pos(a - b) + if a >= b { EPS } else { 0.0 }),
        E::Less => (pos(a - b) + if a >= b { EPS } else { 0.0 }, pos(b - a)),
        E::LessOrEqual => (pos(a - b), pos(b - a) + if a <= b { EPS } else { 0.0 }),
    }
}

fn bump(v: &mut Vec<u64>, i: usize) {
    if v.len() <= i {
        v.resize(i + 1, 0);
    }
    v[i] += 1;
}

mod natives {
    use super::*;

    fn sink<'gc>(ctx: Ctx<'gc>) -> &'gc CovHits {
        ctx.fixture::<CovHits>()
    }

    /// `cov::hit(p)`, statement/branch probe.
    #[native]
    #[effects(doc)]
    pub fn hit<'gc>(ctx: Ctx<'gc>, p: i64) {
        let s = sink(ctx);
        bump(&mut s.hits.borrow_mut().points, p as usize);
        s.edge(p as usize);
    }

    /// `cov::pass(p, v)`, probe that hands `v` through.
    #[native]
    #[effects(doc)]
    pub fn pass<'gc>(ctx: Ctx<'gc>, p: i64, v: anon::T<'gc>) -> anon::T<'gc> {
        let s = sink(ctx);
        bump(&mut s.hits.borrow_mut().points, p as usize);
        s.edge(p as usize);
        v
    }

    /// `cov::begin(d)`, a decision evaluation opens; always true.
    #[native]
    #[effects(doc)]
    pub fn begin<'gc>(ctx: Ctx<'gc>, d: i64) -> bool {
        sink(ctx).open.borrow_mut().push((d as usize, Vec::new()));
        true
    }

    /// `cov::lhs(v)` / `cov::rhs(v)`, stash a comparison operand.
    #[native]
    #[effects(doc)]
    pub fn lhs<'gc>(ctx: Ctx<'gc>, v: anon::T<'gc>) -> anon::T<'gc> {
        sink(ctx).operands.borrow_mut().push(num(&v.0));
        v
    }

    #[native]
    #[effects(doc)]
    pub fn rhs<'gc>(ctx: Ctx<'gc>, v: anon::T<'gc>) -> anon::T<'gc> {
        sink(ctx).operands.borrow_mut().push(num(&v.0));
        v
    }

    /// `cov::cmp(d, k, op, v)`, a comparison leaf: `cond` plus the
    /// operand gap to either outcome.
    #[native]
    #[effects(doc)]
    pub fn cmp<'gc>(ctx: Ctx<'gc>, d: i64, k: i64, op: i64, v: bool) -> bool {
        let s = sink(ctx);
        let (b, a) = {
            let mut ops = s.operands.borrow_mut();
            (ops.pop().flatten(), ops.pop().flatten())
        };
        let ops = [
            parse::EqualityOp::Equal,
            parse::EqualityOp::NotEqual,
            parse::EqualityOp::Greater,
            parse::EqualityOp::GreaterOrEqual,
            parse::EqualityOp::Less,
            parse::EqualityOp::LessOrEqual,
        ];
        let key = (d as usize, k as usize);
        match (a, b, ops.iter().find(|o| **o as i64 == op)) {
            (Some(a), Some(b), Some(&o)) => {
                let (t, f) = gap(o, a, b);
                near(&mut s.hits.borrow_mut().dist, key, t, f);
                s.log_cmp(CmpRec {
                    decision: d as usize,
                    leaf: k as usize,
                    op,
                    a,
                    b,
                });
            }
            _ => {
                let (t, f) = flag(v);
                near(&mut s.hits.borrow_mut().dist, key, t, f);
            }
        }
        leaf(s, d, k, v);
        v
    }

    /// `cov::cond(d, k, v)`, leaf `k` of decision `d` evaluated to `v`.
    #[native]
    #[effects(doc)]
    pub fn cond<'gc>(ctx: Ctx<'gc>, d: i64, k: i64, v: bool) -> bool {
        let s = sink(ctx);
        let (t, f) = flag(v);
        near(
            &mut s.hits.borrow_mut().dist,
            (d as usize, k as usize),
            t,
            f,
        );
        leaf(s, d, k, v);
        v
    }

    fn leaf(s: &CovHits, d: i64, k: i64, v: bool) {
        let mut open = s.open.borrow_mut();
        if let Some((_, leaves)) = open.iter_mut().rev().find(|(id, _)| *id == d as usize) {
            let k = k as usize;
            if leaves.len() <= k {
                leaves.resize(k + 1, -1);
            }
            leaves[k] = v as i8;
        }
    }

    /// `cov::dec(d, v)`, decision `d` closed with outcome `v`.
    #[native]
    #[effects(doc)]
    pub fn dec<'gc>(ctx: Ctx<'gc>, d: i64, v: bool) -> bool {
        let s = sink(ctx);
        let d = d as usize;
        let leaves = {
            let mut open = s.open.borrow_mut();
            open.iter()
                .rposition(|(id, _)| *id == d)
                .map(|i| open.remove(i).1)
                .unwrap_or_default()
        };
        let mut h = s.hits.borrow_mut();
        if h.decs.len() <= d {
            h.decs.resize(d + 1, DecHits::default());
        }
        let dh = &mut h.decs[d];
        if v {
            dh.t += 1;
        } else {
            dh.f += 1;
        }
        dh.rows.insert((leaves, v));
        v
    }
}

mod hints {
    use super::*;

    /// `fuzz::set(v)`, count each distinct `v` as its own coverage
    /// item (IJON's `IJON_SET`). A no-op outside instrumented runs.
    #[native]
    #[effects(doc)]
    pub fn set<'gc>(ctx: Ctx<'gc>, v: anon::T<'gc>) -> RtResult<()> {
        let s = ctx.fixture::<CovHits>();
        if s.hints.get() {
            let key = ctx.display(v.0)?;
            s.hits.borrow_mut().sets.insert(key);
        }
        Ok(())
    }
}

/// Register the `fuzz` hint module, every game program can call it.
pub fn install_hints<'gc>(api: &mut Api<'_, 'gc>) {
    let mut m = api.module("fuzz");
    m.add(hints::set);
}

/// Register the `cov` module, only instrumented programs call it.
pub fn install<'gc>(api: &mut Api<'_, 'gc>) {
    let mut m = api.module("cov");
    m.add(natives::hit);
    m.add(natives::pass);
    m.add(natives::begin);
    m.add(natives::cond);
    m.add(natives::cmp);
    m.add(natives::lhs);
    m.add(natives::rhs);
    m.add(natives::dec);
}

/// Drain a VM's probe counts.
pub fn take_hits(vm: &lina::Vm) -> Hits {
    vm.fixture::<CovHits>().take()
}

/// Drain a VM's comparison-operand log (the cmplog buffer, see
/// [`CmpRec`]).
pub fn take_cmps(vm: &lina::Vm) -> Vec<CmpRec> {
    vm.fixture::<CovHits>().take_cmps()
}

// ── report ──────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, Default, Serialize, PartialEq, Eq)]
pub struct Ratio {
    pub hit: usize,
    pub total: usize,
}

impl Ratio {
    pub fn full(&self) -> bool {
        self.hit == self.total
    }
    fn add(&mut self, ok: bool) {
        self.total += 1;
        self.hit += ok as usize;
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub stmt: Ratio,
    pub branch: Ratio,
    pub mcdc: Ratio,
    pub control: Ratio,
    pub data: Ratio,
    /// DAL C, decision/branch complete.
    pub dal_c: bool,
    /// DAL B, c + statement + control and data coupling complete.
    pub dal_b: bool,
    /// DAL A, b + MC/DC complete.
    pub dal_a: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CondCov {
    pub text: String,
    pub span: (usize, usize),
    /// An independence pair was seen: two rows differing in this leaf
    /// (every other evaluated leaf equal) with opposite outcomes.
    pub shown: bool,
    pub pair: Option<(usize, usize)>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DecisionCov {
    pub kind: DecisionKind,
    pub span: (usize, usize),
    pub line: usize,
    pub func: String,
    pub text: String,
    /// Outcomes seen / possible — `[true, false]` for booleans and
    /// `if let`, one per arm for `match`.
    pub outcomes: Vec<bool>,
    pub conds: Vec<CondCov>,
    /// Distinct evaluation vectors. `-1` short-circuited.
    pub rows: Vec<Row>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Edge {
    pub caller: String,
    pub callee: String,
    pub hits: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Coupling {
    pub field: String,
    pub writer: String,
    pub reader: String,
    pub covered: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LineState {
    Full,
    Partial,
    None,
}

#[derive(Debug, Clone, Serialize)]
pub struct LineCov {
    pub line: usize,
    pub state: LineState,
    /// Hover text, what on this line is still open.
    pub tip: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CovReport {
    pub summary: Summary,
    pub lines: Vec<LineCov>,
    pub decisions: Vec<DecisionCov>,
    pub edges: Vec<Edge>,
    pub couplings: Vec<Coupling>,
    /// Statement spans never executed.
    pub missed: Vec<(usize, usize)>,
}

/// Unique-cause MC/DC with masking: rows `a`, `b` show leaf `k` when
/// both evaluated `k` differently, the outcomes differ, and every other
/// leaf both evaluated agrees (a short-circuited leaf is masked).
fn independence(rows: &[Row], k: usize) -> Option<(usize, usize)> {
    let at = |r: &Row, j: usize| r.0.get(j).copied().unwrap_or(-1);
    for (i, a) in rows.iter().enumerate() {
        for (j, b) in rows.iter().enumerate().skip(i + 1) {
            if a.1 == b.1 || at(a, k) < 0 || at(b, k) < 0 || at(a, k) == at(b, k) {
                continue;
            }
            let n = a.0.len().max(b.0.len());
            if (0..n)
                .filter(|&m| m != k)
                .all(|m| at(a, m) < 0 || at(b, m) < 0 || at(a, m) == at(b, m))
            {
                return Some((i, j));
            }
        }
    }
    None
}

impl Plan {
    pub fn report(&self, src: &str, h: &Hits) -> CovReport {
        let pt = |i: usize| h.points.get(i).copied().unwrap_or(0);
        let mut stmt = Ratio::default();
        let mut missed = Vec::new();
        for (i, p) in self.points.iter().enumerate() {
            if p.kind == PointKind::Stmt {
                stmt.add(pt(i) > 0);
                if pt(i) == 0 {
                    missed.push(p.span);
                }
            }
        }
        let mut branch = Ratio::default();
        let mut mcdc = Ratio::default();
        let mut decisions = Vec::new();
        for (d, dec) in self.decisions.iter().enumerate() {
            let dh = h.decs.get(d).cloned().unwrap_or_default();
            let outcomes = match dec.kind {
                DecisionKind::Match => dec.points.iter().map(|&p| pt(p) > 0).collect(),
                DecisionKind::IfLet => {
                    let reach = dec.points.first().map_or(0, |&p| pt(p));
                    let then = dec.points.get(1).map_or(0, |&p| pt(p));
                    vec![then > 0, reach > then]
                }
                _ => vec![dh.t > 0, dh.f > 0],
            };
            for &o in &outcomes {
                branch.add(o);
            }
            let rows: Vec<Row> = dh.rows.iter().cloned().collect();
            let conds = dec
                .conds
                .iter()
                .enumerate()
                .map(|(k, c)| {
                    let pair = independence(&rows, k);
                    mcdc.add(pair.is_some());
                    CondCov {
                        text: c.text.clone(),
                        span: c.span,
                        shown: pair.is_some(),
                        pair,
                    }
                })
                .collect();
            decisions.push(DecisionCov {
                kind: dec.kind,
                span: dec.span,
                line: dec.line,
                func: dec.func.clone(),
                text: dec.text.clone(),
                outcomes,
                conds,
                rows,
            });
        }
        // control coupling: static call edges
        let mut edge_map: BTreeMap<(String, String), u64> = BTreeMap::new();
        // data coupling: field → (writer fns hit?, reader fns hit?)
        let mut writes: BTreeMap<&str, BTreeMap<&str, bool>> = BTreeMap::new();
        let mut reads: BTreeMap<&str, BTreeMap<&str, bool>> = BTreeMap::new();
        for (i, p) in self.points.iter().enumerate() {
            match &p.kind {
                PointKind::Call { callee } => {
                    *edge_map
                        .entry((p.func.clone(), callee.clone()))
                        .or_default() += pt(i);
                }
                PointKind::Write { field } => {
                    *writes.entry(field).or_default().entry(&p.func).or_default() |= pt(i) > 0;
                }
                PointKind::Read { field } => {
                    *reads.entry(field).or_default().entry(&p.func).or_default() |= pt(i) > 0;
                }
                _ => {}
            }
        }
        let mut control = Ratio::default();
        let edges: Vec<Edge> = edge_map
            .into_iter()
            .map(|((caller, callee), hits)| {
                control.add(hits > 0);
                Edge {
                    caller,
                    callee,
                    hits,
                }
            })
            .collect();
        let mut data = Ratio::default();
        let mut couplings = Vec::new();
        for (field, ws) in &writes {
            let Some(rs) = reads.get(field) else {
                continue;
            };
            for (w, wok) in ws {
                for (r, rok) in rs {
                    if w == r {
                        continue;
                    }
                    let covered = *wok && *rok;
                    data.add(covered);
                    couplings.push(Coupling {
                        field: field.to_string(),
                        writer: w.to_string(),
                        reader: r.to_string(),
                        covered,
                    });
                }
            }
        }
        let lines = self.lines(src, h, &decisions);
        let dal_c = branch.full();
        let dal_b = dal_c && stmt.full() && control.full() && data.full();
        let dal_a = dal_b && mcdc.full();
        CovReport {
            summary: Summary {
                stmt,
                branch,
                mcdc,
                control,
                data,
                dal_c,
                dal_b,
                dal_a,
            },
            lines,
            decisions,
            edges,
            couplings,
            missed,
        }
    }

    fn lines(&self, src: &str, h: &Hits, decisions: &[DecisionCov]) -> Vec<LineCov> {
        let pt = |i: usize| h.points.get(i).copied().unwrap_or(0);
        // line → (anything ran, everything done, open notes)
        let mut by: BTreeMap<usize, (bool, bool, Vec<String>)> = BTreeMap::new();
        for (i, p) in self.points.iter().enumerate() {
            if p.kind != PointKind::Stmt {
                continue;
            }
            let e = by.entry(p.line).or_insert((false, true, Vec::new()));
            if pt(i) > 0 {
                e.0 = true;
            } else {
                e.1 = false;
                if !e.2.iter().any(|n| n == "statement never ran") {
                    e.2.push("statement never ran".into());
                }
            }
        }
        for d in decisions {
            let e = by.entry(d.line).or_insert((false, true, Vec::new()));
            if d.outcomes.iter().any(|&o| o) {
                e.0 = true;
            }
            let label = match d.kind {
                DecisionKind::Match => "match",
                DecisionKind::IfLet => "if let",
                DecisionKind::If => "if",
                DecisionKind::While => "while",
                DecisionKind::Guard => "guard",
                DecisionKind::Bool => "bool",
            };
            if !d.outcomes.iter().all(|&o| o) {
                e.1 = false;
                let missing = match d.kind {
                    DecisionKind::Match => {
                        let n = d.outcomes.iter().filter(|&&o| !o).count();
                        format!("{label}: {n} arm(s) never taken")
                    }
                    _ => {
                        let which = if !d.outcomes[0] { "true" } else { "false" };
                        format!("{label} `{}`: never {which}", short(&d.text))
                    }
                };
                e.2.push(missing);
            }
            if d.conds.len() > 1 {
                let open: Vec<&str> = d
                    .conds
                    .iter()
                    .filter(|c| !c.shown)
                    .map(|c| c.text.as_str())
                    .collect();
                if !open.is_empty() {
                    e.1 = false;
                    e.2.push(format!(
                        "MC/DC: {} not shown independent",
                        open.iter()
                            .map(|t| format!("`{}`", short(t)))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
            }
        }
        let _ = src;
        by.into_iter()
            .map(|(line, (ran, done, notes))| LineCov {
                line,
                state: if done {
                    LineState::Full
                } else if ran {
                    LineState::Partial
                } else {
                    LineState::None
                },
                tip: if notes.is_empty() {
                    "covered".into()
                } else {
                    notes.join("\n")
                },
            })
            .collect()
    }
}

fn short(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > 40 {
        format!("{}…", s.chars().take(39).collect::<String>())
    } else {
        s
    }
}

/// Compile an instrumented plan with the full eval-path library.
pub fn compile(plan: &Plan) -> Result<lina::Vm, String> {
    let mut vm = lina::vm::Vm::compile(&plan.text, |api| {
        crate::runtime::install(api, crate::runtime::Runtime::Notebook);
        install(api);
    })
    .map_err(|e| e.to_string())?;
    vm.set_mem_budget(crate::eval_mem_budget());
    Ok(vm)
}

/// Run every `check` on the page under instrumentation and report the
/// structural coverage they reach, the page's own test suite as the
/// coverage driver.
pub fn run_checks(source: &str) -> Result<(CovReport, crate::RunReport), String> {
    let plan = instrument(source, None)?;
    let (hits, run) = check_hits(&plan)?;
    Ok((plan.report(source, &hits), run))
}

/// Execute every check of `plan`'s page and gather the probe counts.
pub fn check_hits(plan: &Plan) -> Result<(Hits, crate::RunReport), String> {
    let mut vm = compile(plan)?;
    crate::run_top_level_for_checks(&mut vm);
    let mut hits = Hits::default();
    let mut results = Vec::new();
    let mut ops = 0u64;
    for check in literate_page::checks::matching(&plan.text, None, None) {
        let name = check.name.clone();
        vm.set_op_budget(crate::CHECK_OP_BUDGET);
        let r = vm.call_fn_result(&name);
        // the check's own spend (check.ops)
        let check_ops = crate::CHECK_OP_BUDGET - vm.ops_left();
        ops += check_ops;
        // operands the failing assert recorded — drained per case like
        // `run_filtered`, so a stale record can't attribute to a later check
        let operands = vm
            .fixture::<lina::vm::fixtures::Witnesses>()
            .take()
            .map(|w| w.operands)
            .unwrap_or_default();
        let (ok, message) = match &r {
            Ok(lina::vm::Captured::Bool(true)) => (true, "ok".to_string()),
            Ok(lina::vm::Captured::Bool(false)) => (false, "assertion failed".to_string()),
            Ok(other) => (false, format!("check produced {other:?}, expected true")),
            Err(e) => (
                false,
                format!("runtime: {}", e.to_string().lines().next().unwrap_or("")),
            ),
        };
        hits.merge(&take_hits(&vm));
        if r.is_err() {
            vm = compile(plan)?;
            crate::run_top_level_for_checks(&mut vm);
        }
        results.push(crate::CheckResult {
            check,
            ok,
            message,
            fx: Vec::new(),
            sandbox: false,
            operands,
            draws: Vec::new(),
            tape: None,
            ops: check_ops,
            not_reached: false,
        });
    }
    Ok((
        hits,
        crate::RunReport {
            compile_error: None,
            results,
            compile_warnings: Vec::new(),
            fx: Vec::new(),
            top_level_error: None,
            ops,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::Key;

    fn cov(src: &str) -> CovReport {
        let (rep, run) = run_checks(src).unwrap_or_else(|e| panic!("{e}"));
        assert!(run.compile_error.is_none(), "{:?}", run.compile_error);
        for r in &run.results {
            assert!(r.ok, "check line {} failed: {}", r.check.line, r.message);
        }
        rep
    }

    #[test]
    fn instrumented_text_keeps_lines_and_checks() {
        let src =
            "fn sign(n: int) -> int {\n    if n < 0 { return -1; }\n    1\n}\ncheck sign(3) == 1\n";
        let plan = instrument(src, None).unwrap();
        assert_eq!(plan.text.lines().count(), src.lines().count());
        assert!(plan.text.contains("check sign(3) == 1"));
        assert!(
            plan.text.contains(
                "cov::dec(0, cov::begin(0) && (cov::cmp(0, 0, 4, cov::lhs(n) < cov::rhs(0))))"
            ),
            "{}",
            plan.text
        );
    }

    #[test]
    #[ignore = "emitcov diagnostic: even bare option null narrowing currently fails"]
    fn narrowing_wrapper_probe_matrix() {
        let pre = "fn f() -> bool { true }\nlet ts = [1.0]\nlet t = ts.get(0)\n";
        let body = " { t - 1.0; }\n";
        let cases = [
            ("bare", "if t != null"),
            ("and_const", "if true && t != null"),
            ("and_opaque", "if f() && t != null"),
            ("begin", "if cov::begin(0) && t != null"),
            ("dec", "if cov::dec(0, t != null)"),
            ("nested", "if cov::dec(0, cov::begin(0) && (t != null))"),
        ];
        let mut failed = Vec::new();
        for (name, cond) in cases {
            let src = format!("use cov;\n{pre}{cond}{body}");
            if let Err(e) = lina::vm::Vm::compile(&src, |api| {
                crate::runtime::install(api, crate::runtime::Runtime::Notebook);
                install(api);
            }) {
                failed.push(format!(
                    "{name}: {}",
                    e.to_string().lines().next().unwrap_or("error")
                ));
            }
        }
        assert!(failed.is_empty(), "{}", failed.join("\n"));
    }

    #[test]
    #[ignore = "emitcov diagnostic: coverage narrowing depends on unsolved bare option narrowing"]
    fn instrumented_null_narrowing_still_compiles() {
        let src = "let ts = [1.0]\nlet t = ts.get(0)\nif t != null { t - 1.0; }\nif t != null && t > 0.0 { t - 1.0; }\n";
        let plan = instrument(src, None).expect("instrument");
        compile(&plan).unwrap_or_else(|e| panic!("{e}\n{}", plan.text));
    }

    #[test]
    fn statement_and_branch_coverage() {
        let src = "fn sign(n: int) -> int {\n    if n < 0 {\n        return -1;\n    }\n    1\n}\ncheck sign(3) == 1\n";
        let rep = cov(src);
        let d = &rep.decisions[0];
        assert_eq!(d.outcomes, vec![false, true]);
        assert_eq!(rep.summary.branch, Ratio { hit: 1, total: 2 });
        assert!(!rep.summary.dal_c);
        // `return -1;` never ran
        assert_eq!(rep.summary.stmt.total - rep.summary.stmt.hit, 1);
        let l3 = rep.lines.iter().find(|l| l.line == 3).unwrap();
        assert_eq!(l3.state, LineState::None);
        let l2 = rep.lines.iter().find(|l| l.line == 2).unwrap();
        assert_eq!(l2.state, LineState::Partial);
        assert!(l2.tip.contains("never true"), "{}", l2.tip);

        let both = format!("{src}check sign(-2) == -1\n");
        let rep = cov(&both);
        assert!(rep.summary.stmt.full() && rep.summary.branch.full());
        assert!(rep.summary.dal_c);
        assert!(rep.lines.iter().all(|l| l.state == LineState::Full));
    }

    /// `a || b`: flipping the overall outcome once each way (decision
    /// coverage) does not show `b` matters; MC/DC needs the n + 1 = 3
    /// vectors {F F → F, T - → T, F T → T}.
    #[test]
    fn mcdc_needs_independent_pairs() {
        let base = "fn any(a: bool, b: bool) -> bool {\n    if a || b { true } else { false }\n}\n";
        let dc = format!("{base}check any(true, false)\ncheck !any(false, false)\n");
        let rep = cov(&dc);
        let d = &rep.decisions[0];
        assert_eq!(d.outcomes, vec![true, true]);
        assert!(rep.summary.dal_c);
        assert_eq!(d.conds.len(), 2);
        assert!(d.conds[0].shown, "a flips F,F→T,-");
        assert!(!d.conds[1].shown, "b never flipped the outcome alone");
        assert!(!rep.summary.dal_a);
        assert!(
            rep.lines[0].tip.contains("MC/DC")
                || rep.lines.iter().any(|l| l.tip.contains("MC/DC: `b`"))
        );

        let full = format!("{dc}check any(false, true)\n");
        let rep = cov(&full);
        let d = &rep.decisions[0];
        assert!(d.conds.iter().all(|c| c.shown), "{:?}", d.rows);
        assert_eq!(rep.summary.mcdc, Ratio { hit: 2, total: 2 });
        assert!(rep.summary.dal_a, "{:?}", rep.summary);
    }

    /// Short-circuit rows record the skipped leaf as -1.
    #[test]
    fn short_circuit_rows() {
        let src = "fn both(a: bool, b: bool) -> bool {\n    a && b\n}\ncheck !both(false, true)\ncheck both(true, true)\ncheck !both(true, false)\n";
        let rep = cov(src);
        let d = &rep.decisions[0];
        assert_eq!(d.kind, DecisionKind::Bool);
        assert!(d.rows.contains(&(vec![0], false)), "{:?}", d.rows);
        assert!(d.rows.contains(&(vec![1, 1], true)));
        assert!(d.rows.contains(&(vec![1, 0], false)));
        assert!(rep.summary.mcdc.full());
    }

    #[test]
    fn match_arms_and_if_let() {
        let src = r#"
fn name(n: int) -> str {
    match n {
        0 => "zero",
        1 => { "one" },
        _ => "many",
    }
}
fn five(n: int) -> int {
    if let 5 = n { 1 } else { 0 }
}
check name(0) == "zero"
check name(5) == "many"
check five(5) == 1
"#;
        let rep = cov(src);
        let m = rep
            .decisions
            .iter()
            .find(|d| d.kind == DecisionKind::Match)
            .unwrap();
        assert_eq!(m.outcomes, vec![true, false, true]);
        let il = rep
            .decisions
            .iter()
            .find(|d| d.kind == DecisionKind::IfLet)
            .unwrap();
        assert_eq!(il.outcomes, vec![true, false]);
        let src2 = format!("{src}check name(1) == \"one\"\ncheck five(2) == 0\n");
        let rep = cov(&src2);
        assert!(rep.summary.branch.full(), "{:?}", rep.decisions);
    }

    #[test]
    fn control_and_data_coupling() {
        let src = r#"
struct P { x: int, y: int }
fn make(n: int) -> P { P { x = n, y = n * 2 } }
fn sum(p: P) -> int { p.x + p.y }
fn twice(n: int) -> int { sum(make(n)) * 2 }
fn unused(n: int) -> int { make(n).x }
check twice(1) == 6
"#;
        let rep = cov(src);
        let e = |c: &str, d: &str| {
            rep.edges
                .iter()
                .find(|e| e.caller == c && e.callee == d)
                .unwrap()
        };
        assert!(e("twice", "sum").hits > 0);
        assert!(e("twice", "make").hits > 0);
        assert_eq!(e("unused", "make").hits, 0);
        assert_eq!(rep.summary.control, Ratio { hit: 2, total: 3 });
        let c = |w: &str, r: &str, f: &str| {
            rep.couplings
                .iter()
                .find(|c| c.writer == w && c.reader == r && c.field == f)
                .unwrap()
                .covered
        };
        assert!(c("make", "sum", "x"));
        assert!(c("make", "sum", "y"));
        assert!(!c("make", "unused", "x"));
        assert!(!rep.summary.dal_b);
    }

    #[test]
    fn shorthand_field_writes_couple() {
        let src = r#"
struct P { x: int }
fn make(x: int) -> P { P { x } }
fn get(p: P) -> int { p.x }
check get(make(1)) == 1
"#;
        let rep = cov(src);
        let hit = rep
            .couplings
            .iter()
            .find(|c| c.writer == "make" && c.reader == "get" && c.field == "x")
            .unwrap();
        assert!(hit.covered);
    }

    /// Every bundled game page still compiles and runs its first frames
    /// with probes in, the rewrite must never change what a page means.
    #[test]
    fn game_pages_run_instrumented() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
        let (mut ran, mut fired) = (0, 0);
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("lina") {
                continue;
            }
            let own = std::fs::read_to_string(&path).unwrap();
            let Ok(src) = crate::splice_includes(&own, crate::shipped::resolver()) else {
                continue;
            };
            let Ok(mut plain) = crate::game::Game::compile(&src) else {
                continue;
            };
            plain.set_rng_seed(7);
            let name = path.display();
            let at = crate::own_start(&src, &own);
            let plan =
                instrument(&src, Some(at..src.len())).unwrap_or_else(|e| panic!("{name}: {e}"));
            let mut g = crate::game::Game::compile_cov(&plan)
                .unwrap_or_else(|e| panic!("{name}: {e}\n{}", plan.text));
            g.set_rng_seed(7);
            let mut total = Hits::default();
            for f in 0..20 {
                let input = crate::game::Input {
                    held: if f % 4 < 2 {
                        vec![Key::Space]
                    } else {
                        vec![Key::ArrowLeft]
                    },
                    dt: 1.0 / 60.0,
                    ..Default::default()
                };
                let a = plain.feed_and_frame(input.clone(), Vec::new());
                let b = g.feed_and_frame(input, Vec::new());
                assert_eq!(a.is_ok(), b.is_ok(), "{name} frame {f}: {a:?} vs {b:?}");
                if let (Ok(a), Ok(b)) = (&a, &b) {
                    if let Some(i) = (0..a.len().max(b.len())).find(|&i| a.get(i) != b.get(i)) {
                        panic!(
                            "{name} frame {f}: prim {i} differs: {:?} vs {:?}",
                            a.get(i),
                            b.get(i)
                        );
                    }
                }
                total.merge(&g.take_hits());
                if a.is_err() || plain.finished {
                    break;
                }
            }
            ran += 1;
            fired += !total.is_empty() as usize;
        }
        assert!(ran >= 10, "only {ran} pages ran");
        assert!(fired >= 10, "probes fired on only {fired} pages");
    }

    #[test]
    fn instrumented_zip_equal_length_guards_compile_and_cover() {
        let src = r#"struct Pair { a: [int], b: [int] }
struct Bag { n: int }
impl Bag {
    fn len(self) -> int { self.n }
}
fn make_pair(a: [int], b: [int]) -> Pair { Pair { a, b } }
fn zip_early_exit(xs: [int]) -> [(int, int)] {
    let evens: [int] = [x for x in xs if x mod 2 == 0]
    let doubled: [int] = [x * 2 for x in evens]
    if evens.len() != doubled.len() {
        panic("length mismatch");
    }
    evens.zip(doubled)
}
fn zip_branch(xs: [int], ys: [int]) -> [(int, int)] {
    if xs.len() == ys.len() {
        xs.zip(ys)
    } else {
        []
    }
}
fn zip_fields(p: Pair) -> [(int, int)] {
    let a = p.a;
    if p.a.len() != p.b.len() {
        panic("field length mismatch");
    }
    a.zip(p.b)
}
check Bag { n = 2 }.len() == 2
check zip_early_exit([1, 2, 3, 4]) == [(2, 4), (4, 8)]
check zip_branch([1, 2], [3, 4]) == [(1, 3), (2, 4)]
check zip_branch([1], [2, 3]) == []
check zip_fields(make_pair([1, 2], [3, 4])) == [(1, 3), (2, 4)]
"#;
        let plan = instrument(src, None).expect("instrument");
        assert_eq!(plan.text.lines().count(), src.lines().count());
        let rep = cov(src);
        let early = rep
            .decisions
            .iter()
            .find(|d| d.func == "zip_early_exit" && d.text.contains("evens.len()"))
            .unwrap();
        assert_eq!(early.outcomes, vec![false, true]);
        let branch = rep
            .decisions
            .iter()
            .find(|d| d.func == "zip_branch")
            .unwrap();
        assert_eq!(branch.outcomes, vec![true, true]);
        let fields = rep
            .decisions
            .iter()
            .find(|d| d.func == "zip_fields")
            .unwrap();
        assert_eq!(fields.outcomes, vec![false, true]);
    }

    #[test]
    fn hits_merge_and_items() {
        let mut a = Hits::default();
        a.points = vec![1, 0];
        let mut b = Hits::default();
        b.points = vec![0, 2, 1];
        b.decs = vec![DecHits {
            t: 1,
            f: 0,
            rows: [(vec![1], true)].into_iter().collect(),
        }];
        a.merge(&b);
        assert_eq!(a.points, vec![1, 2, 1]);
        assert_eq!(
            a.items(),
            vec![
                CovItem::Point(0),
                CovItem::Point(1),
                CovItem::Point(2),
                CovItem::Outcome(0, true),
                CovItem::Row(0, (vec![1], true)),
            ]
        );
    }
}
