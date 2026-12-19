//! Opt-in correctly rounded `f32` division and square root (`precise_math`).
//!
//! GPU division and square root are approximations. Vulkan allows 2.5 ulp
//! for `x / y` and 3 ulp for `sqrt`, and WebGPU passes that on. The checked
//! CPU VM (`skd_vm`) rounds both correctly, so a kernel that compares its
//! GPU output with the VM sees a drift of 1 to 3 ulp. A bigger `check`
//! tolerance hides that drift and real bugs with it. A module that asks for
//! `precise_math` instead gets the VM's exact answer on the GPU.
//!
//! The pass runs on the Naga module of each entry point, before the WGSL
//! and GLSL ES writers. It swaps each scalar `f32` division, `sqrt` and
//! `inverseSqrt` for a call of a generated helper. The helper takes the
//! hardware's result and corrects it to the nearest float with exact
//! arithmetic:
//!
//! - the product `q * b` is split exactly into `p + e` (Dekker's product: a
//!   Veltkamp split by 4097 and four partial products, each with one
//!   rounding);
//! - the remainder `r = a - q b = (a - p) - e` is then exact for a candidate
//!   within a few ulp of the quotient (`a - p` by Sterbenz);
//! - `q` is the nearest float if `2 |r| < |b| * gap`, where `gap` is the
//!   distance to the neighbour on the remainder's side. Otherwise the
//!   neighbour becomes the candidate. Three tries cover the 3 ulp bound.
//!   The square root is the same with `r = x - s s`.
//!
//! The tries are selects, not branches. Each try is idempotent: when the
//! candidate is already the nearest float, a later try keeps it. So the
//! helper is one straight run of expressions, with no loop and no early
//! return, and every lane of a wave runs the same steps.
//!
//! Operands outside `[2^-60, 2^60]` (and zero, inf, NaN, subnormals) keep
//! the hardware result: the split would overflow there, or the partial
//! products would underflow.
//!
//! A module that does not ask keeps the hardware ops at full speed. A Bento
//! source asks with the line [`PRAGMA`], or a caller sets
//! `CompileOptions::precise_math`.
//!
//! Adapted from Makepad `platform/shader/src/shader_ir_precise.rs`
//! (Copyright (c) 2023 Makepad B.V., MIT License). See
//! host/web/lessons/credits.memex.
// r[impl shokado.precise.lower]

use std::collections::HashMap;

use naga::valid::{Capabilities, FunctionInfo, ModuleInfo, ValidationFlags, Validator};
use naga::{
    Arena, BinaryOperator as Bo, Block, Expression, Function, FunctionArgument, FunctionResult,
    Handle, Literal, MathFunction, Module, Range, Scalar, ScalarKind, Span, Statement, Type,
    TypeInner, UnaryOperator, UniqueArena,
};

/// A Bento source line that turns `precise_math` on for its module.
pub const PRAGMA: &str = "// shokado: precise_math";

/// The low end of the corrected range, 2^-60.
pub const LO: f32 = 8.673_617e-19;
/// The high end of the corrected range, 2^60.
pub const HI: f32 = 1.152_921_5e18;
/// Candidates a helper tries: enough for a 3 ulp hardware result.
pub const TRIES: u32 = 3;

/// The generated helper names, as the WGSL and GLSL output shows them.
pub const DIV_HELPER: &str = "skd_precise_div";
pub const SQRT_HELPER: &str = "skd_precise_sqrt";
pub const INVERSE_SQRT_HELPER: &str = "skd_precise_inverse_sqrt";

/// True when a Bento source asks for `precise_math` with [`PRAGMA`].
// r[impl shokado.precise.opt-in]
pub fn wants_precise(source: &str) -> bool {
    source.lines().any(|line| line.trim() == PRAGMA)
}

// ---------------------------------------------------------------------------
// The reference arithmetic. The helpers emit these same steps as Naga
// expressions, so a test of these functions is a test of the helpers' math.
// ---------------------------------------------------------------------------

