//! What `use "page"` brings into a page: the used page's definitions,
//! not its examples, its checks or its other top-level code.
//!
//! A splice puts each included page's text under a `//# page: name`
//! mark, and the importing page's own text under unnamed marks. A page
//! that an `embed "page";` line names comes whole: its region counts as
//! the importer's own code. [`slice`] reads the text and blanks the
//! top-level statements of the used pages that the importer does not
//! get:
//!
//! - **Definitions stay**: `fn`, `struct`, `enum`, `pact`, `impl`,
//!   `const`, `use`, `module`, `unit`, `needs`.
//! - **A `let` stays when something kept reads a name it binds**: the
//!   importer's own code, a definition's body (any definition, used or
//!   not, because each one must still compile), or another kept `let`.
//! - **A statement that writes a kept name stays**: `set_ink(…)` at the
//!   top of florilegium-kit assigns the globals that its `fn`s read. A
//!   write is an assignment, a method call whose value is discarded
//!   (`xs.push(1)`), a `&x` argument, or an argument in an `inout`
//!   parameter's place, directly or inside a called top-level `fn`.
//! - **Everything else goes**: checks, unreached `let`s, bare example
//!   expressions, draws and prints. So does code that waits for the
//!   importer, a statement that reads a name only the importer's side
//!   defines: an import never runs top-level code in the importer
//!   (`use.defs.effects`). hw2-run's exam loop reads the submission's
//!   `SList`, so a submission embeds it. [`waiting`] lists such
//!   statements, so a gate can tell a page that needs `embed`.
//!
//! A pact's laws are generated per impl by the compiler, so they come
//! with the `pact` and `impl` items. [`foreign_law_lines`] names the
//! impls whose laws belong to a used page (its own impl of its own
//! pact), so a check run leaves those out; an impl written in the
//! importer, or one whose type or pact the importer supplies, keeps its
//! laws.
//!
//! The walk is by name, with locals taken out (a parameter, or a `let`
//! once its statement ends). It can keep more than needed (two pages
//! that use one name), and it can miss a write made through an alias
//! (`let t = TABLE; t.push(1)` at top level). A missed name shows as a
//! compile error on the page, never as a wrong value.
//!
//! Blanking keeps every byte offset (`isolate::blank`), so lines and
//! spans still point at the text the user wrote.
// r[impl use.defs]

use std::collections::{HashMap, HashSet};

use parse::components::{Annotation, Pat, PatKind};
use parse::visit::{self, Visitor};
use parse::{Access, Expr, ExprKind, ItemKind, NodeId, Stmt, StmtKind};
use shared::Located;

/// Whether `src` holds a used page at all: a `//# page: name` line with
/// a name. A page with no includes skips the parse.
fn has_imports(src: &str) -> bool {
    src.lines().any(|l| {
        l.strip_prefix(parse::lex::PAGE_MARK)
            .is_some_and(|n| !n.trim().is_empty())
    })
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Def,
    Impl,
    Let,
    Check,
    Effect,
}

#[derive(Debug)]
struct Top {
    start: usize,
    end: usize,
    /// The used page's name (lowercase), or `None` for the importer's own text.
    page: Option<String>,
    kind: Kind,
    /// Names a `let` or a definition binds.
    binds: Vec<String>,
    /// Names it reads that are not its own locals.
    reads: HashSet<String>,
    /// Names it may write (see the module doc).
    writes: HashSet<String>,
}

/// The analysis of one spliced source.
struct Plan {
    tops: Vec<Top>,
    keep: Vec<bool>,
    /// Indexes of the impls whose laws belong to their used page.
    foreign_impls: Vec<usize>,
    /// Indexes of the used pages' top-level statements that read a name
    /// only the importer defines (blanked: an import runs none of them).
    waiting: Vec<usize>,
}

