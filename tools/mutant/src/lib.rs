//! Mutation testing for Mimas source.
//!
//! A mutant is the source with one small bug put in: `+` for `-`, `<`
//! for `<=`, `10` for `11`, `min` for `max`. Run the target's checks on
//! each mutant. A mutant that fails a check is killed. A mutant that
//! passes them all survived, and it marks a bug the checks cannot see
//! (or a change that is no bug: an equivalent mutant).
//!
//! The mutation score, killed / (killed + survived), is the rate at
//! which the checks detect bugs of these classes.
//!
//! [`mutants`] finds the sites with the real parser (`mimas-parse`), so
//! a site is never inside a comment, a string or a `check` line. Each
//! mutant is one textual patch. [`run_checks`] compiles a set of files
//! and runs every `check` in them under an op budget, so a mutant that
//! loops for ever is stopped and counted, not waited for.

use parse::lex::Lexer;
use parse::{
    Access, AssignmentOp, EqualityOp, EvaluationOp, Expr, ExprKind, Item, ItemKind, Literal, LogicalOp, Parser, Stmt,
    StmtKind, UnaryOp, Visitor, walk_stmts,
};
use shared::Located;

/// The kind of bug a mutant puts in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    /// `+` and `-` swapped, `*` and `/` swapped (also `+=`, `-=`, `*=`, `/=`)
    Arith,
    /// a comparison moved by its boundary (`<` to `<=`) or negated (`<` to `>=`)
    Cmp,
    /// a number replaced by 0, by itself + 1, by itself - 1; `true` and `false` swapped
    Const,
    /// a unary minus dropped, or a number negated
    Sign,
    /// `min` and `max` swapped
    MinMax,
    /// a range bound moved by one
    Range,
    /// `&&` and `||` swapped, a `!` dropped
    Logic,
}

impl Class {
    pub const ALL: [Class; 7] =
        [Class::Arith, Class::Cmp, Class::Const, Class::Sign, Class::MinMax, Class::Range, Class::Logic];

    pub fn name(self) -> &'static str {
        match self {
            Class::Arith => "arith",
            Class::Cmp => "cmp",
            Class::Const => "const",
            Class::Sign => "sign",
            Class::MinMax => "minmax",
            Class::Range => "range",
            Class::Logic => "logic",
        }
    }

    pub fn parse(s: &str) -> Option<Class> {
        Class::ALL.into_iter().find(|c| c.name() == s)
    }
}

/// One mutant: replace `src[start..end]` with `replacement`.
#[derive(Debug, Clone)]
pub struct Mutant {
    /// Its number in the list for this source. The list is sorted by
    /// place, so the same source gives the same numbers.
    pub id: usize,
    pub class: Class,
    pub start: usize,
    pub end: usize,
    /// The text it replaces.
    pub original: String,
    pub replacement: String,
    /// 1-based line and column of `start`.
    pub line: usize,
    pub col: usize,
    /// The function the site is in ("" at the top level).
    pub function: String,
}

impl Mutant {
    /// The mutated source.
    pub fn apply(&self, src: &str) -> String {
        let mut out = String::with_capacity(src.len() + self.replacement.len());
        out.push_str(&src[..self.start]);
        out.push_str(&self.replacement);
        out.push_str(&src[self.end..]);
        out
    }

    /// `orig → repl`, for a report line.
    pub fn change(&self) -> String {
        let show = |s: &str| if s.is_empty() { "(nothing)".to_string() } else { s.to_string() };
        format!("{} → {}", show(&self.original), show(&self.replacement))
    }
}

/// What the site search left out, so a report can say what was not tried.
#[derive(Debug, Default, Clone)]
pub struct Skipped {
    /// An operator the parser reported whose text was not found between
    /// its operands (a comment in the gap, or a glyph spelling).
    pub unlocated: usize,
    /// Sites inside a `check` line. A mutant there changes the test, not
    /// the code under test.
    pub in_checks: usize,
    /// Patches whose result no longer parses.
    pub unparseable: usize,
    /// Patches that give the same text as an earlier one.
    pub duplicate: usize,
}

struct Raw {
    class: Class,
    start: usize,
    end: usize,
    replacement: String,
}

struct Finder<'s> {
    src: &'s str,
    raw: Vec<Raw>,
    /// spans of `check` expressions
    checks: Vec<(usize, usize)>,
    /// spans of functions, with their names
    fns: Vec<(usize, usize, String)>,
    /// literal spans the constant class must not move by one: a range
    /// bound (the range class moves it) or a tuple index
    no_step: Vec<(usize, usize)>,
    /// literal spans that are not values at all (`p.0`)
    not_value: Vec<(usize, usize)>,
    unlocated: usize,
}

