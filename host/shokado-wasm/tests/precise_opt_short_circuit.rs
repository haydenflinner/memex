//! Item 243: `precise_math`, one-shot loop unwrapping and strict `&&`/`||`.
//!
//!     cargo test --locked -p literate-shokado-wasm --test precise_opt_short_circuit
//!
//! The precise tests compare the correcting arithmetic with the exact `f32`
//! result for hardware results that drift up to 3 ulp, and the checked VM
//! (`skd_vm`) with Rust's own `f32` division and root bit for bit. The
//! short-circuit tests run a guarded division in the VM, which faulted when
//! `&&` was eager. The loop tests build a Naga function by hand.
//!
//! Adapted from Makepad `platform/shader` (Copyright (c) 2023 Makepad B.V.,
//! MIT License). See host/web/lessons/credits.memex.

use literate_shokado_wasm::precise::{
    correct_div_f32, correct_sqrt_f32, drift_f32, ulp_diff_f32, DIV_HELPER, HI, LO, SQRT_HELPER,
};
use literate_shokado_wasm::short_circuit::eager_guards;
use literate_shokado_wasm::structured_opt::{can_unwrap, unwrap_module};
use literate_shokado_wasm::{
    compile_bento, compile_bento_naga, compile_bento_with, eval_bento_vm, CompileOptions,
};
use naga::{
    Block, Expression, Function, FunctionArgument, FunctionResult, Literal, LocalVariable, Module,
    Range, Scalar, Span, Statement, Type, TypeInner,
};

/// A small linear congruential generator, so each run sees the same floats.
fn next_seed(seed: u64) -> u64 {
    (seed.wrapping_mul(6364136223846793005)).wrapping_add(1442695040888963407)
}

/// A positive normal float with an exponent in `lo_e..lo_e + span`.
fn sample(seed: u64, lo_e: i32, span: i32) -> f32 {
    let e = lo_e + ((seed >> 33) % span as u64) as i32;
    let m = ((seed >> 7) & 0x7f_ffff) as u32;
    f32::from_bits((((e + 127) as u32) << 23) | m)
}

fn in_range(v: f32) -> bool {
    v.abs() > LO && v.abs() < HI
}

// r[verify shokado.precise.div]
#[test]
fn precise_div_rounds_every_drift_up_to_three_ulp() {
    let mut seed = 7;
    let mut checked = 0;
    for _ in 0..4000 {
        seed = next_seed(seed);
        let a = sample(seed, -40, 80);
        seed = next_seed(seed);
        let b = sample(seed, -40, 80);
        let sign = if seed & 1 == 0 { 1.0 } else { -1.0 };
        let (a, exact) = (a * sign, (a * sign) / b);
        if !in_range(exact) {
            continue;
        }
        for k in -3..=3 {
            let hw = drift_f32(exact, k);
            let got = correct_div_f32(a, b, hw);
            assert_eq!(got.to_bits(), exact.to_bits(), "a={a:e} b={b:e} k={k}");
            checked += 1;
        }
    }
    assert!(checked > 10_000, "checked {checked}");
}

// r[verify shokado.precise.sqrt]
#[test]
fn precise_sqrt_rounds_every_drift_up_to_three_ulp() {
    let mut seed = 11;
    for _ in 0..4000 {
        seed = next_seed(seed);
        let x = sample(seed, -59, 118);
        let exact = x.sqrt();
        for k in -3..=3 {
            let got = correct_sqrt_f32(x, drift_f32(exact, k));
            assert_eq!(got.to_bits(), exact.to_bits(), "x={x:e} k={k}");
        }
    }
}

