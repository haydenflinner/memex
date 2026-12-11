//! The write trace — the Whyline table. Replay, never record: a Mimas run
//! is deterministic given its inputs, so the "tape" of a run is the source
//! itself. [`instrument`] rewrites a page the way [`coverage::instrument`]
//! does, splicing a `tr::w(site, …)` pass-through around every `let`/`=`
//! right-hand side. Running the rewritten text fills a [`Writes`] fixture
//! with the written values as [`Inspect`] trees — seq order, one row per
//! write, `kind`/`name`/`func`/`line`/`pos`/`end`/`value`/`ty` columns —
//! and `tr::frame()` hands them back *inside the same program* as a real
//! `DataFrame`, so `query { }` answers "why did X get this value" with the
//! stock PRQL verbs:
//!
//! ```lina
//! let t = tr::frame();
//! query { t  filter name == "score"  sort -seq  take 1 }
//! ```
//!
//! The probe metadata lives in the plan, not the bytecode: `tr::w` carries
//! only a site index, so nothing quoted ever reaches the source.
//! `tr::on`/`tr::off`/`tr::clear` scope the recording for a "trace the last
//! N statements" slice.

use std::cell::{Cell, RefCell};
use std::ops::Range;

use lina::native;
use lina::vm::{Inspect, anon, api::Api, Ctx};
#[cfg(feature = "pl")]
use lina::vm::RtErr;
use parse::{Item, ItemKind, Parser, Stmt, StmtKind, components::Pat, lex::Lexer};
use shared::{Located, Span};

// ── static plan ─────────────────────────────────────────────────────

/// What one write site can report: the `kind` is `let` for a binding's
/// first write, `set` for a later assignment (`x = …`, `w.score = …`,
/// `a[i] = …`).
#[derive(Debug, Clone)]
pub struct Site {
    pub kind: &'static str,
    /// The binding or assignment-target text: `x`, `w.score`, `a[i]`,
    /// a destructuring pattern's own text.
    pub name: String,
    /// The innermost enclosing fn (`Type::name` for a method), `<top>`
    /// at the page's top level.
    pub func: String,
    /// 1-based line of the write statement in the *original* source.
    pub line: usize,
    /// The write statement's byte span in the original source.
    pub span: (usize, usize),
}

/// The rewritten source plus the site table its `tr::w(N, …)` probes index.
#[derive(Debug, Clone)]
pub struct TracePlan {
    /// The instrumented program — compile this instead of the page.
    pub text: String,
    pub sites: Vec<Site>,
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

struct Sites<'a> {
    src: &'a str,
    own: Range<usize>,
    lines: crate::LineTable,
    edits: Vec<Edit>,
    sites: Vec<Site>,
    /// `(name, item span)` of every fn item, for the `func` column.
    fns: Vec<(String, Span)>,
    /// `(target, item span)` of every impl, so a method's func reads
    /// `Type::name`.
    impls: Vec<(String, Span)>,
}

impl<'a> Sites<'a> {
    fn ok(&self, s: Span) -> bool {
        !s.is_synthetic()
            && s.start <= s.end
            && s.start >= self.own.start
            && s.end <= self.own.end
            && s.end <= self.src.len()
    }

    fn line_of(&self, pos: usize) -> usize {
        self.lines.line_of(pos.min(self.src.len())) + 1
    }

    fn text(&self, s: Span) -> String {
        self.src[s.start..s.end].to_string()
    }

    /// The stmt's source really opens with `kw` — a desugar's nodes carry
    /// call-site spans on text they don't spell, and splicing a probe
    /// inside a macro's argument text corrupts its input. Same guard
    /// coverage's `desugared` applies to compound exprs.
    fn head_is(&self, s: Span, kw: &str) -> bool {
        self.src[s.start..].trim_start().starts_with(kw)
    }

    fn wrap(&mut self, s: Span, pre: String, post: &str) {
        let seq = self.edits.len();
        self.edits.push(Edit {
            pos: s.start,
            suffix: false,
            seq,
            text: pre,
        });
        self.edits.push(Edit {
            pos: s.end,
            suffix: true,
            seq: seq + 1,
            text: post.to_string(),
        });
    }