fn span_of(e: &impl Located) -> Option<(usize, usize)> {
    let l = e.location();
    if l.is_synthetic() || l.file_id() != 0 {
        return None;
    }
    let s = l.span();
    (s.start() <= s.end()).then_some((s.start(), s.end()))
}

/// A number as written: digits with `,` or `_` groups, an optional
/// fraction, and what follows it (a unit, as in `3.0px`).
struct Number<'s> {
    int: Option<i64>,
    float: Option<f64>,
    hex: bool,
    unit: &'s str,
    /// the text itself, for an exponent form (`1e-12`): its negation is
    /// written from the text, so no digit is lost
    exp: Option<&'s str>,
}

fn read_number(text: &str) -> Option<Number<'_>> {
    if let Some(h) = text.strip_prefix("0x") {
        let v = i64::from_str_radix(&h.replace('_', ""), 16).ok()?;
        return Some(Number { int: Some(v), float: None, hex: true, unit: "", exp: None });
    }
    if text.contains(['e', 'E']) && text.starts_with(|c: char| c.is_ascii_digit()) && text.chars().all(|c| c.is_ascii_digit() || "eE.+-".contains(c)) {
        return Some(Number { int: None, float: Some(text.parse().ok()?), hex: false, unit: "", exp: Some(text) });
    }
    let bytes = text.as_bytes();
    let mut i = 0;
    let mut dot = false;
    while i < bytes.len() {
        let c = bytes[i];
        let digit_next = bytes.get(i + 1).is_some_and(|d| d.is_ascii_digit());
        if c.is_ascii_digit() || ((c == b',' || c == b'_') && i > 0 && digit_next) {
            i += 1;
        } else if c == b'.' && !dot && i > 0 && digit_next {
            dot = true;
            i += 1;
        } else {
            break;
        }
    }
    if i == 0 {
        return None;
    }
    let digits: String = text[..i].chars().filter(|c| *c != ',' && *c != '_').collect();
    let unit = &text[i..];
    // a unit is a name or a glyph, never more number
    if unit.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
        return None;
    }
    if dot {
        Some(Number { int: None, float: Some(digits.parse().ok()?), hex: false, unit, exp: None })
    } else {
        Some(Number { int: Some(digits.parse().ok()?), float: None, hex: false, unit, exp: None })
    }
}

fn float_text(f: f64) -> String {
    let s = format!("{f:?}");
    if s.contains('e') || s.contains("inf") || s.contains("NaN") {
        let fixed = format!("{f:.17}");
        let fixed = fixed.trim_end_matches('0');
        if fixed.ends_with('.') { format!("{fixed}0") } else { fixed.to_string() }
    } else {
        s
    }
}

impl<'s> Finder<'s> {
    /// A site the parser reported and the text did not confirm.
    /// `MUTANT_DEBUG=1` prints each one.
    fn miss(&mut self, near: &Expr, what: &str) {
        // a `check` is parsed into its own negation (`!(..)`, `!=` for
        // `==`), so its operators are not in the text; no site there is
        // mutated anyway
        if span_of(near).is_some_and(|(s, e)| self.checks.iter().any(|(cs, ce)| s >= *cs && e <= *ce)) {
            return;
        }
        self.unlocated += 1;
        if std::env::var_os("MUTANT_DEBUG").is_some() {
            let l = near.location();
            let text = span_of(near).and_then(|(s, e)| self.src.get(s..e)).unwrap_or("?");
            eprintln!("unlocated {what} near file {} span {}..{}: {text:?}", l.file_id(), l.span().start(), l.span().end());
        }
    }

    fn push(&mut self, class: Class, start: usize, end: usize, replacement: impl Into<String>) {
        self.raw.push(Raw { class, start, end, replacement: replacement.into() });
    }

    /// Where the operator spelled `op` stands between two operands. The
    /// gap may hold spaces and brackets beside it, and nothing else.
    fn between(&mut self, left: &Expr, right: &Expr, op: &str) -> Option<(usize, usize)> {
        let found = (|| {
            let (_, l_end) = span_of(left)?;
            let (r_start, _) = span_of(right)?;
            let gap = self.src.get(l_end..r_start)?;
            if gap.contains("//") || gap.contains("/*") {
                return None;
            }
            let at = gap.find(op)?;
            let rest = gap[..at].chars().chain(gap[at + op.len()..].chars());
            if rest.filter(|c| !c.is_whitespace() && *c != '(' && *c != ')').count() != 0 {
                return None;
            }
            Some((l_end + at, l_end + at + op.len()))
        })();
        if found.is_none() {
            self.miss(left, &format!("operator {op}"));
        }
        found
    }