#[test]
fn precise_handles_powers_of_two_and_neighbours() {
    // Exact quotients and roots, and operands one ulp off a power of two:
    // the gap below a power of two is half the gap above it.
    let cases = [
        (1.0f32, 4.0f32),
        (8.0, 0.5),
        (drift_f32(1.0, 1), drift_f32(1.0, -1)),
        (drift_f32(2.0, -1), 2.0),
        (3.0, drift_f32(1.0, -1)),
        (1.0, 3.0),
        (2.0, 3.0),
        (1.0e15, 3.0e-3),
    ];
    for (a, b) in cases {
        let exact = a / b;
        for k in -3..=3 {
            assert_eq!(
                correct_div_f32(a, b, drift_f32(exact, k)).to_bits(),
                exact.to_bits(),
                "{a:e}/{b:e} k={k}"
            );
        }
    }
    for x in [
        4.0f32,
        0.25,
        2.0,
        drift_f32(4.0, -1),
        drift_f32(4.0, 1),
        1.0e-18,
    ] {
        let exact = x.sqrt();
        for k in -3..=3 {
            assert_eq!(
                correct_sqrt_f32(x, drift_f32(exact, k)).to_bits(),
                exact.to_bits(),
                "sqrt {x:e} k={k}"
            );
        }
    }
}

// r[verify shokado.precise.range]
#[test]
fn precise_keeps_the_hardware_result_outside_its_range() {
    let subnormal = f32::from_bits(5);
    let tiny = 2.0f32.powi(-61);
    let huge = 2.0f32.powi(61);
    let drifted = drift_f32(1.0 / 3.0, 2);
    for (a, b) in [
        (0.0f32, 3.0f32),
        (1.0, 0.0),
        (f32::INFINITY, 3.0),
        (f32::NAN, 3.0),
        (subnormal, 3.0),
        (tiny, 3.0),
        (huge, 3.0),
        (1.0, huge),
    ] {
        let hw = drift_f32(a / b, 1);
        let got = correct_div_f32(a, b, hw);
        assert!(
            got.to_bits() == hw.to_bits() || (got.is_nan() && hw.is_nan()),
            "{a:e}/{b:e}"
        );
    }
    // In range, the same drift is corrected.
    assert_eq!(
        correct_div_f32(1.0, 3.0, drifted).to_bits(),
        (1.0f32 / 3.0).to_bits()
    );
    for x in [0.0f32, -4.0, subnormal, tiny, huge, f32::INFINITY] {
        let hw = drift_f32(x.sqrt(), 1);
        let got = correct_sqrt_f32(x, hw);
        assert!(
            got.to_bits() == hw.to_bits() || (got.is_nan() && hw.is_nan()),
            "sqrt {x:e}"
        );
    }
    assert_eq!(ulp_diff_f32(drifted, 1.0 / 3.0), 2);
}

const VM_BITS: &str = r#"
import std;
using module std;

fn div_bits(a: u32, b: u32) -> u32 {
    return float_bits_to_uint(uint_bits_to_float(a) / uint_bits_to_float(b));
}

fn sqrt_bits(x: u32) -> u32 {
    return float_bits_to_uint(sqrt(uint_bits_to_float(x)));
}
"#;

fn vm_u32(func: &str, args: &[u32]) -> u32 {
    let json = serde_json::to_string(args).unwrap();
    let r = eval_bento_vm(VM_BITS, func, &json);
    assert!(r.ok, "{func}{args:?}: {:?}", r.diagnostics);
    r.value.and_then(|v| v.as_u64()).expect("u32 result") as u32
}

