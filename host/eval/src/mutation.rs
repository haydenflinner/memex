//! Program mutation testing for Mimas source.
//!
//! Coverage answers "did the oracle run this code?". Mutation testing
//! answers the sharper question: when the program is wrong in one small,
//! plausible way, do the checks notice? A mutant is killed when the
//! oracle suite fails and survives when the suite still passes. Every
//! survivor is either an equivalent mutant or a hole in the oracle.
//!
//! The operators work at the source/AST layer, as coverage probes do:
//! parse the page, choose exact source spans, and rewrite one span per
//! mutant. Evaluation uses one fresh deterministic VM per mutant. After
//! the mutant's top level runs, the runner snapshots the VM, executes
//! the oracle suite, restores the snapshot and executes it again; the
//! two suites must agree bit-for-bit (same failures in the same order,
//! same deterministic op counts). This makes snapshot/restore the
//! mutant-isolation boundary instead of a process fork, and it makes
//! nondeterministic oracles visible instead of letting them cast votes.

use std::collections::BTreeSet;
use std::ops::Range;

use parse::{
    lex::{Lexer, TokKind},
    Access, EvaluationOp, Expr, ExprKind, FStringPart, Item, ItemKind, Literal, Parser, Stmt,
    StmtKind,
};
use serde::Serialize;
use shared::{Located, Span};

/// The source-level operators v1 knows. The set is intentionally small:
/// each mutation means a plausible programmer error, not a random byte edit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MutationOperator {
    /// `< ↔ <=`, `> ↔ >=`, `== ↔ !=`.
    ComparisonFlip,
    /// `+ ↔ -`, `* ↔ /`, integer division → `*`.
    ArithmeticSwap,
    /// A plain numeric literal ± 1. Both directions are separate mutants.
    ConstantOffByOne,
    /// `if`/`while` condition → `!(condition)`.
    ConditionNegation,
    /// Remove an assignment or a call expression statement.
    StatementRemoval,
    /// Swap the left and right operands of a noncommutative arithmetic infix.
    OperandSwap,
}

impl MutationOperator {
    pub const ALL: [Self; 6] = [
        Self::ComparisonFlip,
        Self::ArithmeticSwap,
        Self::ConstantOffByOne,
        Self::ConditionNegation,
        Self::StatementRemoval,
        Self::OperandSwap,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::ComparisonFlip => "comparison_flip",
            Self::ArithmeticSwap => "arithmetic_swap",
            Self::ConstantOffByOne => "constant_off_by_one",
            Self::ConditionNegation => "condition_negation",
            Self::StatementRemoval => "statement_removal",
            Self::OperandSwap => "operand_swap",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "comparison_flip" | "comparison" | "cmp" => Self::ComparisonFlip,
            "arithmetic_swap" | "arithmetic" | "arith" => Self::ArithmeticSwap,
            "constant_off_by_one" | "constant" | "const" => Self::ConstantOffByOne,
            "condition_negation" | "condition" | "negation" => Self::ConditionNegation,
            "statement_removal" | "statement" | "removal" => Self::StatementRemoval,
            "operand_swap" | "operands" | "swap" => Self::OperandSwap,
            _ => return None,
        })
    }
}

/// How much of a source to mutate. Lines are 1-based and inclusive.
#[derive(Debug, Clone)]
pub struct ScanSpec {
    pub operators: Vec<MutationOperator>,
    /// 1-based inclusive line range. `None` scans the whole source.
    pub lines: Option<(usize, usize)>,
    /// Stop before the first top-level `check` line. Useful for the usual
    /// lesson layout where implementation precedes the oracle block.
    pub before_first_check: bool,
    /// Byte range inside `source`, for callers scanning one page inside a
    /// spliced program. Lines still filter after this range.
    pub bytes: Option<Range<usize>>,
    /// Deterministic cap in source order. `None` emits every mutant.
    pub max_mutants: Option<usize>,
}

impl Default for ScanSpec {
    fn default() -> Self {
        Self {
            operators: MutationOperator::ALL.to_vec(),
            lines: None,
            before_first_check: false,
            bytes: None,
            max_mutants: None,
        }
    }
}