    fn swap(&mut self, class: Class, left: &Expr, right: &Expr, op: &str, to: &[&str]) {
        if let Some((s, e)) = self.between(left, right, op) {
            for t in to {
                self.push(class, s, e, *t);
            }
        }
    }

    /// The text of a number literal, checked against what the parser read.
    fn number_at(&self, e: &Expr) -> Option<(usize, usize, Number<'s>)> {
        let (s, end) = span_of(e)?;
        let n = read_number(self.src.get(s..end)?)?;
        Some((s, end, n))
    }

    fn number_text(n: &Number<'_>, int: Option<i64>, float: Option<f64>) -> String {
        let (body, negative) = match (int, float) {
            (Some(v), _) if n.hex && v >= 0 => (format!("0x{v:x}"), false),
            (Some(v), _) => (v.unsigned_abs().to_string(), v < 0),
            (_, Some(f)) if n.exp.is_some() && Some(-f) == n.float => (n.exp.unwrap().to_string(), true),
            (_, Some(f)) => (float_text(f.abs()), f < 0.0),
            _ => unreachable!(),
        };
        if negative { format!("(-{body}{})", n.unit) } else { format!("{body}{}", n.unit) }
    }

    fn literal(&mut self, e: &Expr, lit: &Literal) {
        match lit {
            Literal::True | Literal::False => {
                if let Some((s, end)) = span_of(e) {
                    let (was, to) = if *lit == Literal::True { ("true", "false") } else { ("false", "true") };
                    if self.src.get(s..end) == Some(was) {
                        self.push(Class::Const, s, end, to);
                    }
                }
            }
            Literal::Int(_) | Literal::Float(_) | Literal::Hex(_) => {
                let Some((s, end, n)) = self.number_at(e) else {
                    self.miss(e, "number");
                    return;
                };
                if self.not_value.contains(&(s, end)) {
                    return;
                }
                let step = !self.no_step.contains(&(s, end));
                if let Some(v) = n.int {
                    if v != 0 {
                        self.push(Class::Const, s, end, Self::number_text(&n, Some(0), None));
                        self.push(Class::Sign, s, end, Self::number_text(&n, Some(-v), None));
                    }
                    if step {
                        self.push(Class::Const, s, end, Self::number_text(&n, Some(v + 1), None));
                        self.push(Class::Const, s, end, Self::number_text(&n, Some(v - 1), None));
                    }
                } else if let Some(f) = n.float {
                    if f != 0.0 {
                        self.push(Class::Const, s, end, Self::number_text(&n, None, Some(0.0)));
                        self.push(Class::Sign, s, end, Self::number_text(&n, None, Some(-f)));
                    }
                    if step {
                        self.push(Class::Const, s, end, Self::number_text(&n, None, Some(f + 1.0)));
                        self.push(Class::Const, s, end, Self::number_text(&n, None, Some(f - 1.0)));
                    }
                }
            }
            _ => {}
        }
    }

    /// A range bound moved by one: `(bound) + 1` or `(bound) - 1`, or
    /// the number itself when the bound is a plain number.
    fn bound(&mut self, e: &Expr, by: i64) {
        let Some((s, end)) = span_of(e) else { return };
        let Some(text) = self.src.get(s..end) else { return };
        if let Some(n) = read_number(text).filter(|n| n.int.is_some() && n.unit.is_empty() && matches!(e.kind(), ExprKind::Literal(_))) {
            let moved = Self::number_text(&n, Some(n.int.unwrap() + by), None);
            self.push(Class::Range, s, end, moved);
        } else {
            let op = if by > 0 { "+" } else { "-" };
            self.push(Class::Range, s, end, format!("(({text}) {op} 1)"));
        }
    }
}