    /// One write site: record it, wrap the written expression in
    /// `tr::w(N, …)` so its value reaches the fixture at run time. The
    /// walk visits an item before its body, so `fns`/`impls` already
    /// hold every enclosing span and `func` resolves here.
    fn site(&mut self, kind: &'static str, name: String, stmt: Span, rhs: Span) {
        let i = self.sites.len();
        self.sites.push(Site {
            kind,
            name,
            func: self.func_of(stmt.start),
            line: self.line_of(stmt.start),
            span: (stmt.start, stmt.end),
        });
        self.wrap(rhs, format!("tr::w({i}, "), ")");
    }

    /// A `let`'s bound name: the single ident it binds, else the
    /// pattern's own source text (`(a, b)`, `W { x, y }`).
    fn pat_name(&self, pat: &Pat) -> String {
        if let Some(id) = pat.as_ident() {
            return id.lexeme.clone();
        }
        self.text(span_of(pat)).trim().to_string()
    }
}

impl parse::Visitor for Sites<'_> {
    fn stmt(&mut self, st: &Stmt) {
        let s = span_of(st);
        match st.kind() {
            StmtKind::Let(l) => {
                if self.ok(s) && self.ok(span_of(&l.right)) && self.head_is(s, "let") {
                    let name = self.pat_name(&l.left);
                    self.site("let", name, s, span_of(&l.right));
                }
            }
            StmtKind::Assignment(a) => {
                if self.ok(s) && self.ok(span_of(&a.right)) {
                    let name = self.text(span_of(&a.left)).trim().to_string();
                    self.site("set", name, s, span_of(&a.right));
                }
            }
            _ => {}
        }
    }

    fn item(&mut self, it: &Item) {
        if !self.ok(span_of(it)) {
            return;
        }
        match it.kind() {
            ItemKind::Function(f) => self.fns.push((f.name.lexeme.clone(), span_of(it))),
            ItemKind::Impl(imp) => self.impls.push((imp.target.lexeme.clone(), span_of(it))),
            _ => {}
        }
    }
}

impl Sites<'_> {
    /// The innermost fn item whose span holds `at`, `Type::`-prefixed
    /// when it sits inside an impl; `<top>` outside every fn.
    fn func_of(&self, at: usize) -> String {
        let f = self
            .fns
            .iter()
            .filter(|(_, s)| s.start <= at && at <= s.end)
            .min_by_key(|(_, s)| s.end - s.start);
        match f {
            Some((name, fs)) => {
                let imp = self
                    .impls
                    .iter()
                    .filter(|(_, s)| s.start <= fs.start && fs.end <= s.end)
                    .min_by_key(|(_, s)| s.end - s.start);
                match imp {
                    Some((t, _)) => format!("{t}::{name}"),
                    None => name.clone(),
                }
            }
            None => "<top>".into(),
        }
    }
}

/// Parse `source` and rewrite every `let`/`=` right-hand side with a
/// `tr::w` probe. `own` bounds probing to the page's own bytes, as in
/// [`coverage::instrument`]; `None` probes everything.
pub fn instrument(source: &str, own: Option<Range<usize>>) -> Result<TracePlan, String> {
    let own = own
        .map(|r| r.start.min(source.len())..r.end.min(source.len()))
        .unwrap_or(0..source.len());
    let (ast, errs) = Parser::new_extending(Lexer::new(source, 0, "page".to_owned())).into_ast();
    if let Some(e) = errs.first() {
        return Err(format!("parse: {e}"));
    }
    let mut inst = Sites {
        src: source,
        own,
        lines: crate::LineTable::new(source),
        edits: Vec::new(),
        sites: Vec::new(),
        fns: Vec::new(),
        impls: Vec::new(),
    };
    parse::walk_stmts(ast.own_stmts(), &mut inst);
    let Sites {
        mut edits, sites, ..
    } = inst;
    edits.sort_by(|a, b| {
        a.pos.cmp(&b.pos).then_with(|| match (a.suffix, b.suffix) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            (true, true) => b.seq.cmp(&a.seq),
            (false, false) => a.seq.cmp(&b.seq),
        })
    });
    let mut text = String::with_capacity(source.len() * 2);
    // `use tr;` rides line 1 so every line number survives
    text.push_str("use tr; ");
    let mut at = 0;
    for ed in &edits {
        text.push_str(&source[at..ed.pos]);
        text.push_str(&ed.text);
        at = ed.pos;
    }
    text.push_str(&source[at..]);
    Ok(TracePlan { text, sites })
}