/// The neighbouring float of a positive finite `v`: one bit pattern up or down.
fn step(v: f32, up: bool) -> f32 {
    let bits = v.to_bits();
    f32::from_bits(if up {
        bits.wrapping_add(1)
    } else {
        bits.wrapping_sub(1)
    })
}

/// Veltkamp's split of `v` into a 12-bit high part and the rest.
fn split(v: f32) -> (f32, f32) {
    let c = 4097.0 * v;
    let hi = c - (c - v);
    (hi, v - hi)
}

/// `a - q * b` with no rounding, for `q * b` within a factor two of `a`.
pub fn exact_remainder(a: f32, q: f32, b: f32) -> f32 {
    let p = q * b;
    let (qh, ql) = split(q);
    let (bh, bl) = split(b);
    let err = (((qh * bh - p) + qh * bl) + ql * bh) + ql * bl;
    (a - p) - err
}

// r[impl shokado.precise.range]
fn in_range(v: f32) -> bool {
    v > LO && v < HI
}

/// One correcting step of a positive quotient candidate `q` of `aa / ab`.
fn div_try(aa: f32, ab: f32, q: f32) -> f32 {
    let r = exact_remainder(aa, q, ab);
    let up = step(q, true);
    let down = step(q, false);
    let near_up = 2.0 * r < ab * (up - q);
    let near_down = -(2.0 * r) < ab * (q - down);
    if r >= 0.0 {
        if near_up {
            q
        } else {
            up
        }
    } else if near_down {
        q
    } else {
        down
    }
}

/// The nearest float to `a / b`, from a hardware quotient `hw` within 3 ulp.
// r[impl shokado.precise.div]
pub fn correct_div_f32(a: f32, b: f32, hw: f32) -> f32 {
    let (aa, ab, aq) = (a.abs(), b.abs(), hw.abs());
    if !(in_range(aa) && in_range(ab) && in_range(aq)) {
        return hw;
    }
    let mut c = aq;
    for _ in 0..TRIES {
        c = div_try(aa, ab, c);
    }
    if hw < 0.0 {
        -c
    } else {
        c
    }
}

/// One correcting step of a root candidate `s` of `x`.
fn sqrt_try(x: f32, s: f32) -> f32 {
    let r = exact_remainder(x, s, s);
    let up = step(s, true);
    let down = step(s, false);
    let near_up = r <= s * (up - s);
    let near_down = -r < s * (s - down);
    if r >= 0.0 {
        if near_up {
            s
        } else {
            up
        }
    } else if near_down {
        s
    } else {
        down
    }
}

/// The nearest float to `sqrt(x)`, from a hardware root `hw` within 3 ulp.
// r[impl shokado.precise.sqrt]
pub fn correct_sqrt_f32(x: f32, hw: f32) -> f32 {
    if !in_range(x) {
        return hw;
    }
    let mut c = hw;
    for _ in 0..TRIES {
        c = sqrt_try(x, c);
    }
    c
}

/// Bits as a line where neighbouring floats differ by one, negatives below zero.
fn ordered(v: f32) -> i64 {
    let b = v.to_bits() as i64;
    if b >= 0x8000_0000 {
        0x8000_0000 - b
    } else {
        b
    }
}

/// The ulp distance of two floats, counted through zero; 0 for equal bits.
pub fn ulp_diff_f32(a: f32, b: f32) -> u64 {
    (ordered(a) - ordered(b)).unsigned_abs()
}

/// The float `k` steps from `v` on the ordered line: a model of GPU drift.
pub fn drift_f32(v: f32, k: i64) -> f32 {
    let o = ordered(v) + k;
    f32::from_bits(if o < 0 {
        (0x8000_0000 - o) as u32
    } else {
        o as u32
    })
}

// ---------------------------------------------------------------------------
// The Naga pass
// ---------------------------------------------------------------------------