/// One one-edit program mutant. `text` is the whole mutated source and is
/// omitted from reports; the span/original/replacement identify the edit.
#[derive(Debug, Clone, Serialize)]
pub struct Mutant {
    pub id: usize,
    pub operator: MutationOperator,
    /// A short operator-specific description (`< -> <=`, `n + 1`, …).
    pub change: String,
    /// Byte span in the unmutated scan source.
    pub span: (usize, usize),
    /// 1-based line in the unmutated scan source.
    pub line: usize,
    /// Enclosing function, `<top>` at top level.
    pub function: String,
    pub original: String,
    pub replacement: String,
    #[serde(skip)]
    pub text: String,
}

struct Toks<'s> {
    kind: TokKind<'s>,
    start: usize,
    end: usize,
}

struct Scan<'a> {
    src: &'a str,
    lines: crate::LineTable,
    tokens: Vec<Toks<'a>>,
    operators: BTreeSet<MutationOperator>,
    range: Range<usize>,
    line_range: Option<(usize, usize)>,
    max: usize,
    mutants: Vec<Mutant>,
    function: String,
}

impl<'a> Scan<'a> {
    fn enabled(&self, op: MutationOperator) -> bool {
        self.operators.contains(&op)
    }

    fn in_scope(&self, s: Span) -> bool {
        if s.is_synthetic() || s.start() > s.end() || s.end() > self.src.len() {
            return false;
        }
        if s.start() < self.range.start || s.end() > self.range.end {
            return false;
        }
        if let Some((lo, hi)) = self.line_range {
            let line = self.lines.line_of(s.start()) + 1;
            if line < lo || line > hi {
                return false;
            }
        }
        true
    }

    fn add(&mut self, operator: MutationOperator, s: Span, replacement: String, change: String) {
        if !self.enabled(operator) || !self.in_scope(s) || self.mutants.len() >= self.max {
            return;
        }
        let original = self.src[s.start()..s.end()].to_string();
        if original == replacement {
            return;
        }
        let mut text = String::with_capacity(self.src.len() + replacement.len());
        text.push_str(&self.src[..s.start()]);
        text.push_str(&replacement);
        text.push_str(&self.src[s.end()..]);
        let id = self.mutants.len();
        self.mutants.push(Mutant {
            id,
            operator,
            change,
            span: (s.start(), s.end()),
            line: self.lines.line_of(s.start()) + 1,
            function: self.function.clone(),
            original,
            replacement,
            text,
        });
    }

    /// The operator token between an infix node's operands. AST operators do
    /// not carry spans, so recover the exact source token with the lexer.
    fn infix_span(&self, want: TokKind, left: &Expr, right: &Expr) -> Option<Span> {
        let a = left.location().span().end();
        let b = right.location().span().start();
        self.tokens.iter().find_map(|t| {
            (t.kind == want && t.start >= a && t.end <= b).then(|| Span::new(t.start, t.end))
        })
    }

    fn op_text(&self, s: Span) -> &str {
        &self.src[s.start()..s.end()]
    }

    fn comparison(&mut self, e: &parse::Equality) {
        use parse::EqualityOp as Op;
        let replacement = match e.op {
            Op::Less => "<=",
            Op::LessOrEqual => "<",
            Op::Greater => ">=",
            Op::GreaterOrEqual => ">",
            Op::Equal => "!=",
            Op::NotEqual => "==",
        };
        let want = TokKind::from(e.op);
        if let Some(s) = self.infix_span(want, &e.left, &e.right) {
            let change = format!("{} -> {replacement}", self.op_text(s));
            self.add(
                MutationOperator::ComparisonFlip,
                s,
                replacement.into(),
                change,
            );
        }
    }