impl Visitor for Finder<'_> {
    fn item(&mut self, item: &Item) {
        match item.kind() {
            ItemKind::Tests(tests) => {
                for case in &tests.cases {
                    if let Some(span) = span_of(&case.expr) {
                        self.checks.push(span);
                    }
                }
            }
            ItemKind::Function(f) => {
                if let (Some((s, _)), Some((_, e))) = (span_of(&f.name), span_of(&f.body)) {
                    self.fns.push((s, e, f.name.lexeme.clone()));
                }
            }
            _ => {}
        }
    }

    fn stmt(&mut self, stmt: &Stmt) {
        let StmtKind::Assignment(a) = stmt.kind() else { return };
        let (op, to) = match a.op {
            AssignmentOp::PlusEqual => ("+=", "-="),
            AssignmentOp::MinusEqual => ("-=", "+="),
            AssignmentOp::StarEqual => ("*=", "/="),
            AssignmentOp::SlashEqual => ("/=", "*="),
            _ => return,
        };
        self.swap(Class::Arith, &a.left, &a.right, op, &[to]);
    }

    fn expr(&mut self, e: &Expr) {
        match e.kind() {
            ExprKind::Evaluation(v) => {
                let (op, to): (&str, &[&str]) = match v.op {
                    EvaluationOp::Plus => ("+", &["-"]),
                    EvaluationOp::Minus => ("-", &["+"]),
                    // `/` on two ints gives a float, so an int product takes
                    // `~/`; the one that does not fit the types is invalid
                    EvaluationOp::Multiply => ("*", &["/", "~/"]),
                    EvaluationOp::Divide => ("/", &["*"]),
                    EvaluationOp::Div => ("~/", &["*"]),
                    EvaluationOp::Modulo => ("mod", &["~/"]),
                    _ => return,
                };
                self.swap(Class::Arith, &v.left, &v.right, op, to);
            }
            ExprKind::Equality(q) => {
                // the first is the boundary (or the negation, for `==`), the second the opposite
                let (op, to): (&str, &[&str]) = match q.op {
                    EqualityOp::Equal => ("==", &["!="]),
                    EqualityOp::NotEqual => ("!=", &["=="]),
                    EqualityOp::Less => ("<", &["<=", ">="]),
                    EqualityOp::LessOrEqual => ("<=", &["<", ">"]),
                    EqualityOp::Greater => (">", &[">=", "<="]),
                    EqualityOp::GreaterOrEqual => (">=", &[">", "<"]),
                };
                self.swap(Class::Cmp, &q.left, &q.right, op, to);
            }
            ExprKind::Logical(l) => {
                let (op, to) = match l.op {
                    LogicalOp::And => ("&&", "||"),
                    LogicalOp::Or => ("||", "&&"),
                };
                self.swap(Class::Logic, &l.left, &l.right, op, &[to]);
            }
            ExprKind::Unary(u) => {
                let (op, class) = match u.op {
                    UnaryOp::Negative => ("-", Class::Sign),
                    UnaryOp::Not => ("!", Class::Logic),
                    _ => return,
                };
                let (Some((s, _)), Some((r, _))) = (span_of(e), span_of(&u.right)) else { return };
                if self.src.get(s..r).map(str::trim) == Some(op) {
                    self.push(class, s, r, "");
                } else {
                    self.miss(e, &format!("unary {op}"));
                }
            }
            ExprKind::Range(r) => {
                for b in [&r.start, &r.end] {
                    if let (ExprKind::Literal(_), Some(span)) = (b.kind(), span_of(b)) {
                        self.no_step.push(span);
                    }
                }
                self.bound(&r.start, 1);
                self.bound(&r.end, -1);
                self.bound(&r.end, 1);
            }
            ExprKind::Access(Access::Dot { right, .. }) => {
                // `p.0`: a tuple index is a field name written as a number
                if let (ExprKind::Literal(_), Some(span)) = (right.kind(), span_of(right)) {
                    self.not_value.push(span);
                }
            }
            ExprKind::Call(c) => {
                let name = match c.left.kind() {
                    ExprKind::Access(Access::Dot { right, .. }) => right,
                    _ => &c.left,
                };
                let Some(ident) = name.as_ident() else { return };
                let to = match ident.lexeme.as_str() {
                    "min" => "max",
                    "max" => "min",
                    _ => return,
                };
                if let Some((s, end)) = span_of(ident)
                    && self.src.get(s..end) == Some(ident.lexeme.as_str())
                {
                    self.push(Class::MinMax, s, end, to);
                }
            }
            ExprKind::Literal(lit) => self.literal(e, lit),
            _ => {}
        }
    }
}

/// Parses `src`; `Err` holds the first diagnostic.
fn parse_ok(src: &str) -> Result<parse::Ast, String> {
    let (ast, diags) = Parser::new(Lexer::new(src, 0, "mutant.mim".to_string())).into_ast();
    match diags.first() {
        Some(d) => Err(format!("{d}")),
        None => Ok(ast),
    }
}