// ── runtime ─────────────────────────────────────────────────────────

/// One recorded write: the site it came from and the value as an
/// [`Inspect`] tree (the same shape `echo`/env panes snapshot — gc-free
/// and name-labeled, so it outlives the frame that made it).
pub struct Write {
    pub site: u32,
    pub value: Inspect,
}

/// The writes an instrumented run has made so far. Like [`Prints`](lina::vm::fixtures::Prints)
/// this is a per-Vm fixture the probes fill and the host (or `tr::frame`,
/// in-program) drains; `on` gates recording so a `tr::off()`/`tr::on()`
/// pair scopes a slice of the run, `dropped` counts rows past [`Writes::CAP`].
pub struct Writes {
    pub on: Cell<bool>,
    sites: RefCell<Vec<Site>>,
    rows: RefCell<Vec<Write>>,
    pub dropped: Cell<usize>,
}

impl Default for Writes {
    fn default() -> Self {
        Self {
            on: Cell::new(true),
            sites: RefCell::new(Vec::new()),
            rows: RefCell::new(Vec::new()),
            dropped: Cell::new(0),
        }
    }
}

impl Writes {
    /// Generous — a per-frame game loop writes sixty rows a second, and
    /// the trace is a replay artifact, so a cap beats an unbounded log.
    pub const CAP: usize = 16384;

    /// The plan's site table — `compile` installs it before the run so
    /// `tr::w(N, …)` can resolve its metadata.
    pub fn set_sites(&self, sites: Vec<Site>) {
        *self.sites.borrow_mut() = sites;
    }

    fn push(&self, site: u32, value: Inspect) {
        let mut rows = self.rows.borrow_mut();
        if rows.len() < Self::CAP {
            rows.push(Write { site, value });
        } else {
            self.dropped.set(self.dropped.get() + 1);
        }
    }

    /// The recorded writes, site-resolved, in `seq` order.
    fn rows(&self) -> Vec<Row> {
        let sites = self.sites.borrow();
        self.rows
            .borrow()
            .iter()
            .enumerate()
            .map(|(seq, w)| {
                let s = sites.get(w.site as usize);
                Row {
                    seq: seq as i64,
                    kind: s.map(|s| s.kind).unwrap_or("?").to_string(),
                    name: s.map(|s| s.name.clone()).unwrap_or_default(),
                    func: s.map(|s| s.func.clone()).unwrap_or_default(),
                    line: s.map(|s| s.line as i64).unwrap_or(0),
                    span: s.map(|s| s.span).unwrap_or((0, 0)),
                    text: crate::value_text(&w.value),
                    ty: ty_tag(&w.value),
                }
            })
            .collect()
    }

    /// The trace as a real `DataFrame` — what `tr::frame()` hands the
    /// program, what `exec_trace` hands the host.
    #[cfg(feature = "pl")]
    fn frame(&self) -> Result<polars::frame::DataFrame, String> {
        use polars::prelude::Column;
        let rows = self.rows();
        let col = |name: &str, v: Vec<i64>| Column::new(name.into(), v);
        let scol = |name: &str, v: Vec<String>| Column::new(name.into(), v);
        polars::frame::DataFrame::new_infer_height(vec![
            col("seq", rows.iter().map(|r| r.seq).collect()),
            scol("kind", rows.iter().map(|r| r.kind.clone()).collect()),
            scol("name", rows.iter().map(|r| r.name.clone()).collect()),
            scol("func", rows.iter().map(|r| r.func.clone()).collect()),
            col("line", rows.iter().map(|r| r.line).collect()),
            col("pos", rows.iter().map(|r| r.span.0 as i64).collect()),
            col("end", rows.iter().map(|r| r.span.1 as i64).collect()),
            scol("ty", rows.iter().map(|r| r.ty.clone()).collect()),
            scol("value", rows.iter().map(|r| r.text.clone()).collect()),
        ])
        .map_err(|e| e.to_string())
    }
}