    fn arithmetic(&mut self, outer: &Expr, e: &parse::Evaluation) {
        use EvaluationOp as Op;
        let swapped = match e.op {
            Op::Plus => Some("-"),
            Op::Minus => Some("+"),
            Op::Multiply => Some("/"),
            Op::Divide => Some("*"),
            // Mimas's integer division has no inverse operator mutation in
            // v1; making it a multiply is the useful off-by-shape error.
            Op::Div | Op::Obelus => Some("*"),
            _ => None,
        };
        let want = TokKind::from(e.op);
        let mut op_span = self.infix_span(want, &e.left, &e.right);
        if op_span.is_none() && matches!(e.op, Op::Div | Op::Obelus) {
            // The printed-friendly `÷` lexes as Obelus even though the AST
            // folds it to Div.
            op_span = self.infix_span(TokKind::Obelus, &e.left, &e.right);
        }
        if let (Some(rep), Some(s)) = (swapped, op_span) {
            let change = format!("{} -> {rep}", self.op_text(s));
            self.add(MutationOperator::ArithmeticSwap, s, rep.into(), change);
        }

        let noncommutative = matches!(
            e.op,
            Op::Minus | Op::Divide | Op::Div | Op::Obelus | Op::Modulo
        );
        if noncommutative {
            let whole = outer.location().span();
            if let Some(os) = op_span {
                let op = self.op_text(os);
                let ls = e.left.location().span();
                let l = &self.src[ls.start()..ls.end()];
                let rs = e.right.location().span();
                let r = &self.src[rs.start()..rs.end()];
                let replacement = format!("({r}) {op} ({l})");
                self.add(
                    MutationOperator::OperandSwap,
                    whole,
                    replacement,
                    format!("swap operands around {op}"),
                );
            }
        }
    }

    fn numeric(&mut self, lit: &Literal, s: Span) {
        if !self.enabled(MutationOperator::ConstantOffByOne) || !self.in_scope(s) {
            return;
        }
        let text = &self.src[s.start()..s.end()];
        // Quantities (`3px`) and digit-separated literals are outside v1.
        // The AST has already folded units into the value, so only mutate
        // when the source token itself is one plain Rust-parseable number.
        if text.contains('_') {
            return;
        }
        match lit {
            Literal::Int(n) => {
                if text.parse::<i64>() != Ok(*n) {
                    return;
                }
                if let Some(v) = n.checked_add(1) {
                    self.add(
                        MutationOperator::ConstantOffByOne,
                        s,
                        v.to_string(),
                        format!("{n} -> {v}"),
                    );
                }
                if let Some(v) = n.checked_sub(1) {
                    self.add(
                        MutationOperator::ConstantOffByOne,
                        s,
                        v.to_string(),
                        format!("{n} -> {v}"),
                    );
                }
            }
            Literal::Float(n) => {
                if text.parse::<f64>().is_err() {
                    return;
                }
                for v in [*n + 1.0, *n - 1.0] {
                    let mut rep = v.to_string();
                    if !rep.contains(|c| matches!(c, '.' | 'e' | 'E')) {
                        rep.push_str(".0");
                    }
                    self.add(
                        MutationOperator::ConstantOffByOne,
                        s,
                        rep,
                        format!("{n} -> {v}"),
                    );
                }
            }
            _ => {}
        }
    }

    fn negate_condition(&mut self, condition: &Expr) {
        let s = condition.location().span();
        if !self.in_scope(s) {
            return;
        }
        let original = self.src[s.start()..s.end()].to_string();
        self.add(
            MutationOperator::ConditionNegation,
            s,
            format!("!({original})"),
            "negate condition".into(),
        );
    }

    fn removal(&mut self, st: &Stmt) {
        let side_effect = match st.kind() {
            StmtKind::Assignment(_) => true,
            // A bare call is the expression statement that can plausibly
            // exist for its side effect (`xs.push(v)`, `fix(u)`). A bare
            // arithmetic expression would make an equivalent mutant.
            StmtKind::Expr(e) => matches!(e.kind(), ExprKind::Call(_)),
            _ => false,
        };
        if !side_effect {
            return;
        }
        let sp = st.location().span();
        if !self.in_scope(sp) {
            return;
        }
        // `end_stmt` normally includes the semicolon. When it does not,
        // take one immediate semicolon too so no empty statement remains.
        let mut end = sp.end();
        if self.src[end..].starts_with(';') {
            end += 1;
        }
        let s = Span::new(sp.start(), end);
        self.add(
            MutationOperator::StatementRemoval,
            s,
            String::new(),
            "remove statement".into(),
        );
    }