/// Reads, local binds and writes inside one statement or `fn` body.
struct Collect<'a> {
    src: &'a str,
    inout: &'a HashMap<String, Vec<usize>>,
    reads: Vec<(String, usize)>,
    /// (name, the offset from which the name is local)
    binds: Vec<(String, usize)>,
    /// Pattern idents a `let` binds, and where its statement ends.
    let_binds: HashMap<usize, usize>,
    /// Member names (`x.name`): not reads.
    members: HashSet<NodeId>,
    writes: Vec<(String, usize)>,
}

/// The variable at the root of a place: `a` in `a.b[c].d`.
fn root(e: &Expr) -> Option<(String, usize)> {
    match e.kind() {
        ExprKind::Ident(i) => Some((i.lexeme.clone(), e.span().start())),
        ExprKind::Access(Access::Dot { left, .. })
        | ExprKind::Access(Access::Square { left, .. })
        | ExprKind::Access(Access::DoubleColon { left, .. }) => root(left),
        ExprKind::Grouping(g) => root(&g.inner),
        _ => None,
    }
}

struct PatIdents(Vec<usize>);
impl Visitor for PatIdents {
    fn pat(&mut self, p: &Pat) {
        if let PatKind::Ident(_) = p.kind() {
            self.0.push(p.span().start());
        }
    }
}

impl<'a> Collect<'a> {
    fn new(src: &'a str, inout: &'a HashMap<String, Vec<usize>>) -> Self {
        Collect {
            src,
            inout,
            reads: Vec::new(),
            binds: Vec::new(),
            let_binds: HashMap::new(),
            members: HashSet::new(),
            writes: Vec::new(),
        }
    }

    /// A method call whose value nobody keeps writes its receiver.
    fn discarded(&mut self, e: &Expr) {
        if let ExprKind::Call(call) = e.kind() {
            if let ExprKind::Access(Access::Dot { left, .. }) = call.left.kind() {
                if let Some(r) = root(left) {
                    self.writes.push(r);
                }
            }
        }
    }

    /// The names that are not local where they are read or written.
    fn finish(self) -> (HashSet<String>, HashSet<String>) {
        let local =
            |name: &str, at: usize| self.binds.iter().any(|(n, from)| n == name && *from <= at);
        let reads = self
            .reads
            .iter()
            .filter(|(n, at)| !local(n, *at))
            .map(|(n, _)| n.clone())
            .collect();
        let writes = self
            .writes
            .iter()
            .filter(|(n, at)| !local(n, *at))
            .map(|(n, _)| n.clone())
            .collect();
        (reads, writes)
    }
}