/// One resolved trace row — `Site` plus the written value's display text
/// and type tag. `pos`/`end` in `span` index the original source.
#[derive(Debug, Clone)]
pub struct Row {
    pub seq: i64,
    pub kind: String,
    pub name: String,
    pub func: String,
    pub line: i64,
    pub span: (usize, usize),
    pub text: String,
    pub ty: String,
}

/// The `ty` column: the written value's kind — a scalar's Mimas type, a
/// struct's own name.
fn ty_tag(v: &Inspect) -> String {
    match v {
        Inspect::Null => "null",
        Inspect::Bool(_) => "bool",
        Inspect::Int(_) => "int",
        Inspect::Float(_) => "float",
        Inspect::Dec(_) => "dec",
        Inspect::Str(_) => "str",
        Inspect::Array(_) | Inspect::Ints(_) | Inspect::Floats(_) => "array",
        Inspect::Dict(_) => "dict",
        Inspect::Instance { type_name, .. } => type_name,
        Inspect::Fn(_) => "fn",
        Inspect::Raised(_) => "raise",
        Inspect::Table { .. } => "table",
        Inspect::Other | Inspect::Cycle => "?",
    }
    .to_string()
}

mod natives {
    use super::*;

    /// `tr::w(site, v)` — the write probe: record `v` under `site` and
    /// hand it through untouched. `let x = e` compiles to
    /// `let x = tr::w(n, e)`, `w.score = e` to `w.score = tr::w(n, e)`.
    /// r[impl lina.trace]
    #[native]
    #[effects(doc)]
    pub fn w<'gc>(ctx: Ctx<'gc>, site: i64, v: anon::T<'gc>) -> anon::T<'gc> {
        let t = ctx.fixture::<Writes>();
        if t.on.get() {
            t.push(site.max(0) as u32, ctx.inspect(v.0));
        }
        v
    }

    /// `tr::on()` / `tr::off()` — gate recording, for a "last N writes of
    /// the run" slice without re-instrumenting.
    #[native]
    #[effects(doc)]
    pub fn on<'gc>(ctx: Ctx<'gc>) {
        ctx.fixture::<Writes>().on.set(true);
    }

    #[native]
    #[effects(doc)]
    pub fn off<'gc>(ctx: Ctx<'gc>) {
        ctx.fixture::<Writes>().on.set(false);
    }

    /// `tr::clear()` — drop the rows recorded so far.
    #[native]
    #[effects(doc)]
    pub fn clear<'gc>(ctx: Ctx<'gc>) {
        let t = ctx.fixture::<Writes>();
        t.rows.borrow_mut().clear();
        t.dropped.set(0);
    }

    /// `tr::len()` — writes recorded so far.
    #[native]
    #[effects(doc)]
    pub fn len<'gc>(ctx: Ctx<'gc>) -> i64 {
        ctx.fixture::<Writes>().rows.borrow().len() as i64
    }

    /// `tr::dropped()` — rows the cap refused.
    #[native]
    #[effects(doc)]
    pub fn dropped<'gc>(ctx: Ctx<'gc>) -> i64 {
        ctx.fixture::<Writes>().dropped.get() as i64
    }

    /// `tr::frame()` — the writes so far as a `DataFrame`, columns
    /// `seq, kind, name, func, line, pos, end, ty, value`. A snapshot:
    /// writes after the call aren't in it. `query { }` takes it
    /// straight. r[impl lina.trace.frame]
    #[cfg(feature = "pl")]
    #[native]
    #[effects(doc)]
    pub fn frame<'gc>(ctx: Ctx<'gc>) -> Result<lina::vm::DataFrame<'gc>, RtErr> {
        ctx.fixture::<Writes>()
            .frame()
            .map(|d| ctx.new_dataframe(d))
            .map_err(RtErr::Custom)
    }
}