// r[verify shokado.precise.vm-parity]
#[test]
fn skd_vm_divides_and_roots_bit_for_bit_like_ieee() {
    let specials = [
        0x0000_0001u32, // smallest subnormal
        0x007f_ffff,    // largest subnormal
        0x0080_0000,    // smallest normal
        0x3f80_0000,    // 1
        0x3f80_0001,    // 1 + ulp
        0x3f7f_ffff,    // 1 - ulp
        0x4040_0000,    // 3
        0x4b80_0000,    // 2^24
        0x7f7f_ffff,    // largest finite
        0x0000_0000,    // 0
        0x7f80_0000,    // inf
    ];
    for &a in &specials {
        for &b in &specials {
            let want = f32::from_bits(a) / f32::from_bits(b);
            let got = f32::from_bits(vm_u32("div_bits", &[a, b]));
            assert!(
                got.to_bits() == want.to_bits() || (got.is_nan() && want.is_nan()),
                "div {a:#x}/{b:#x}: vm {:#x} ieee {:#x}",
                got.to_bits(),
                want.to_bits()
            );
        }
        let want = f32::from_bits(a).sqrt();
        let got = f32::from_bits(vm_u32("sqrt_bits", &[a]));
        assert_eq!(got.to_bits(), want.to_bits(), "sqrt {a:#x}");
    }
    let mut seed = 3;
    for _ in 0..200 {
        seed = next_seed(seed);
        let a = sample(seed, -60, 120);
        seed = next_seed(seed);
        let b = sample(seed, -60, 120);
        let got = vm_u32("div_bits", &[a.to_bits(), b.to_bits()]);
        assert_eq!(got, (a / b).to_bits(), "div {a:e}/{b:e}");
        assert_eq!(
            vm_u32("sqrt_bits", &[a.to_bits()]),
            a.sqrt().to_bits(),
            "sqrt {a:e}"
        );
    }
}

const PAINT: &str = r#"
import std;
using module std;

[[layout(.Std140)]]
struct Uniforms {
    resolution: f32x2,
    time: f32,
    glow: f32,
}

struct Covered {
    [[position]] position: f32x4,
}

[[stage(.Vertex)]]
fn vs() -> Covered with (vert: std::Vertex) {
    let uv = i32x2 { (vert.index << 1) & 2, vert.index & 2 } as f32x2;
    return { f32x4 { uv * 2.0 - 1.0, 0.0, 1.0 } };
}

struct Paint {
    [[constant(0)]] u: Uniforms,
}

struct Painted {
    [[color(0)]] color: f32x4,
}

[[stage(.Fragment)]]
fn fs(p: Paint) -> Painted with (frag: std::Fragment) {
    let x = frag.coord.x / p.u.resolution.x;
    let r = sqrt(p.u.glow + x);
    return { f32x4 { x, r, p.u.time / p.u.glow, 1.0 } };
}
"#;

fn fragment(res: &literate_shokado_wasm::CompileResult) -> (String, String) {
    assert!(res.ok, "{:?}", res.diagnostics);
    let fs = res
        .entries
        .iter()
        .find(|e| e.name == "fs")
        .expect("fs entry");
    let glsl = fs.glsl.clone().unwrap_or_default();
    assert!(fs.glsl_error.is_none(), "glsl: {:?}", fs.glsl_error);
    (fs.wgsl.clone(), glsl)
}

// r[verify shokado.precise.opt-in]
// r[verify shokado.precise.lower]
#[test]
fn precise_math_is_opt_in_and_reaches_wgsl_and_glsl() {
    let (fast_wgsl, fast_glsl) = fragment(&compile_bento(PAINT, "paint.bento"));
    assert!(!fast_wgsl.contains("skd_precise"), "{fast_wgsl}");
    assert!(!fast_glsl.contains("skd_precise"));

    let precise = CompileOptions { precise_math: true };
    let (wgsl, glsl) = fragment(&compile_bento_with(PAINT, "paint.bento", precise));
    assert!(wgsl.contains(SQRT_HELPER), "{wgsl}");
    assert!(glsl.contains(SQRT_HELPER), "{glsl}");
    // skd_opt may rewrite a division under fast math; a division that
    // reaches Naga goes through the helper.
    if fast_wgsl.contains(" / ") {
        assert!(wgsl.contains(DIV_HELPER), "{wgsl}");
    }

    // The pragma line asks for the same lowering.
    let with_pragma = format!("// shokado: precise_math\n{PAINT}");
    let (pragma_wgsl, _) = fragment(&compile_bento(&with_pragma, "paint.bento"));
    assert!(pragma_wgsl.contains(SQRT_HELPER), "{pragma_wgsl}");
}

const GUARDS: &str = r#"
fn guarded_and(x: i32, y: i32) -> b32 {
    return y != 0 && x / y > 1;
}