/// Every mutant of `src`, in source order, and what was left out.
///
/// `classes` picks the operator classes. A site in a `check` line is
/// never mutated. A patch that no longer parses is dropped here; one
/// that parses and then fails to compile is found by the runner, which
/// counts it as invalid.
pub fn mutants(src: &str, classes: &[Class]) -> Result<(Vec<Mutant>, Skipped), String> {
    let ast = parse_ok(src)?;
    let mut f = Finder { src, raw: Vec::new(), checks: Vec::new(), fns: Vec::new(), no_step: Vec::new(), not_value: Vec::new(), unlocated: 0 };
    // the visitor meets a parent before its children, so a range or a
    // `p.0` marks its literals before the literal itself is visited
    walk_stmts(ast.own_stmts(), &mut f);
    let mut skipped = Skipped { unlocated: f.unlocated, ..Skipped::default() };
    let mut raw = std::mem::take(&mut f.raw);
    raw.retain(|r| classes.contains(&r.class));
    raw.sort_by(|a, b| (a.start, a.end, a.class, &a.replacement).cmp(&(b.start, b.end, b.class, &b.replacement)));

    let line_starts: Vec<usize> = std::iter::once(0).chain(src.match_indices('\n').map(|(i, _)| i + 1)).collect();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for r in raw {
        let line = line_starts.partition_point(|s| *s <= r.start);
        let line_text = src[line_starts[line - 1]..].lines().next().unwrap_or("");
        if f.checks.iter().any(|(s, e)| r.start >= *s && r.end <= *e) || line_text.trim_start().starts_with("check ") {
            skipped.in_checks += 1;
            continue;
        }
        let original = src[r.start..r.end].to_string();
        if original == r.replacement {
            continue;
        }
        let mut m = Mutant {
            id: 0,
            class: r.class,
            start: r.start,
            end: r.end,
            original,
            replacement: r.replacement,
            line,
            col: src[line_starts[line - 1]..r.start].chars().count() + 1,
            function: f
                .fns
                .iter()
                .filter(|(s, e, _)| r.start >= *s && r.end <= *e)
                .min_by_key(|(s, e, _)| e - s)
                .map(|(_, _, n)| n.clone())
                .unwrap_or_default(),
        };
        let text = m.apply(src);
        if !seen.insert(text.clone()) {
            skipped.duplicate += 1;
            continue;
        }
        if parse_ok(&text).is_err() {
            skipped.unparseable += 1;
            continue;
        }
        m.id = out.len();
        out.push(m);
    }
    Ok((out, skipped))
}

// ---------------------------------------------------------------------
// The runner

/// What the checks said about one program.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// Every check passed. For a mutant: it survived.
    Passed,
    /// These checks failed (the first error is kept).
    Failed { by: Vec<String>, first_error: String },
    /// It did not compile. A mutant like this is no test of the checks.
    Invalid { why: String },
    /// It ran out of ops: a loop that does not end.
    Timeout,
    /// The compiler or the Vm panicked on it.
    Panicked { why: String },
}

/// One run: the outcome, how many checks ran, and the ops they took.
#[derive(Debug, Clone)]
pub struct Run {
    pub outcome: Outcome,
    pub checks: usize,
    pub ops: u64,
    pub compile_ms: f64,
    pub run_ms: f64,
}

const OUT_OF_OPS: &str = "op budget ran out";

/// Compiles `files` together (name, source) and runs every `check`.
/// `op_budget` bounds the whole run, top level and checks.
pub fn run_checks(files: &[(&str, &str)], op_budget: Option<u64>) -> Run {
    let t0 = std::time::Instant::now();
    let mut compile_ms = 0.0;
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut vm = match lina::compile_files(files) {
            Ok(vm) => vm,
            Err(e) => {
                compile_ms = t0.elapsed().as_secs_f64() * 1e3;
                let why = format!("{e:?}");
                return (Outcome::Invalid { why }, 0, 0);
            }
        };
        compile_ms = t0.elapsed().as_secs_f64() * 1e3;
        if let Some(ops) = op_budget {
            vm.set_op_budget(ops);
        }
        // a runaway `push` must not take the machine with it
        vm.set_mem_budget(1 << 30);
        let results = vm.run_tests();
        let ops = results.iter().map(|r| r.ops).sum();
        let failed: Vec<_> = results.iter().filter(|r| !r.passed()).collect();
        let outcome = if failed.is_empty() {
            Outcome::Passed
        } else if failed.iter().any(|r| r.error.as_deref().is_some_and(|e| e.contains(OUT_OF_OPS))) {
            Outcome::Timeout
        } else {
            Outcome::Failed {
                by: failed.iter().map(|r| r.name.clone()).collect(),
                first_error: failed[0].error.clone().unwrap_or_else(|| "not reached".into()),
            }
        };
        (outcome, results.len(), ops)
    }));
    let total_ms = t0.elapsed().as_secs_f64() * 1e3;
    match ran {
        Ok((outcome, checks, ops)) => Run { outcome, checks, ops, compile_ms, run_ms: total_ms - compile_ms },
        Err(p) => {
            let why = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_else(|| "panic".into());
            Run { outcome: Outcome::Panicked { why }, checks: 0, ops: 0, compile_ms, run_ms: total_ms - compile_ms }
        }
    }
}