impl Visitor for Collect<'_> {
    fn item(&mut self, item: &parse::Item) {
        // a method's parameters are its own
        if let ItemKind::Function(f) = item.kind() {
            for b in &f.parameters {
                for n in pat_names(&b.left) {
                    self.binds.push((n, 0));
                }
            }
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match s.kind() {
            StmtKind::Let(l) => {
                let mut p = PatIdents(Vec::new());
                visit::walk_pat(&l.left, &mut p);
                for at in p.0 {
                    self.let_binds.insert(at, s.span().end());
                }
            }
            StmtKind::Assignment(a) => {
                if let Some(r) = root(&a.left) {
                    self.writes.push(r);
                }
            }
            StmtKind::Expr(e) => self.discarded(e),
            _ => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match e.kind() {
            ExprKind::Ident(i) => {
                if !self.members.contains(&e.id()) {
                    self.reads.push((i.lexeme.clone(), e.span().start()));
                }
            }
            ExprKind::Access(Access::Dot { right, .. }) => {
                self.members.insert(right.id());
            }
            ExprKind::Block(b) => {
                // a block's last expression, a loop body's `xs.push(i)`
                if let Some(y) = &b.yielded_expr {
                    self.discarded(y);
                }
            }
            ExprKind::Call(call) => {
                let places = match call.left.kind() {
                    ExprKind::Ident(f) => self.inout.get(&f.lexeme),
                    _ => None,
                };
                for (k, arg) in call.arguments.iter().enumerate() {
                    let at = arg.value.span().start();
                    let amp = self
                        .src
                        .get(..at)
                        .is_some_and(|s| s.trim_end().ends_with('&'));
                    if amp || places.is_some_and(|p| p.contains(&k)) {
                        if let Some(r) = root(&arg.value) {
                            self.writes.push(r);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn pat(&mut self, p: &Pat) {
        if let PatKind::Ident(i) = p.kind() {
            let at = p.span().start();
            let from = self.let_binds.get(&at).copied().unwrap_or(at);
            self.binds.push((i.lexeme.clone(), from));
        }
    }
}

/// The names a pattern binds.
fn pat_names(p: &Pat) -> Vec<String> {
    struct Names(Vec<String>);
    impl Visitor for Names {
        fn pat(&mut self, p: &Pat) {
            if let PatKind::Ident(i) = p.kind() {
                self.0.push(i.lexeme.clone());
            }
        }
    }
    let mut n = Names(Vec::new());
    visit::walk_pat(p, &mut n);
    n.0
}

fn analyze(src: &str) -> Option<Plan> {
    if !has_imports(src) {
        return None;
    }
    let (ast, errors) =
        parse::Parser::new_extending(parse::lex::Lexer::new(src, 0, "<imports>".into())).into_ast();
    // a page that does not parse gets its own error from the compile
    if !errors.is_empty() {
        return None;
    }
    let marks = ast.page_marks();
    // r[impl include.embed.whole] an embedded page's region is the
    // importer's own code: nothing in it is blanked
    let embedded: HashSet<String> = ast
        .own_stmts()
        .iter()
        .filter_map(|s| match s.kind() {
            StmtKind::Item(item) => match item.kind() {
                ItemKind::Use(parse::Use::Host(h)) if h.embed => Some(h.name.to_lowercase()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    let page_at = |at: usize| -> Option<String> {
        let k = marks.partition_point(|(s, _)| *s <= at);
        let name = marks[k.saturating_sub(1)].1;
        (!name.is_empty() && !embedded.contains(&name.to_lowercase()))
            .then(|| name.to_lowercase())
    };
    let stmts: Vec<&Stmt> = ast
        .own_stmts()
        .iter()
        .filter(|s| s.location().file_id == 0 && s.span().end() <= src.len())
        .collect();

    // `inout` parameter places, by fn name
    let mut inout: HashMap<String, Vec<usize>> = HashMap::new();
    for s in &stmts {
        if let StmtKind::Item(item) = s.kind() {
            if let ItemKind::Function(f) = item.kind() {
                let places: Vec<usize> = f
                    .parameters
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| matches!(b.annotation, Some(Annotation::Inout(..))))
                    .map(|(k, _)| k)
                    .collect();
                if !places.is_empty() {
                    inout
                        .entry(f.name.lexeme.clone())
                        .or_default()
                        .extend(places);
                }
            }
        }
    }

    let mut tops = Vec::new();
    // each top-level fn's own reads and writes, for the closure below
    let mut fns: HashMap<String, (HashSet<String>, HashSet<String>)> = HashMap::new();
    for s in &stmts {
        let (kind, binds) = match s.kind() {
            StmtKind::Let(l) => (Kind::Let, pat_names(&l.left)),
            StmtKind::Expr(_) | StmtKind::Assignment(_) => (Kind::Effect, Vec::new()),
            StmtKind::Item(item) => match item.kind() {
                ItemKind::Tests(_) => (Kind::Check, Vec::new()),
                ItemKind::Function(f) => (Kind::Def, vec![f.name.lexeme.clone()]),
                ItemKind::Struct(st) => (Kind::Def, vec![st.name.lexeme.clone()]),
                ItemKind::Enum(en) => (Kind::Def, vec![en.head.lexeme.clone()]),
                ItemKind::Pact(p) => (Kind::Def, vec![p.name.lexeme.clone()]),
                ItemKind::TypeAlias(a) => (Kind::Def, vec![a.name.lexeme.clone()]),
                ItemKind::Const(c) => (Kind::Def, pat_names(&c.left)),
                ItemKind::Impl(_) => (Kind::Impl, Vec::new()),
                ItemKind::Use(_) | ItemKind::Poison(_) => (Kind::Def, Vec::new()),
            },
            StmtKind::Module(_) | StmtKind::Unit(_) | StmtKind::Needs(_) => (Kind::Def, Vec::new()),
        };
        let mut c = Collect::new(src, &inout);
        visit::walk_stmt(s, &mut c);
        let (mut reads, writes) = c.finish();
        if let StmtKind::Item(item) = s.kind() {
            if let ItemKind::Impl(imp) = item.kind() {
                reads.insert(imp.target.lexeme.clone());
                if let Some(p) = &imp.pact {
                    reads.insert(p.lexeme.clone());
                }
            }
        }
        if let StmtKind::Item(item) = s.kind() {
            if let ItemKind::Function(f) = item.kind() {
                let e = fns.entry(f.name.lexeme.clone()).or_default();
                e.0.extend(reads.iter().cloned());
                e.1.extend(writes.iter().cloned());
            }
        }
        tops.push(Top {
            start: s.span().start(),
            end: s.span().end(),
            page: page_at(s.span().start()),
            kind,
            binds,
            reads,
            writes,
        });
    }

    // close reads and writes over the top-level fns a statement calls;
    // only a used page's statements need it (`waits`, a kept write)
    let close = |t: &Top| -> (HashSet<String>, HashSet<String>) {
        let mut reads = t.reads.clone();
        let mut writes = t.writes.clone();
        let mut seen: HashSet<&str> = HashSet::new();
        let mut stack: Vec<&str> = t
            .reads
            .iter()
            .map(String::as_str)
            .filter(|n| fns.contains_key(*n))
            .collect();
        while let Some(f) = stack.pop() {
            if !seen.insert(f) {
                continue;
            }
            let (fr, fw) = &fns[f];
            writes.extend(fw.iter().cloned());
            for r in fr {
                reads.insert(r.clone());
                if fns.contains_key(r) && !seen.contains(r.as_str()) {
                    stack.push(r.as_str());
                }
            }
        }
        (reads, writes)
    };
    let closed: Vec<(HashSet<String>, HashSet<String>)> = tops
        .iter()
        .map(|t| match (&t.page, t.kind) {
            (Some(_), Kind::Let | Kind::Check | Kind::Effect | Kind::Impl) => close(t),
            _ => (t.reads.clone(), t.writes.clone()),
        })
        .collect();

    // names each used page defines, and the page's own `use` closure
    let mut defined: HashMap<String, HashSet<String>> = HashMap::new();
    let mut all_defined: HashSet<String> = HashSet::new();
    for t in &tops {
        if matches!(t.kind, Kind::Def | Kind::Let) {
            all_defined.extend(t.binds.iter().cloned());
            if let Some(p) = &t.page {
                defined
                    .entry(p.clone())
                    .or_default()
                    .extend(t.binds.iter().cloned());
            }
        }
    }
    let mut uses: HashMap<String, Vec<String>> = HashMap::new();
    for (k, (start, name)) in marks.iter().enumerate() {
        if name.is_empty() {
            continue;
        }
        let end = marks.get(k + 1).map_or(src.len(), |m| m.0);
        uses.entry(name.to_lowercase()).or_default().extend(
            crate::include_names(&src[*start..end])
                .into_iter()
                .map(|n| n.to_lowercase()),
        );
    }
    let mut sees: HashMap<String, HashSet<String>> = HashMap::new();
    for page in uses.keys() {
        let mut names = HashSet::new();
        let mut seen = HashSet::new();
        let mut stack = vec![page.clone()];
        while let Some(p) = stack.pop() {
            if !seen.insert(p.clone()) {
                continue;
            }
            names.extend(defined.get(&p).into_iter().flatten().cloned());
            stack.extend(uses.get(&p).into_iter().flatten().cloned());
        }
        sees.insert(page.clone(), names);
    }
    // a name the importer's side supplies, from the used page's view
    let waits = |t: &Top, reads: &HashSet<String>| -> bool {
        let Some(p) = &t.page else { return false };
        let sees = &sees[p];
        reads
            .iter()
            .any(|n| all_defined.contains(n) && !sees.contains(n))
    };

    // r[impl use.defs.items]
    // r[impl use.defs.effects] code that waits for the importer is not kept
    let waiting: Vec<usize> = tops
        .iter()
        .zip(&closed)
        .enumerate()
        .filter(|(_, (t, (r, _)))| {
            matches!(t.kind, Kind::Let | Kind::Check | Kind::Effect) && waits(t, r)
        })
        .map(|(k, _)| k)
        .collect();
    let mut keep: Vec<bool> = tops
        .iter()
        .map(|t| t.page.is_none() || matches!(t.kind, Kind::Def | Kind::Impl))
        .collect();
    let mut live: HashSet<String> = HashSet::new();
    let mut kept_lets: HashSet<String> = HashSet::new();
    for (k, t) in tops.iter().enumerate() {
        if keep[k] {
            live.extend(t.reads.iter().cloned());
            if t.kind == Kind::Let {
                kept_lets.extend(t.binds.iter().cloned());
            }
        }
    }
    // r[impl use.defs.lets]
    loop {
        let mut grew = false;
        for (k, t) in tops.iter().enumerate() {
            if keep[k] {
                continue;
            }
            let take = match t.kind {
                Kind::Let => t.binds.iter().any(|b| live.contains(b)),
                Kind::Effect => closed[k].1.iter().any(|w| kept_lets.contains(w)),
                _ => false,
            };
            if take {
                keep[k] = true;
                grew = true;
                live.extend(t.reads.iter().cloned());
                if t.kind == Kind::Let {
                    kept_lets.extend(t.binds.iter().cloned());
                }
            }
        }
        if !grew {
            break;
        }
    }

    // a used page's impl keeps its laws only when it waits for the importer
    let foreign_impls = tops
        .iter()
        .enumerate()
        .filter(|(k, t)| t.kind == Kind::Impl && t.page.is_some() && !waits(t, &closed[*k].0))
        .map(|(k, _)| k)
        .collect();
    Some(Plan {
        tops,
        keep,
        foreign_impls,
        waiting,
    })
}

/// `src` (a splice, used pages under named `//# page:` marks) with the
/// used pages' checks, examples and unreached `let`s blanked. See the
/// module doc for the rule. A source with no used page, or one that
/// does not parse, comes back unchanged.
pub fn slice(src: &str) -> String {
    let Some(plan) = analyze(src) else {
        return src.to_string();
    };
    let kept: Vec<(usize, usize)> = plan
        .tops
        .iter()
        .zip(&plan.keep)
        .filter(|(_, k)| **k)
        .map(|(t, _)| (t.start, t.end))
        .collect();
    let mut drop: Vec<&Top> = plan
        .tops
        .iter()
        .zip(&plan.keep)
        .filter(|(t, k)| !**k && t.page.is_some())
        // a statement a macro made has no text of its own here
        .filter(|(t, _)| match t.kind {
            Kind::Let => src[t.start..].starts_with("let"),
            Kind::Check => src[t.start..].starts_with("check"),
            _ => true,
        })
        .filter(|(t, _)| !kept.iter().any(|&(s, e)| s < t.end && t.start < e))
        .map(|(t, _)| t)
        .collect();
    drop.sort_by_key(|t| std::cmp::Reverse(t.start));
    let mut out = src.to_string();
    let mut last = usize::MAX;
    for t in drop {
        // nested or overlapping spans: the outer one already went
        if t.end > last {
            continue;
        }
        out = crate::isolate::blank(&out, t.start, t.end);
        last = t.start;
    }
    out
}

/// The used pages' top-level statements in `src` (a splice) that read a
/// name only the importer's side defines, as (page, 1-based line). An
/// import blanks them; a page that needs them to run embeds the page
/// instead. The corpus gate reads this to find a `use` that should be an
/// `embed`.
pub fn waiting(src: &str) -> Vec<(String, usize)> {
    let Some(plan) = analyze(src) else {
        return Vec::new();
    };
    let lines = crate::LineTable::new(src);
    plan.waiting
        .iter()
        .map(|&k| {
            let t = &plan.tops[k];
            (t.page.clone().unwrap_or_default(), lines.line_of(t.start) + 1)
        })
        .collect()
}

/// The 1-based lines of the impls in used pages whose pact laws belong
/// to that page: neither the type nor the pact comes from the importer.
/// A check run leaves their law checks out (`checks::laws` places a
/// law on its impl's line).
// r[impl use.laws]
pub(crate) fn foreign_law_lines(src: &str) -> HashSet<usize> {
    let Some(plan) = analyze(src) else {
        return HashSet::new();
    };
    let lines = crate::LineTable::new(src);
    plan.foreign_impls
        .iter()
        .map(|&k| lines.line_of(plan.tops[k].start) + 1)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{run_source, splice_includes};

    fn spliced(own: &str, pages: &[(&str, &str)]) -> String {
        splice_includes(own, |n| {
            pages
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(n))
                .map(|(_, v)| v.to_string())
        })
        .unwrap()
    }

    fn kept_text(src: &str) -> Vec<String> {
        src.lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect()
    }

    // r[verify use.defs.items]
    #[test]
    fn a_used_page_brings_definitions_not_checks_or_examples() {
        let kit = "fn double(n: int) -> int { n * 2 }\nstruct P { x: int }\nconst K = 3\nlet example = double(21)\ncheck example == 42\ncheck double(1) == 3\nprint(example)\n";
        let src = spliced(
            "use \"kit\";\nlet mine = double(K)\ncheck mine == 6\n",
            &[("kit", kit)],
        );
        let sliced = slice(&src);
        assert_eq!(sliced.len(), src.len(), "blanking keeps offsets");
        assert_eq!(sliced.lines().count(), src.lines().count());
        let text = kept_text(&sliced);
        assert!(text.iter().any(|l| l.starts_with("fn double")));
        assert!(text.iter().any(|l| l.starts_with("struct P")));
        assert!(text.iter().any(|l| l.starts_with("const K")));
        assert!(!sliced.contains("let example"), "{sliced}");
        assert!(
            !sliced.contains("double(1) == 3"),
            "the kit's check is the kit's"
        );
        assert!(!sliced.contains("print(example)"));
        // the importer's own check runs, the kit's failing one does not
        let rep = run_source(&src);
        assert!(rep.ok(), "{}", rep.summary());
        assert_eq!(rep.results.len(), 1);
    }

    // r[verify use.defs.lets]
    #[test]
    fn a_let_stays_when_the_importer_or_a_definition_reaches_it() {
        let kit = "let base = 10\nlet table = [base, base + 1]\nfn at(i: int) -> int { table[i] }\nlet shown = 99\nlet unused = 5\nlet asked = 7\n";
        let src = spliced(
            "use \"kit\";\ncheck at(1) == 11\ncheck asked == 7\n",
            &[("kit", kit)],
        );
        let sliced = slice(&src);
        assert!(
            sliced.contains("let base = 10"),
            "through `table`, read by `fn at`"
        );
        assert!(sliced.contains("let table"));
        assert!(sliced.contains("let asked = 7"), "the importer reads it");
        assert!(!sliced.contains("let shown"));
        assert!(!sliced.contains("let unused"));
        assert!(run_source(&src).ok());
    }

    // r[verify use.defs.lets]
    #[test]
    fn a_statement_that_writes_a_kept_name_stays() {
        // florilegium-kit's shape: a top-level call sets the globals a fn reads
        let kit = "let hue = 0.0\nfn set_hue(h: float) { hue = h }\nset_hue(0.5)\nfn tone() -> float { hue * 2.0 }\nlet demo = 0\nfor i in 0 .. 3 { demo = demo + i }\nlet xs = []\nxs.push(4)\nfn first() -> int { xs[0] }\n";
        let src = spliced(
            "use \"kit\";\ncheck tone() == 1.0\ncheck first() == 4\n",
            &[("kit", kit)],
        );
        let sliced = slice(&src);
        assert!(sliced.contains("set_hue(0.5)"), "{sliced}");
        assert!(sliced.contains("xs.push(4)"));
        assert!(!sliced.contains("let demo"));
        assert!(
            !sliced.contains("for i in"),
            "it writes only an unkept name"
        );
        let rep = run_source(&src);
        assert!(rep.ok(), "{}", rep.summary());
    }

    // r[verify use.defs.effects]
    #[test]
    fn code_that_waits_for_the_importer_does_not_run_through_use() {
        // hw2-run's shape: a harness whose loop reads the page's names
        let harness = "let made = Thing::new()\ncheck made.n == WHO\nlet idle = 1\n";
        let own = "struct Thing { n: int }\nimpl Thing { fn new() -> Thing { Thing { n = 3 } } }\nconst WHO = 3\nuse \"harness\";\n";
        let src = spliced(own, &[("harness", harness)]);
        let sliced = slice(&src);
        assert!(!sliced.contains("let made"), "{sliced}");
        assert!(!sliced.contains("check made.n == WHO"));
        // the gate reads the whole splice, before the slice
        let raw = crate::splice_program(own, 0, "", |n| (n == "harness").then(|| harness.to_string())).src;
        let lines: Vec<usize> = waiting(&raw).into_iter().map(|(_, l)| l).collect();
        let made = raw.lines().position(|l| l.starts_with("let made")).unwrap() + 1;
        assert_eq!(lines, [made, made + 1], "the gate's list names both");
        let rep = run_source(&src);
        assert!(rep.ok(), "{}", rep.summary());
        assert!(rep.results.is_empty());
    }

    // r[verify include.embed.whole]
    #[test]
    fn an_embedded_page_comes_whole() {
        let harness = "let made = Thing::new()\ncheck made.n == WHO\nlet idle = 1\ncheck idle == 1\n";
        let own = "struct Thing { n: int }\nimpl Thing { fn new() -> Thing { Thing { n = 3 } } }\nconst WHO = 3\nembed \"harness\";\n";
        let src = spliced(own, &[("harness", harness)]);
        assert_eq!(slice(&src), src, "nothing blanked");
        assert!(waiting(&src).is_empty());
        let rep = run_source(&src);
        assert!(rep.ok(), "{}", rep.summary());
        assert_eq!(rep.results.len(), 2, "its checks run here");
    }

    #[test]
    fn a_page_without_includes_is_unchanged() {
        let own = "let a = 1\ncheck a == 1\n";
        assert_eq!(slice(own), own);
        assert!(foreign_law_lines(own).is_empty());
    }

    // r[verify use.laws]
    #[test]
    fn pact_laws_run_on_the_importers_impls_only() {
        let kit = "pact Twice {\n  fn twice(self) -> int\n  check |x| x.twice() mod 2 == 0\n}\nenum Kit { A, B }\nimpl Twice for Kit { fn twice(self) -> int { 2 } }\n";
        let own = "use \"kit\";\nenum Mine { C, D }\nimpl Twice for Mine { fn twice(self) -> int { 3 } }\n";
        let src = spliced(own, &[("kit", kit)]);
        let rep = run_source(&src);
        let names: Vec<&str> = rep.results.iter().map(|r| r.check.name.as_str()).collect();
        assert_eq!(names.len(), 1, "{names:?}");
        assert!(names[0].contains("for Mine"), "{names:?}");
        // the law fails on the importer's impl, on the importer's line
        assert!(!rep.results[0].ok);
        let impl_line = src
            .lines()
            .position(|l| l.starts_with("impl Twice for Mine"))
            .unwrap()
            + 1;
        assert_eq!(rep.results[0].check.line, impl_line);
        // and the kit's own page still checks its own impl
        let alone = run_source(kit);
        assert_eq!(alone.results.len(), 1);
        assert!(alone.results[0].check.name.contains("for Kit"));
    }
}