fn guarded_or(x: i32, y: i32) -> b32 {
    return y == 0 || x / y > 1;
}

fn eager(x: i32, y: i32) -> b32 {
    let q = x / y > 1;
    return y != 0 && q;
}
"#;

fn vm_bool(func: &str, args: &str) -> Result<bool, String> {
    let r = eval_bento_vm(GUARDS, func, args);
    if !r.ok {
        return Err(format!("{:?}", r.diagnostics));
    }
    Ok(r.value.and_then(|v| v.as_bool()).expect("bool result"))
}

// r[verify shokado.opt.short-circuit]
#[test]
fn short_circuit_never_runs_a_guarded_division() {
    assert_eq!(vm_bool("guarded_and", "[10, 0]"), Ok(false));
    assert_eq!(vm_bool("guarded_and", "[10, 2]"), Ok(true));
    assert_eq!(vm_bool("guarded_and", "[1, 1]"), Ok(false));
    assert_eq!(vm_bool("guarded_or", "[10, 0]"), Ok(true));
    assert_eq!(vm_bool("guarded_or", "[10, 2]"), Ok(true));
    assert_eq!(vm_bool("guarded_or", "[1, 1]"), Ok(false));
    // The division before the `&&` still runs, and the checked VM faults.
    assert!(vm_bool("eager", "[10, 0]").is_err());
}

const GUARDED_LOAD: &str = r#"
import std;

struct Data {
    [[storage(0)]] values: [array; _]f32,
    [[storage(1)]] index: [array; _]u32,
    [[constant(0)]] n: u32,
}

[[stage(.Compute), workgroup_size(64)]]
fn guard(cs: Data) with (t: std::Dispatch) {
    let i = t.thread.id.x;
    let j = cs.index[i];
    if j < cs.n && cs.values[j] > 0.0 {
        cs.values[i] = 1.0;
    }
}
"#;

// r[verify shokado.opt.short-circuit.check]
#[test]
fn short_circuit_keeps_a_guarded_load_out_of_eager_code() {
    let modules = compile_bento_naga(GUARDED_LOAD, "guard.bento", CompileOptions::default())
        .expect("compiles");
    assert_eq!(modules.len(), 1);
    for (entry, module) in &modules {
        let found = eager_guards(module).expect("valid module");
        assert!(found.is_empty(), "{entry}: {found:?}");
    }
}

const EARLY_RETURN: &str = r#"
import std;

fn shade(x: f32) -> f32 {
    if x < 0.0 {
        return 0.0;
    }
    let y = x * 2.0 + 1.0;
    return y * y;
}

struct Data {
    [[storage(0)]] values: [array; _]f32,
}

[[stage(.Compute), workgroup_size(64)]]
fn run(cs: Data) with (t: std::Dispatch) {
    let i = t.thread.id.x;
    cs.values[i] = shade(cs.values[i]);
}
"#;

// r[verify shokado.opt.one-shot.module]
// r[verify shokado.opt.pipeline]
#[test]
fn early_return_callee_reaches_wgsl_with_no_loop() {
    let res = compile_bento(EARLY_RETURN, "early.bento");
    assert!(res.ok, "{:?}", res.diagnostics);
    let wgsl = &res.entries[0].wgsl;
    assert!(!wgsl.contains("loop {"), "{wgsl}");
}