/// Counts of what [`lower_module`] replaced.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PreciseStats {
    pub divisions: usize,
    pub roots: usize,
    pub inverse_roots: usize,
}

impl PreciseStats {
    pub fn total(&self) -> usize {
        self.divisions + self.roots + self.inverse_roots
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Form {
    Div,
    Sqrt,
    InverseSqrt,
}

/// Builds the body of a helper as straight-line Naga expressions. Each run of
/// expressions that need an `Emit` gets one; literals and arguments do not.
struct Builder {
    f: Function,
    run: Option<u32>,
}

impl Builder {
    fn new(name: &str, args: &[&str], f32_ty: Handle<Type>) -> Self {
        let arguments = args
            .iter()
            .map(|a| FunctionArgument {
                name: Some((*a).to_string()),
                ty: f32_ty,
                binding: None,
            })
            .collect();
        let f = Function {
            name: Some(name.to_string()),
            arguments,
            result: Some(FunctionResult {
                ty: f32_ty,
                binding: None,
            }),
            ..Default::default()
        };
        Builder { f, run: None }
    }

    fn flush(&mut self) {
        if let Some(start) = self.run.take() {
            let end = self.f.expressions.len() as u32;
            let range = Range::from_index_range(start..end, &self.f.expressions);
            self.f.body.push(Statement::Emit(range), Span::UNDEFINED);
        }
    }

    fn push(&mut self, e: Expression) -> Handle<Expression> {
        let pre = e.needs_pre_emit();
        if pre {
            self.flush();
        }
        let h = self.f.expressions.append(e, Span::UNDEFINED);
        if !pre && self.run.is_none() {
            self.run = Some(h.index() as u32);
        }
        h
    }

    fn arg(&mut self, i: u32) -> Handle<Expression> {
        self.push(Expression::FunctionArgument(i))
    }

    fn lit(&mut self, v: f32) -> Handle<Expression> {
        self.push(Expression::Literal(Literal::F32(v)))
    }

    fn bin(
        &mut self,
        op: Bo,
        left: Handle<Expression>,
        right: Handle<Expression>,
    ) -> Handle<Expression> {
        self.push(Expression::Binary { op, left, right })
    }

    fn math(&mut self, fun: MathFunction, arg: Handle<Expression>) -> Handle<Expression> {
        self.push(Expression::Math {
            fun,
            arg,
            arg1: None,
            arg2: None,
            arg3: None,
        })
    }

    fn neg(&mut self, expr: Handle<Expression>) -> Handle<Expression> {
        self.push(Expression::Unary {
            op: UnaryOperator::Negate,
            expr,
        })
    }

    fn select(
        &mut self,
        condition: Handle<Expression>,
        accept: Handle<Expression>,
        reject: Handle<Expression>,
    ) -> Handle<Expression> {
        self.push(Expression::Select {
            condition,
            accept,
            reject,
        })
    }

    /// The neighbouring float of positive finite `v`, through its bits.
    fn step(&mut self, v: Handle<Expression>, up: bool) -> Handle<Expression> {
        let bits = self.push(Expression::As {
            expr: v,
            kind: ScalarKind::Uint,
            convert: None,
        });
        let one = self.push(Expression::Literal(Literal::U32(1)));
        let op = if up { Bo::Add } else { Bo::Subtract };
        let moved = self.bin(op, bits, one);
        self.push(Expression::As {
            expr: moved,
            kind: ScalarKind::Float,
            convert: None,
        })
    }

    fn split(&mut self, v: Handle<Expression>) -> (Handle<Expression>, Handle<Expression>) {
        let k = self.lit(4097.0);
        let c = self.bin(Bo::Multiply, k, v);
        let cv = self.bin(Bo::Subtract, c, v);
        let hi = self.bin(Bo::Subtract, c, cv);
        let lo = self.bin(Bo::Subtract, v, hi);
        (hi, lo)
    }

    fn remainder(
        &mut self,
        a: Handle<Expression>,
        q: Handle<Expression>,
        b: Handle<Expression>,
    ) -> Handle<Expression> {
        let p = self.bin(Bo::Multiply, q, b);
        let (qh, ql) = self.split(q);
        let (bh, bl) = self.split(b);
        let hh = self.bin(Bo::Multiply, qh, bh);
        let t = self.bin(Bo::Subtract, hh, p);
        let hl = self.bin(Bo::Multiply, qh, bl);
        let t = self.bin(Bo::Add, t, hl);
        let lh = self.bin(Bo::Multiply, ql, bh);
        let t = self.bin(Bo::Add, t, lh);
        let ll = self.bin(Bo::Multiply, ql, bl);
        let err = self.bin(Bo::Add, t, ll);
        let d = self.bin(Bo::Subtract, a, p);
        self.bin(Bo::Subtract, d, err)
    }

    /// `(LO < v) && (v < HI)` for a `v` that is already an absolute value.
    fn in_range(&mut self, v: Handle<Expression>) -> Handle<Expression> {
        let lo = self.lit(LO);
        let hi = self.lit(HI);
        let l = self.bin(Bo::Greater, v, lo);
        let h = self.bin(Bo::Less, v, hi);
        self.bin(Bo::LogicalAnd, l, h)
    }

    /// `select(r >= 0, select(near_up, q, up), select(near_down, q, down))`.
    fn pick(
        &mut self,
        r: Handle<Expression>,
        q: Handle<Expression>,
        near_up: Handle<Expression>,
        up: Handle<Expression>,
        near_down: Handle<Expression>,
        down: Handle<Expression>,
    ) -> Handle<Expression> {
        let zero = self.lit(0.0);
        let nonneg = self.bin(Bo::GreaterEqual, r, zero);
        let pos = self.select(near_up, q, up);
        let neg = self.select(near_down, q, down);
        self.select(nonneg, pos, neg)
    }

    fn div_try(
        &mut self,
        aa: Handle<Expression>,
        ab: Handle<Expression>,
        q: Handle<Expression>,
    ) -> Handle<Expression> {
        let r = self.remainder(aa, q, ab);
        let two = self.lit(2.0);
        let r2 = self.bin(Bo::Multiply, two, r);
        let up = self.step(q, true);
        let gap_up = self.bin(Bo::Subtract, up, q);
        let lim_up = self.bin(Bo::Multiply, ab, gap_up);
        let near_up = self.bin(Bo::Less, r2, lim_up);
        let down = self.step(q, false);
        let gap_down = self.bin(Bo::Subtract, q, down);
        let lim_down = self.bin(Bo::Multiply, ab, gap_down);
        let nr2 = self.neg(r2);
        let near_down = self.bin(Bo::Less, nr2, lim_down);
        self.pick(r, q, near_up, up, near_down, down)
    }

    /// The corrected quotient of `a / b`, hardware quotient included.
    fn div_chain(&mut self, a: Handle<Expression>, b: Handle<Expression>) -> Handle<Expression> {
        let q = self.bin(Bo::Divide, a, b);
        let aa = self.math(MathFunction::Abs, a);
        let ab = self.math(MathFunction::Abs, b);
        let aq = self.math(MathFunction::Abs, q);
        let ra = self.in_range(aa);
        let rb = self.in_range(ab);
        let rq = self.in_range(aq);
        let rab = self.bin(Bo::LogicalAnd, ra, rb);
        let ok = self.bin(Bo::LogicalAnd, rab, rq);
        let mut c = aq;
        for _ in 0..TRIES {
            c = self.div_try(aa, ab, c);
        }
        let zero = self.lit(0.0);
        let negative = self.bin(Bo::Less, q, zero);
        let nc = self.neg(c);
        let signed = self.select(negative, nc, c);
        self.select(ok, signed, q)
    }

    fn sqrt_try(&mut self, x: Handle<Expression>, s: Handle<Expression>) -> Handle<Expression> {
        let r = self.remainder(x, s, s);
        let up = self.step(s, true);
        let gap_up = self.bin(Bo::Subtract, up, s);
        let lim_up = self.bin(Bo::Multiply, s, gap_up);
        let near_up = self.bin(Bo::LessEqual, r, lim_up);
        let down = self.step(s, false);
        let gap_down = self.bin(Bo::Subtract, s, down);
        let lim_down = self.bin(Bo::Multiply, s, gap_down);
        let nr = self.neg(r);
        let near_down = self.bin(Bo::Less, nr, lim_down);
        self.pick(r, s, near_up, up, near_down, down)
    }

    /// The corrected root of `x`, hardware root included.
    fn sqrt_chain(&mut self, x: Handle<Expression>) -> Handle<Expression> {
        let s = self.math(MathFunction::Sqrt, x);
        let ok = self.in_range(x);
        let mut c = s;
        for _ in 0..TRIES {
            c = self.sqrt_try(x, c);
        }
        self.select(ok, c, s)
    }

    fn finish(mut self, value: Handle<Expression>) -> Function {
        self.flush();
        self.f
            .body
            .push(Statement::Return { value: Some(value) }, Span::UNDEFINED);
        self.f
    }
}

fn build_helper(form: Form, f32_ty: Handle<Type>) -> Function {
    match form {
        Form::Div => {
            let mut b = Builder::new(DIV_HELPER, &["a", "b"], f32_ty);
            let a = b.arg(0);
            let d = b.arg(1);
            let q = b.div_chain(a, d);
            b.finish(q)
        }
        Form::Sqrt => {
            let mut b = Builder::new(SQRT_HELPER, &["x"], f32_ty);
            let x = b.arg(0);
            let s = b.sqrt_chain(x);
            b.finish(s)
        }
        Form::InverseSqrt => {
            let mut b = Builder::new(INVERSE_SQRT_HELPER, &["x"], f32_ty);
            let x = b.arg(0);
            let one = b.lit(1.0);
            let s = b.sqrt_chain(x);
            let q = b.div_chain(one, s);
            b.finish(q)
        }
    }
}

fn validate(module: &Module) -> Result<ModuleInfo, String> {
    Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(module)
        .map_err(|e| format!("naga validate: {}", e.emit_to_string("")))
}

/// A replaced expression: its helper form and the helper's arguments.
type Plan = HashMap<Handle<Expression>, (Form, Vec<Handle<Expression>>)>;

/// The scalar `f32` divisions and roots of `f`, by handle.
fn plan_function(types: &UniqueArena<Type>, f: &Function, info: &FunctionInfo) -> Plan {
    let mut plan = Plan::new();
    for (h, e) in f.expressions.iter() {
        let scalar_f32 = matches!(
            *info[h].ty.inner_with(types),
            TypeInner::Scalar(Scalar {
                kind: ScalarKind::Float,
                width: 4
            })
        );
        if !scalar_f32 {
            continue;
        }
        match *e {
            Expression::Binary {
                op: Bo::Divide,
                left,
                right,
            } => {
                plan.insert(h, (Form::Div, vec![left, right]));
            }
            Expression::Math {
                fun: MathFunction::Sqrt,
                arg,
                ..
            } => {
                plan.insert(h, (Form::Sqrt, vec![arg]));
            }
            Expression::Math {
                fun: MathFunction::InverseSqrt,
                arg,
                ..
            } => {
                plan.insert(h, (Form::InverseSqrt, vec![arg]));
            }
            _ => {}
        }
    }
    plan
}

fn remap_block(block: &mut Block, map: &HashMap<Handle<Function>, Handle<Function>>) {
    for s in block.iter_mut() {
        match *s {
            Statement::Call {
                ref mut function, ..
            } => {
                if let Some(n) = map.get(&*function) {
                    *function = *n;
                }
            }
            Statement::Block(ref mut b) => remap_block(b, map),
            Statement::If {
                ref mut accept,
                ref mut reject,
                ..
            } => {
                remap_block(accept, map);
                remap_block(reject, map);
            }
            Statement::Switch { ref mut cases, .. } => {
                for c in cases.iter_mut() {
                    remap_block(&mut c.body, map);
                }
            }
            Statement::Loop {
                ref mut body,
                ref mut continuing,
                ..
            } => {
                remap_block(body, map);
                remap_block(continuing, map);
            }
            _ => {}
        }
    }
}

fn remap_calls(f: &mut Function, map: &HashMap<Handle<Function>, Handle<Function>>) {
    for (_, e) in f.expressions.iter_mut() {
        if let Expression::CallResult(ref mut g) = *e {
            if let Some(n) = map.get(&*g) {
                *g = *n;
            }
        }
    }
    remap_block(&mut f.body, map);
}

/// Splits each `Emit` at a planned handle and puts the helper call there.
/// The call defines the handle, so every later use still sees one value.
fn rewrite_block(
    block: &mut Block,
    expressions: &Arena<Expression>,
    plan: &Plan,
    helpers: &HashMap<Form, Handle<Function>>,
    done: &mut Vec<(Handle<Expression>, Form)>,
) {
    let old = std::mem::take(block);
    let mut out = Block::with_capacity(old.len());
    for (stmt, span) in old.span_into_iter() {
        match stmt {
            Statement::Emit(range) => {
                let whole = range.index_range();
                let mut start = whole.start;
                for h in range.clone() {
                    let Some((form, args)) = plan.get(&h) else {
                        continue;
                    };
                    let at = h.index() as u32;
                    if start < at {
                        let part = Range::from_index_range(start..at, expressions);
                        out.push(Statement::Emit(part), span);
                    }
                    out.push(
                        Statement::Call {
                            function: helpers[form],
                            arguments: args.clone(),
                            result: Some(h),
                        },
                        span,
                    );
                    done.push((h, *form));
                    start = at + 1;
                }
                if start < whole.end {
                    let part = Range::from_index_range(start..whole.end, expressions);
                    out.push(Statement::Emit(part), span);
                }
            }
            Statement::Block(mut b) => {
                rewrite_block(&mut b, expressions, plan, helpers, done);
                out.push(Statement::Block(b), span);
            }
            Statement::If {
                condition,
                mut accept,
                mut reject,
            } => {
                rewrite_block(&mut accept, expressions, plan, helpers, done);
                rewrite_block(&mut reject, expressions, plan, helpers, done);
                out.push(
                    Statement::If {
                        condition,
                        accept,
                        reject,
                    },
                    span,
                );
            }
            Statement::Switch {
                selector,
                mut cases,
            } => {
                for c in cases.iter_mut() {
                    rewrite_block(&mut c.body, expressions, plan, helpers, done);
                }
                out.push(Statement::Switch { selector, cases }, span);
            }
            Statement::Loop {
                mut body,
                mut continuing,
                break_if,
            } => {
                rewrite_block(&mut body, expressions, plan, helpers, done);
                rewrite_block(&mut continuing, expressions, plan, helpers, done);
                out.push(
                    Statement::Loop {
                        body,
                        continuing,
                        break_if,
                    },
                    span,
                );
            }
            other => out.push(other, span),
        }
    }
    *block = out;
}

fn apply_plan(
    f: &mut Function,
    plan: &Plan,
    helpers: &HashMap<Form, Handle<Function>>,
    stats: &mut PreciseStats,
) {
    if plan.is_empty() {
        return;
    }
    let mut done = Vec::new();
    {
        let Function {
            ref mut body,
            ref expressions,
            ..
        } = *f;
        rewrite_block(body, expressions, plan, helpers, &mut done);
    }
    // Only an expression that an `Emit` covered is replaced: an expression
    // nothing emits is never evaluated, and a call result needs its call.
    for (h, form) in done {
        f.expressions[h] = Expression::CallResult(helpers[&form]);
        match form {
            Form::Div => stats.divisions += 1,
            Form::Sqrt => stats.roots += 1,
            Form::InverseSqrt => stats.inverse_roots += 1,
        }
    }
}

/// Lowers every scalar `f32` division, `sqrt` and `inverseSqrt` of `module`
/// to a correcting helper. The helpers go first in the function arena, so a
/// function that calls one comes after it, as Naga requires.
pub fn lower_module(module: &mut Module) -> Result<PreciseStats, String> {
    let info = validate(module)?;
    let fn_plans: Vec<(Handle<Function>, Plan)> = module
        .functions
        .iter()
        .map(|(h, f)| (h, plan_function(&module.types, f, &info[h])))
        .collect();
    let ep_plans: Vec<Plan> = module
        .entry_points
        .iter()
        .enumerate()
        .map(|(i, ep)| plan_function(&module.types, &ep.function, info.get_entry_point(i)))
        .collect();
    let mut forms: Vec<Form> = Vec::new();
    for plan in fn_plans.iter().map(|(_, p)| p).chain(ep_plans.iter()) {
        for (form, _) in plan.values() {
            if !forms.contains(form) {
                forms.push(*form);
            }
        }
    }
    let mut stats = PreciseStats::default();
    if forms.is_empty() {
        return Ok(stats);
    }
    forms.sort_by_key(|f| match f {
        Form::Div => 0,
        Form::Sqrt => 1,
        Form::InverseSqrt => 2,
    });

    let f32_ty = module.types.insert(
        Type {
            name: None,
            inner: TypeInner::Scalar(Scalar::F32),
        },
        Span::UNDEFINED,
    );
    let mut old = std::mem::take(&mut module.functions);
    let mut functions = Arena::new();
    let mut helpers = HashMap::new();
    for form in &forms {
        let h = functions.append(build_helper(*form, f32_ty), Span::UNDEFINED);
        helpers.insert(*form, h);
    }
    let mut map = HashMap::new();
    for (h, f, span) in old.drain() {
        map.insert(h, functions.append(f, span));
    }
    module.functions = functions;
    // Doc comments are keyed by the old handles; SPIR-V input has none.
    module.doc_comments = None;
    for (_, f) in module.functions.iter_mut() {
        remap_calls(f, &map);
    }
    for ep in module.entry_points.iter_mut() {
        remap_calls(&mut ep.function, &map);
    }
    for (old_h, plan) in &fn_plans {
        let f = &mut module.functions[map[old_h]];
        apply_plan(f, plan, &helpers, &mut stats);
    }
    for (ep, plan) in module.entry_points.iter_mut().zip(ep_plans.iter()) {
        apply_plan(&mut ep.function, plan, &helpers, &mut stats);
    }
    Ok(stats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_rounds_a_drifted_quotient_to_the_exact_one() {
        let (a, b) = (1.0f32, 3.0f32);
        let exact = a / b;
        for k in -3..=3 {
            let hw = drift_f32(exact, k);
            assert_eq!(
                correct_div_f32(a, b, hw).to_bits(),
                exact.to_bits(),
                "k={k}"
            );
        }
    }

    #[test]
    fn ulp_distance_counts_through_zero() {
        assert_eq!(ulp_diff_f32(1.0, 1.0), 0);
        assert_eq!(ulp_diff_f32(1.0, drift_f32(1.0, 3)), 3);
        assert_eq!(ulp_diff_f32(f32::from_bits(1), -f32::from_bits(1)), 2);
    }

    #[test]
    fn pragma_turns_precise_math_on() {
        assert!(wants_precise("fn f() {}\n// shokado: precise_math\n"));
        assert!(!wants_precise("fn f() {}\n"));
    }
}
