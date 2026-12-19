//! Strict `&&` and `||`: a right side that can trap never runs when the left
//! side decides the result.
//!
//! Bento built `a && b` as one `land` instruction with both sides already
//! computed. So `y != 0 && x / y > 1` divided by zero when `y` was zero, and
//! `i < n && buf[i] > 0` read past the end. The checked VM (`skd_vm`) faults
//! on both, and a GPU reads a clamped or undefined value.
//!
//! The fix is where `&&` is built. Bento's expression builder (local patch 4
//! in `vendor/shokado/README.md`) now builds a scalar `&&` or `||` as an
//! `if` whose arm computes the right side, and a phi:
//!
//! ```text
//! t = a;  if (t) { t = b; }     // a && b
//! t = a;  if (!t) { t = b; }    // a || b
//! ```
//!
//! `skd_opt`'s if-conversion turns the `if` back into a select only when the
//! arm is safe to run on every path: no load through a dynamic index, and
//! no division by a value that is not a nonzero literal. So a cheap right
//! side costs no branch, and a guarded one keeps its guard. SPIR-V carries
//! the `if` to Naga, and the WGSL and GLSL ES writers print it as an `if`.
//!
//! This module is the check on the Naga side, before WGSL and GLSL ES are
//! written: [`eager_guards`] lists each `&&` or `||` whose right side holds a
//! hazard that the left side does not also compute. An empty list means the
//! backends never run a guarded hazard eagerly.
//!
//! Adapted from Makepad `platform/shader/src/shader_ir_short_circuit.rs`
//! (Copyright (c) 2023 Makepad B.V., MIT License). See
//! host/web/lessons/credits.memex.
// r[impl shokado.opt.short-circuit]

use std::collections::HashSet;

use naga::valid::{Capabilities, FunctionInfo, ValidationFlags, Validator};
use naga::{BinaryOperator as Bo, Expression, Function, Handle, Module, ScalarKind, UniqueArena};

/// What could trap or read out of bounds if it ran eagerly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hazard {
    /// A load through an index that is not a constant.
    DynamicIndexLoad,
    /// An integer division or remainder by a value that is not a nonzero literal.
    IntegerDivision,
}

/// One `&&` or `||` whose right side runs a hazard the left side does not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EagerGuard {
    pub function: String,
    pub op: &'static str,
    pub hazard: Hazard,
}

fn children(e: &Expression, out: &mut Vec<Handle<Expression>>) {
    match *e {
        Expression::Access { base, index } => {
            out.push(base);
            out.push(index);
        }
        Expression::AccessIndex { base, .. } => out.push(base),
        Expression::Splat { value, .. } => out.push(value),
        Expression::Swizzle { vector, .. } => out.push(vector),
        Expression::Compose { ref components, .. } => out.extend(components.iter().copied()),
        Expression::Load { pointer } => out.push(pointer),
        Expression::Unary { expr, .. } => out.push(expr),
        Expression::Binary { left, right, .. } => {
            out.push(left);
            out.push(right);
        }
        Expression::Select {
            condition,
            accept,
            reject,
        } => {
            out.push(condition);
            out.push(accept);
            out.push(reject);
        }
        Expression::Derivative { expr, .. } => out.push(expr),
        Expression::Relational { argument, .. } => out.push(argument),
        Expression::Math {
            arg,
            arg1,
            arg2,
            arg3,
            ..
        } => {
            out.push(arg);
            out.extend(arg1);
            out.extend(arg2);
            out.extend(arg3);
        }
        Expression::As { expr, .. } => out.push(expr),
        Expression::ArrayLength(e) => out.push(e),
        _ => {}
    }
}

/// Every expression that `root` reads, `root` included.
fn cone(f: &Function, root: Handle<Expression>) -> HashSet<Handle<Expression>> {
    let mut seen = HashSet::new();
    let mut stack = vec![root];
    let mut next = Vec::new();
    while let Some(h) = stack.pop() {
        if !seen.insert(h) {
            continue;
        }
        next.clear();
        children(&f.expressions[h], &mut next);
        stack.extend(next.iter().copied());
    }
    seen
}

fn is_constant_index(f: &Function, h: Handle<Expression>) -> bool {
    matches!(
        f.expressions[h],
        Expression::Literal(_) | Expression::Constant(_) | Expression::ZeroValue(_)
    )
}

fn is_nonzero_literal(f: &Function, h: Handle<Expression>) -> bool {
    match f.expressions[h] {
        Expression::Literal(naga::Literal::I32(v)) => v != 0 && v != -1,
        Expression::Literal(naga::Literal::U32(v)) => v != 0,
        Expression::Literal(naga::Literal::I64(v)) => v != 0 && v != -1,
        Expression::Literal(naga::Literal::U64(v)) => v != 0,
        _ => false,
    }
}

/// A pointer chain with a dynamic `Access` index, down to its root variable.
fn has_dynamic_index(f: &Function, mut pointer: Handle<Expression>) -> bool {
    loop {
        match f.expressions[pointer] {
            Expression::Access { base, index } => {
                if !is_constant_index(f, index) {
                    return true;
                }
                pointer = base;
            }
            Expression::AccessIndex { base, .. } => pointer = base,
            _ => return false,
        }
    }
}

fn hazard_of(
    types: &UniqueArena<naga::Type>,
    f: &Function,
    info: &FunctionInfo,
    h: Handle<Expression>,
) -> Option<Hazard> {
    match f.expressions[h] {
        Expression::Load { pointer } if has_dynamic_index(f, pointer) => {
            Some(Hazard::DynamicIndexLoad)
        }
        Expression::Binary {
            op: Bo::Divide | Bo::Modulo,
            right,
            ..
        } => {
            let integer = info[h]
                .ty
                .inner_with(types)
                .scalar_kind()
                .is_some_and(|k| matches!(k, ScalarKind::Sint | ScalarKind::Uint));
            if integer && !is_nonzero_literal(f, right) {
                Some(Hazard::IntegerDivision)
            } else {
                None
            }
        }
        _ => None,
    }
}

fn scan_function(
    types: &UniqueArena<naga::Type>,
    name: &str,
    f: &Function,
    info: &FunctionInfo,
    out: &mut Vec<EagerGuard>,
) {
    for (_, e) in f.expressions.iter() {
        let (op, left, right) = match *e {
            Expression::Binary {
                op: Bo::LogicalAnd,
                left,
                right,
            } => ("&&", left, right),
            Expression::Binary {
                op: Bo::LogicalOr,
                left,
                right,
            } => ("||", left, right),
            _ => continue,
        };
        let shared = cone(f, left);
        for h in cone(f, right) {
            if shared.contains(&h) {
                continue;
            }
            if let Some(hazard) = hazard_of(types, f, info, h) {
                out.push(EagerGuard {
                    function: name.to_string(),
                    op,
                    hazard,
                });
                break;
            }
        }
    }
}

/// Each `&&` or `||` of `module` whose right side runs a hazard eagerly.
// r[impl shokado.opt.short-circuit.check]
pub fn eager_guards(module: &Module) -> Result<Vec<EagerGuard>, String> {
    let info = Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(module)
        .map_err(|e| format!("naga validate: {}", e.emit_to_string("")))?;
    let mut out = Vec::new();
    for (h, f) in module.functions.iter() {
        let name = f.name.as_deref().unwrap_or("?");
        scan_function(&module.types, name, f, &info[h], &mut out);
    }
    for (i, ep) in module.entry_points.iter().enumerate() {
        scan_function(
            &module.types,
            &ep.name,
            &ep.function,
            info.get_entry_point(i),
            &mut out,
        );
    }
    Ok(out)
}