/// `fn pick(c) { loop { if c { t = 1; break; } t = 2; break; } return t; }`
fn one_shot_module() -> Module {
    let mut m = Module::default();
    let f32_ty = m.types.insert(
        Type {
            name: None,
            inner: TypeInner::Scalar(Scalar::F32),
        },
        Span::UNDEFINED,
    );
    let bool_ty = m.types.insert(
        Type {
            name: None,
            inner: TypeInner::Scalar(Scalar::BOOL),
        },
        Span::UNDEFINED,
    );
    let mut f = Function {
        name: Some("pick".into()),
        arguments: vec![FunctionArgument {
            name: Some("c".into()),
            ty: bool_ty,
            binding: None,
        }],
        result: Some(FunctionResult {
            ty: f32_ty,
            binding: None,
        }),
        ..Default::default()
    };
    let t = f.local_variables.append(
        LocalVariable {
            name: Some("t".into()),
            ty: f32_ty,
            init: None,
        },
        Span::UNDEFINED,
    );
    let c = f
        .expressions
        .append(Expression::FunctionArgument(0), Span::UNDEFINED);
    let tp = f
        .expressions
        .append(Expression::LocalVariable(t), Span::UNDEFINED);
    let one = f
        .expressions
        .append(Expression::Literal(Literal::F32(1.0)), Span::UNDEFINED);
    let two = f
        .expressions
        .append(Expression::Literal(Literal::F32(2.0)), Span::UNDEFINED);
    let load = f
        .expressions
        .append(Expression::Load { pointer: tp }, Span::UNDEFINED);
    let mut guard = Block::new();
    guard.push(
        Statement::Store {
            pointer: tp,
            value: one,
        },
        Span::UNDEFINED,
    );
    guard.push(Statement::Break, Span::UNDEFINED);
    let mut body = Block::new();
    body.push(
        Statement::If {
            condition: c,
            accept: guard,
            reject: Block::new(),
        },
        Span::UNDEFINED,
    );
    body.push(
        Statement::Store {
            pointer: tp,
            value: two,
        },
        Span::UNDEFINED,
    );
    body.push(Statement::Break, Span::UNDEFINED);
    f.body.push(
        Statement::Loop {
            body,
            continuing: Block::new(),
            break_if: None,
        },
        Span::UNDEFINED,
    );
    f.body.push(
        Statement::Emit(Range::new_from_bounds(load, load)),
        Span::UNDEFINED,
    );
    f.body
        .push(Statement::Return { value: Some(load) }, Span::UNDEFINED);
    m.functions.append(f, Span::UNDEFINED);
    m
}

fn validates(m: &Module) {
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(m)
    .expect("valid module");
}

// r[verify shokado.opt.one-shot]
#[test]
fn one_shot_loop_becomes_if_else() {
    let mut m = one_shot_module();
    validates(&m);
    let stats = unwrap_module(&mut m);
    assert_eq!(stats.loops_unwrapped, 1);
    assert_eq!(stats.guards_folded, 1);
    validates(&m);
    let (_, f) = m.functions.iter().next().unwrap();
    // if c { t = 1 } else { t = 2 }; emit; return t
    assert_eq!(f.body.len(), 3, "{:?}", f.body);
    let Statement::If {
        ref accept,
        ref reject,
        ..
    } = f.body[0]
    else {
        panic!("expected if: {:?}", f.body[0]);
    };
    assert!(matches!(accept[..], [Statement::Store { .. }]));
    assert!(matches!(reject[..], [Statement::Store { .. }]));
    // A second run finds nothing left to do.
    assert_eq!(unwrap_module(&mut m).loops_unwrapped, 0);
}

// r[verify shokado.opt.one-shot.shape]
#[test]
fn a_loop_that_can_repeat_is_kept() {
    // `continue` goes round again.
    let cont = [Statement::Continue, Statement::Break];
    assert!(!can_unwrap(&cont));
    // No break at the end: the body runs again.
    let open = [Statement::Kill, Statement::Continue];
    assert!(!can_unwrap(&open));
    let empty: [Statement; 0] = [];
    assert!(!can_unwrap(&empty));
    // A break that does not end an arm of a top-level `if`.
    let mut deep = Block::new();
    deep.push(Statement::Break, Span::UNDEFINED);
    let mut nested = Block::new();
    nested.push(Statement::Block(deep), Span::UNDEFINED);
    nested.push(Statement::Kill, Span::UNDEFINED);
    let body = [Statement::Block(nested), Statement::Break];
    assert!(!can_unwrap(&body));
    // A plain one-shot body.
    assert!(can_unwrap(&[Statement::Kill]));
    assert!(can_unwrap(&[Statement::Break]));
}