    fn stmt(&mut self, st: &Stmt) {
        // A block `check` is oracle code, not implementation. Its desugared
        // statements keep the `check` statement span, so the text still opens
        // with the contextual keyword.
        let ss = st.location().span();
        if ss.end() <= self.src.len()
            && self.src[ss.start()..ss.end()]
                .trim_start()
                .starts_with("check ")
        {
            return;
        }
        self.removal(st);
        match st.kind() {
            StmtKind::Let(l) => {
                self.expr(&l.right);
                if let Some(e) = &l.else_branch {
                    self.expr(e);
                }
            }
            StmtKind::Assignment(a) => {
                self.expr(&a.left);
                self.expr(&a.right);
            }
            StmtKind::Expr(e) => self.expr(e),
            StmtKind::Item(it) => self.item(it, ""),
            StmtKind::Module(_) | StmtKind::Unit(_) | StmtKind::Needs(_) => {}
        }
    }

    fn item(&mut self, item: &Item, prefix: &str) {
        match item.kind() {
            ItemKind::Function(f) => {
                let outer =
                    std::mem::replace(&mut self.function, format!("{prefix}{}", f.name.lexeme));
                self.expr(&f.body);
                self.function = outer;
            }
            ItemKind::Impl(imp) => {
                let p = format!("{}::", imp.target.lexeme);
                for it in &imp.items {
                    self.item(it, &p);
                }
            }
            // `check` lines lower to Tests items: oracle, never implementation.
            ItemKind::Tests(_) => {}
            ItemKind::Const(c) => self.expr(&c.right),
            _ => {}
        }
    }