/// Register the `tr` module — only instrumented programs call it.
pub fn install<'gc>(api: &mut Api<'_, 'gc>) {
    let mut m = api.module("tr");
    m.add(natives::w);
    m.add(natives::on);
    m.add(natives::off);
    m.add(natives::clear);
    m.add(natives::len);
    m.add(natives::dropped);
    #[cfg(feature = "pl")]
    m.add(natives::frame);
}

// ── host entry points ───────────────────────────────────────────────

/// Compile instrumented `text` (a [`TracePlan`]'s or a plan with a query
/// tail appended) with the eval-path library plus `tr`, then install the
/// site table so `tr::w` probes resolve.
fn compile_text(text: &str, sites: Vec<Site>) -> Result<lina::Vm, String> {
    let mut vm = lina::vm::Vm::compile(text, |api| {
        crate::runtime::install(api, crate::runtime::Runtime::Notebook);
        install(api);
    })
    .map_err(|e| e.to_string())?;
    vm.set_mem_budget(crate::eval_mem_budget());
    vm.fixture::<Writes>().set_sites(sites);
    Ok(vm)
}

/// Compile an instrumented plan with the full eval-path library.
pub fn compile(plan: &TracePlan) -> Result<lina::Vm, String> {
    compile_text(&plan.text, plan.sites.clone())
}

/// Drain a vm's recorded writes, site-resolved, in `seq` order.
pub fn take_rows(vm: &lina::Vm) -> Vec<Row> {
    vm.fixture::<Writes>().rows()
}

/// Run `source` instrumented, return every write the run made. The
/// replay-not-record principle: the rows are derived by running the
/// program, never stored ahead of time. r[impl lina.trace]
pub fn exec_trace(source: &str) -> Result<Vec<Row>, String> {
    let plan = instrument(source, None)?;
    let mut vm = compile(&plan)?;
    crate::run_top_level_for_checks(&mut vm);
    Ok(take_rows(&vm))
}

/// `exec_trace` with `call` appended as a top-level statement — "call
/// `f(3)`, trace its writes". The page's own top-level writes come along
/// for the ride; a page of nothing but `fn`s yields exactly the call's
/// trace.
pub fn trace_call(source: &str, call: &str) -> Result<Vec<Row>, String> {
    exec_trace(&format!("{source}\n{call}\n"))
}

/// The whole story in one run: instrument `source`, append `tail` (raw
/// Mimas — typically `let t = tr::frame();` then a `query { }` and a
/// trailing expression), run it, and return the writes plus every
/// top-level echo the tail produced.
///
/// `tail` is spliced *after* instrumentation, so its own `let`s never
/// enter the trace. r[impl lina.trace.query]
pub fn trace_query(source: &str, tail: &str) -> Result<TraceQuery, String> {
    let plan = instrument(source, None)?;
    let text = format!("{}\n{tail}\n", plan.text);
    let mut vm = compile_text(&text, plan.sites)?;
    vm.fixture::<lina::vm::fixtures::Echoes>()
        .on
        .set(true);
    crate::run_top_level_for_checks(&mut vm);
    let echoes = vm
        .fixture::<lina::vm::fixtures::Echoes>()
        .take()
        .into_iter()
        .map(|(_, text, value)| (text, value))
        .collect();
    Ok(TraceQuery {
        rows: take_rows(&vm),
        echoes,
    })
}

/// What [`trace_query`] returns: the write rows, and the tail's echoes
/// `(display text, Inspect)` — a `DataFrame` echo arrives as
/// `Inspect::Table { cols, rows, .. }`.
pub struct TraceQuery {
    pub rows: Vec<Row>,
    pub echoes: Vec<(String, Inspect)>,
}