/// The files a program is compiled with, one of which is mutated.
#[derive(Debug, Clone)]
pub struct Target {
    /// (name, source), in load order
    pub files: Vec<(String, String)>,
    /// which of `files` is under test
    pub subject: usize,
}

impl Target {
    /// One file, compiled alone.
    pub fn single(name: &str, src: &str) -> Target {
        Target { files: vec![(name.to_string(), src.to_string())], subject: 0 }
    }

    pub fn source(&self) -> &str {
        &self.files[self.subject].1
    }

    /// The checks on the files with `subject` replaced by `text`.
    pub fn run_with(&self, text: &str, op_budget: Option<u64>) -> Run {
        let files: Vec<(&str, &str)> = self
            .files
            .iter()
            .enumerate()
            .map(|(i, (n, s))| (n.as_str(), if i == self.subject { text } else { s.as_str() }))
            .collect();
        run_checks(&files, op_budget)
    }

    /// The unmutated run. It must pass, or no mutant result means anything.
    pub fn baseline(&self) -> Run {
        self.run_with(self.source(), None)
    }

    /// A kit page as the app loads it: `host/web/lessons/<kit>.lina`
    /// beside the kits it `use`s. `use "img"` splices the host's scene
    /// vocabulary in the app; here `enum Img` through the `Draw` pact
    /// comes from `host.lina` and `raster` from the img kit, as
    /// `tools/wos/run.sh` does.
    pub fn lesson(root: &std::path::Path, kit: &str) -> Result<Target, String> {
        let read = |p: std::path::PathBuf| std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()));
        let mut files: Vec<(String, String)> = Vec::new();
        let mut todo = vec![kit.to_string()];
        while let Some(name) = todo.pop() {
            if files.iter().any(|(n, _)| *n == format!("{name}.mim")) {
                continue;
            }
            let src = if name == "img" {
                let host = read(root.join("host/eval/src/host.lina"))?;
                let img_kit = read(root.join("host/web/games/img.lina"))?;
                let from = host.find("\nenum Img {").ok_or("host.lina has no enum Img")? + 1;
                let pact = from + host[from..].find("\npact Draw {").ok_or("host.lina has no pact Draw")?;
                let to = pact + host[pact..].find("\n}\n").ok_or("pact Draw does not close")? + 3;
                let raster = img_kit.find("\nfn raster(").ok_or("img.lina has no fn raster")? + 1;
                let raster_end = raster + img_kit[raster..].find("\n}\n").ok_or("fn raster does not close")? + 3;
                format!("{}{}", &host[from..to], &img_kit[raster..raster_end])
            } else {
                read(root.join(format!("host/web/lessons/{name}.lina")))?
            };
            for line in src.lines() {
                if let Some(rest) = line.trim().strip_prefix("use \"")
                    && let Some(dep) = rest.strip_suffix("\";")
                {
                    todo.push(dep.to_string());
                }
            }
            files.push((format!("{name}.mim"), src));
        }
        // dependencies first, then the kit, then a page that uses it
        files.reverse();
        let subject = files.iter().position(|(n, _)| *n == format!("{kit}.mim")).unwrap();
        files.push(("main.mim".to_string(), format!("use \"{kit}\";\n")));
        Ok(Target { files, subject })
    }
}

/// The op budget for a mutant: generous beside the baseline, so only a
/// loop that does not end reaches it.
pub fn budget_for(baseline: &Run) -> u64 {
    budget_times(baseline, 10)
}

/// `times` the ops the unmutated checks took, and never under 2 million.
pub fn budget_times(baseline: &Run, times: u64) -> u64 {
    baseline.ops.saturating_mul(times).max(2_000_000)
}