    /// Macro/desugared control nodes often share a callsite span but do not
    /// textually start with their keyword. Coverage uses the same test; do
    /// not splice into text the programmer did not write.
    fn desugared(&self, e: &Expr) -> bool {
        let s = e.location().span();
        if s.start() >= self.src.len() {
            return false;
        }
        let head = &self.src[s.start()..];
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

    fn expr(&mut self, e: &Expr) {
        if self.desugared(e) {
            return;
        }
        match e.kind() {
            ExprKind::If(i) => {
                if i.binding.is_none() {
                    self.negate_condition(&i.condition);
                }
                self.expr(&i.condition);
                self.expr(&i.main_body);
                if let Some(el) = &i.else_expr {
                    self.expr(el);
                }
            }
            ExprKind::While(w) => {
                if w.binding.is_none() {
                    self.negate_condition(&w.header);
                }
                self.expr(&w.header);
                self.expr(&w.body);
            }
            ExprKind::Equality(x) => {
                self.comparison(x);
                self.expr(&x.left);
                self.expr(&x.right);
            }
            ExprKind::Evaluation(x) => {
                self.arithmetic(e, x);
                self.expr(&x.left);
                self.expr(&x.right);
            }
            ExprKind::Literal(l) => {
                self.numeric(l, e.location().span());
                match l {
                    Literal::Array(xs) | Literal::Tuple(xs) => {
                        for x in xs {
                            self.expr(x);
                        }
                    }
                    Literal::Record(fields) => {
                        for (_, v) in fields {
                            self.expr(v);
                        }
                    }
                    Literal::Struct(st) => {
                        for (_, v) in &st.fields {
                            self.expr(v);
                        }
                        if let Some(base) = &st.base {
                            self.expr(base);
                        }
                    }
                    _ => {}
                }
            }
            ExprKind::Logical(x) => {
                self.expr(&x.left);
                self.expr(&x.right);
            }
            ExprKind::Block(b) => {
                for st in &b.body {
                    self.stmt(st);
                }
                if let Some(t) = &b.yielded_expr {
                    self.expr(t);
                }
            }
            ExprKind::Closure(c) => self.expr(&c.body),
            ExprKind::Call(c) => {
                self.expr(&c.left);
                for a in &c.arguments {
                    self.expr(&a.value);
                }
            }
            ExprKind::Access(a) => match a {
                Access::Dot { left, right, .. } => {
                    self.expr(left);
                    self.expr(right);
                }
                Access::DoubleColon { left, .. } => self.expr(left),
                Access::Square { left, key, .. } => {
                    self.expr(left);
                    self.expr(key);
                }
                Access::Identity { .. } => {}
            },
            ExprKind::Match(m) => {
                self.expr(&m.identity);
                for case in &m.cases {
                    if let Some(g) = case.guard() {
                        self.expr(g);
                    }
                    self.expr(case.body());
                }
            }
            ExprKind::Absolve(x) => {
                self.expr(&x.left);
                self.expr(&x.handler);
            }
            ExprKind::Catch(x) => {
                self.expr(&x.body);
                self.expr(&x.handler);
            }
            ExprKind::Break(x) => {
                if let Some(v) = &x.value {
                    self.expr(v);
                }
            }
            ExprKind::Return(x) => {
                if let Some(v) = &x.value {
                    self.expr(v);
                }
            }
            ExprKind::Collect(x) => self.expr(&x.value),
            ExprKind::Raise(x) => self.expr(&x.value),
            ExprKind::In(x) => {
                self.expr(&x.left);
                self.expr(&x.right);
            }
            ExprKind::Is(x) => self.expr(&x.left),
            ExprKind::Coalescence(x) => {
                self.expr(&x.left);
                self.expr(&x.right);
            }
            ExprKind::Range(x) => {
                self.expr(&x.start);
                self.expr(&x.end);
            }
            ExprKind::For(x) => {
                self.expr(&x.iterator);
                self.expr(&x.body);
            }
            ExprKind::Loop(x) => self.expr(&x.body),
            ExprKind::FString(x) => {
                for part in &x.parts {
                    if let FStringPart::Expr(v) = part {
                        self.expr(v);
                    }
                }
            }
            ExprKind::Grouping(x) => self.expr(&x.inner),
            ExprKind::Unary(x) => self.expr(&x.right),
            ExprKind::Unwrap(x) => self.expr(&x.expr),
            ExprKind::Propagate(x) => self.expr(&x.expr),
            ExprKind::Ident(_)
            | ExprKind::Continue(_)
            | ExprKind::Poison(_)
            | ExprKind::Atom(_) => {}
        }
    }
}

// r[impl eval.mutation]
/// Generate one-edit mutants of `source`. Top-level and block `check` code
/// is never mutated: mutation testing evaluates the oracle, so editing the
/// oracle would make the result circular.
pub fn scan(source: &str, spec: &ScanSpec) -> Result<Vec<Mutant>, String> {
    let (ast, errs) = Parser::new_extending(Lexer::new(source, 0, "page".to_owned())).into_ast();
    if let Some(e) = errs.first() {
        return Err(format!("parse: {e}"));
    }
    let lines = crate::LineTable::new(source);
    let mut range = spec
        .bytes
        .clone()
        .map(|r| r.start.min(source.len())..r.end.min(source.len()))
        .unwrap_or(0..source.len());
    if spec.before_first_check {
        if let Some(first) = literate_page::checks::parse(source).first() {
            range.end = range.end.min(lines.start(first.line.saturating_sub(1)));
        }
    }
    let tokens = Lexer::new(source, 0, "page".to_owned())
        .map(|t| Toks {
            kind: t.kind,
            start: t.location.span().start(),
            end: t.location.span().end(),
        })
        .collect();
    let mut scan = Scan {
        src: source,
        lines,
        tokens,
        operators: spec.operators.iter().copied().collect(),
        range,
        line_range: spec.lines,
        max: spec.max_mutants.unwrap_or(usize::MAX),
        mutants: Vec::new(),
        function: "<top>".into(),
    };
    for st in ast.own_stmts() {
        scan.stmt(st);
    }
    // The same source edit can be discovered through two AST paths (notably
    // a comparison inside a negated condition's rewritten tree). Keep the
    // first, stable source-order instance.
    let mut seen = BTreeSet::new();
    scan.mutants
        .retain(|m| seen.insert((m.span, m.replacement.clone())));
    for (id, m) in scan.mutants.iter_mut().enumerate() {
        m.id = id;
    }
    Ok(scan.mutants)
}

/// Bounds and determinism controls for one oracle-suite run.
#[derive(Debug, Clone, Copy)]
pub struct OracleSpec {
    /// Seed installed before the top level. A program may reseed itself;
    /// the important part is that the harness never uses entropy.
    pub seed: u64,
    pub per_check_ops: u64,
    pub total_ops: u64,
    pub mem: usize,
    /// Restore the post-top-level snapshot and require a second suite run
    /// to agree exactly with the first.
    pub verify_determinism: bool,
}

impl Default for OracleSpec {
    fn default() -> Self {
        Self {
            seed: 0x4d49_4d41_5354_4553,
            per_check_ops: 2_000_000,
            total_ops: 20_000_000,
            mem: crate::eval_mem_budget(),
            verify_determinism: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckOutcome {
    pub name: String,
    pub ok: bool,
    pub message: String,
    pub ops: u64,
    pub not_reached: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OracleOutcome {
    pub compile_error: Option<String>,
    pub top_level_error: Option<String>,
    pub checks: Vec<CheckOutcome>,
    pub ops: u64,
    /// Whether the snapshot/restore verification ran and matched exactly.
    pub deterministic: bool,
    /// Snapshot/restore infrastructure notes, empty on the happy path.
    pub notes: Vec<String>,
}

impl OracleOutcome {
    /// The oracle suite's verdict on this program. No checks is still a
    /// passing oracle — every mutant survives it, which is the correct
    /// mutation-testing interpretation of an empty oracle.
    pub fn passes(&self) -> bool {
        self.compile_error.is_none()
            && self.top_level_error.is_none()
            && self.checks.iter().all(|c| c.ok)
    }
}

fn clear_check_fixtures(vm: &mut lina::Vm) {
    let _ = vm.fixture::<lina::vm::fixtures::Witnesses>().take();
    let _ = vm
        .fixture::<lina::vm::fixtures::BlockChecks>()
        .take_fresh();
    let _ = vm
        .fixture::<lina::vm::fixtures::BlockChecks>()
        .take_unreached();
}

fn run_suite(vm: &mut lina::Vm, spec: &OracleSpec) -> (Vec<CheckOutcome>, u64) {
    let mut out = Vec::new();
    let mut spent = 0u64;
    let mut total_left = spec.total_ops;
    for name in vm.tests().to_vec() {
        if total_left == 0 {
            out.push(CheckOutcome {
                name,
                ok: false,
                message: "skipped — the oracle run used all of its op budget".into(),
                ops: 0,
                not_reached: false,
            });
            continue;
        }
        let budget = spec.per_check_ops.min(total_left);
        vm.set_op_budget(budget);
        clear_check_fixtures(vm);
        let before = vm.ops_left();
        let ran = vm.call_fn_result(&name);
        let used = before.saturating_sub(vm.ops_left());
        spent = spent.saturating_add(used);
        total_left = total_left.saturating_sub(used);
        let block_miss = vm
            .fixture::<lina::vm::fixtures::BlockChecks>()
            .take_fresh();
        let not_reached = vm
            .fixture::<lina::vm::fixtures::BlockChecks>()
            .take_unreached();
        let (ok, message) = match ran {
            Err(e) => (false, crate::headline(&e)),
            Ok(lina::vm::Captured::Bool(false)) => (false, "assertion failed".into()),
            Ok(lina::vm::Captured::Bool(true) | lina::vm::Captured::Null) => {
                if let Some(miss) = block_miss {
                    (false, format!("a check in a block it ran failed: {miss}"))
                } else if not_reached {
                    (false, "not reached".into())
                } else {
                    (true, "ok".into())
                }
            }
            Ok(other) => (false, format!("check produced {other:?}, expected true")),
        };
        out.push(CheckOutcome {
            name,
            ok,
            message,
            ops: used,
            not_reached,
        });
    }
    (out, spent)
}

/// Compile and run a program's `#[test]`/`check` oracle suite under a
/// deterministic harness. This is intentionally narrower than the page
/// runner's rich report: mutation testing needs one reproducible verdict
/// per mutant, not operand pictures or failure tapes.
pub fn evaluate_oracle(source: &str, spec: &OracleSpec) -> OracleOutcome {
    let mut notes = Vec::new();
    let mut vm = match crate::compile_page(source, spec.mem, false) {
        Ok(vm) => vm,
        Err(e) => {
            return OracleOutcome {
                compile_error: Some(crate::headline(&e)),
                top_level_error: None,
                checks: Vec::new(),
                ops: 0,
                deterministic: false,
                notes,
            }
        }
    };
    vm.fixture::<lina::vm::fixtures::Rng>().seed(spec.seed);
    let mut total_left = spec.total_ops;
    let top_budget = spec.per_check_ops.min(total_left);
    vm.set_op_budget(top_budget);
    crate::sim::SimHost::set_resolver(&mut vm, crate::no_pages());
    crate::game::session_request_quit(&mut vm);
    let before_top = vm.ops_left();
    let top_err = vm.run().err();
    let top_spent = before_top.saturating_sub(vm.ops_left());
    total_left = total_left.saturating_sub(top_spent);
    if let Some(e) = top_err {
        return OracleOutcome {
            compile_error: None,
            top_level_error: Some(crate::headline(&e)),
            checks: Vec::new(),
            ops: top_spent,
            deterministic: false,
            notes,
        };
    }
    clear_check_fixtures(&mut vm);
    let mut suite_spec = *spec;
    suite_spec.total_ops = total_left;
    let snap = vm.snapshot();
    let rng_state = vm.fixture::<lina::vm::fixtures::Rng>().state();
    if let Err(e) = &snap {
        notes.push(format!(
            "snapshot unavailable, determinism was not verified: {e}"
        ));
    }
    let (first, first_ops) = run_suite(&mut vm, &suite_spec);
    let mut deterministic = false;
    if spec.verify_determinism {
        if let Ok(snap) = &snap {
            match vm.restore(snap) {
                Ok(()) => {
                    if let Some(state) = rng_state {
                        vm.fixture::<lina::vm::fixtures::Rng>().seed(state);
                    }
                    let (second, _) = run_suite(&mut vm, &suite_spec);
                    deterministic = first == second;
                    if !deterministic {
                        notes.push(
                            "the oracle suite did not reproduce bit-exactly after snapshot restore"
                                .into(),
                        );
                    }
                }
                Err(e) => notes.push(format!("restore failed, determinism was not verified: {e}")),
            }
        }
    }
    OracleOutcome {
        compile_error: None,
        top_level_error: None,
        checks: first,
        ops: top_spent.saturating_add(first_ops),
        deterministic,
        notes,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MutantStatus {
    /// The oracle suite failed: the checks caught this program error.
    Killed,
    /// The oracle suite still passed: a hole in the checks unless the
    /// mutant is provably equivalent.
    Survived,
    /// The mutant does not compile or typecheck. Excluded from the score,
    /// as is standard for stillborn mutants.
    Invalid,
    /// The two snapshot-isolated oracle runs disagreed. Excluded: an
    /// unstable oracle cannot testify either way.
    Unstable,
    /// Harness failure (snapshot/restore or an internal error). Excluded.
    Error,
    /// A human-reviewed equivalent mutant: different text, same semantics
    /// in this program context. Excluded from the score.
    Equivalent,
}

#[derive(Debug, Clone, Serialize)]
pub struct MutantOutcome {
    #[serde(flatten)]
    pub mutant: Mutant,
    pub status: MutantStatus,
    pub oracle: OracleOutcome,
}

#[derive(Debug, Clone, Serialize)]
pub struct MutationReport {
    pub schema: u8,
    pub source_hash: String,
    pub seed: u64,
    pub operators: Vec<MutationOperator>,
    pub baseline: OracleOutcome,
    pub total: usize,
    pub valid: usize,
    pub killed: usize,
    pub survived: usize,
    pub invalid: usize,
    pub unstable: usize,
    pub errors: usize,
    pub equivalent: usize,
    /// killed / (killed + survived); `null` when no valid mutant exists.
    pub mutation_score: Option<f64>,
    pub mutants: Vec<MutantOutcome>,
}

impl MutationReport {
    pub fn survivors(&self) -> impl Iterator<Item = &MutantOutcome> {
        self.mutants
            .iter()
            .filter(|m| matches!(m.status, MutantStatus::Survived))
    }
}

pub fn summarize(
    source: &str,
    operators: Vec<MutationOperator>,
    seed: u64,
    baseline: OracleOutcome,
    mutants: Vec<MutantOutcome>,
) -> MutationReport {
    let total = mutants.len();
    let killed = mutants
        .iter()
        .filter(|m| m.status == MutantStatus::Killed)
        .count();
    let survived = mutants
        .iter()
        .filter(|m| m.status == MutantStatus::Survived)
        .count();
    let invalid = mutants
        .iter()
        .filter(|m| m.status == MutantStatus::Invalid)
        .count();
    let unstable = mutants
        .iter()
        .filter(|m| m.status == MutantStatus::Unstable)
        .count();
    let errors = mutants
        .iter()
        .filter(|m| m.status == MutantStatus::Error)
        .count();
    let equivalent = mutants
        .iter()
        .filter(|m| m.status == MutantStatus::Equivalent)
        .count();
    let valid = killed + survived;
    let mutation_score = (valid > 0).then(|| killed as f64 / valid as f64);
    MutationReport {
        schema: 2,
        source_hash: blake3::hash(source.as_bytes()).to_hex().to_string(),
        seed,
        operators,
        baseline,
        total,
        valid,
        killed,
        survived,
        invalid,
        unstable,
        errors,
        equivalent,
        mutation_score,
        mutants,
    }
}

/// Evaluate one already-built mutant program. `program` is the complete
/// compilable source; callers that mutate an unspliced page splice first.
pub fn evaluate_mutant(mutant: Mutant, program: &str, spec: &OracleSpec) -> MutantOutcome {
    let oracle = evaluate_oracle(program, spec);
    let status = if oracle.compile_error.is_some() {
        MutantStatus::Invalid
    } else if spec.verify_determinism && !oracle.deterministic {
        MutantStatus::Unstable
    } else if !oracle.notes.is_empty()
        && oracle.notes.iter().any(|n| n.starts_with("restore failed"))
    {
        MutantStatus::Error
    } else if oracle.passes() {
        MutantStatus::Survived
    } else {
        MutantStatus::Killed
    };
    MutantOutcome {
        mutant,
        status,
        oracle,
    }
}

/// Scan `source`, then evaluate every mutant against that same complete
/// source. For an unspliced page, use [`scan`] + [`evaluate_mutant`] and
/// splice each mutant program before evaluation, as `examples/mutate.rs` does.
pub fn run_program_mutants(
    source: &str,
    scan_spec: &ScanSpec,
    oracle_spec: &OracleSpec,
) -> Result<MutationReport, String> {
    let mutants = scan(source, scan_spec)?;
    let baseline = evaluate_oracle(source, oracle_spec);
    let outcomes = mutants
        .into_iter()
        .map(|m| {
            let program = m.text.clone();
            evaluate_mutant(m, &program, oracle_spec)
        })
        .collect();
    Ok(summarize(
        source,
        scan_spec.operators.clone(),
        oracle_spec.seed,
        baseline,
        outcomes,
    ))
}

/// Human-readable report. JSON is the machine interface; this is the
/// terminal/demo interface, deliberately terse enough to read live.
pub fn human_report(report: &MutationReport) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let score = report
        .mutation_score
        .map(|s| format!("{:.1}%", s * 100.0))
        .unwrap_or_else(|| "n/a".into());
    writeln!(
        out,
        "mutation score {score} — {} killed, {} survived, {} invalid, {} unstable, {} errors, {} equivalent ({} total)",
        report.killed, report.survived, report.invalid, report.unstable, report.errors, report.equivalent, report.total
    )
    .unwrap();
    if !report.baseline.passes() {
        writeln!(
            out,
            "WARNING: the unmutated program does not pass its oracle"
        )
        .unwrap();
    }
    if report.baseline.checks.is_empty() {
        writeln!(
            out,
            "WARNING: oracle suite has zero checks; every valid mutant must survive"
        )
        .unwrap();
    }
    let survivors: Vec<_> = report.survivors().collect();
    if survivors.is_empty() {
        writeln!(out, "survivors: none").unwrap();
    } else {
        writeln!(out, "survivors:").unwrap();
        for m in survivors {
            writeln!(
                out,
                "  #{} L{} {} {} — `{}` → `{}`",
                m.mutant.id,
                m.mutant.line,
                m.mutant.operator.name(),
                m.mutant.function,
                m.mutant.original,
                m.mutant.replacement
            )
            .unwrap();
        }
    }
    out
}
