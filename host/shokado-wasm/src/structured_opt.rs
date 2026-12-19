//! One-shot loop unwrapping with early-return folding, on the Naga module.
//!
//! `skd_opt` inlines a callee with more than one `return` as
//! `loop { B; return v -> break }` and a phi of the break values. Its fold
//! pass splices a loop that runs once only when the body has no break, or
//! one break at its end. A body with an early-return guard
//! (`if c { ...; break } ...; break`) has two break edges, so it stays a
//! loop. Every backend then emits a back edge, a branch and a
//! reconvergence point for code that runs once.
//!
//! This pass finds such a loop in the Naga module and writes it as
//! structured code: each `if c { A; break }` guard takes the statements
//! after it as its `else` arm, and the loop goes away.
//!
//! ```text
//! loop { S1; if c { A; break; } S2; break; }   =>   S1; if c { A; } else { S2; }
//! ```
//!
//! It runs only on a loop that can run once and no more: an empty
//! `continuing` block, no `break if`, no `continue` for this loop, and a
//! body that ends in `break`, `return` or `kill`. Each other `break` for
//! this loop must end an arm of a top-level `if`. Any other shape is left
//! as it is. A `break` inside a `switch` belongs to the switch, and a nested
//! loop keeps its own breaks.
//!
//! The other passes of Makepad's `shader_ir_opt.rs` are already in
//! `skd_opt`: decided ifs and single-break loops are spliced by `fold`,
//! single-write temps and local copies by `mem2reg`, `cse` and `fold`,
//! algebra under each block's fast-math flags by `algebra`, and dead locals
//! and statements by `dce`. See docs/features/288-shokado-precise-math-opt.memex.
//!
//! Adapted from Makepad `platform/shader/src/shader_ir_opt.rs`
//! (Copyright (c) 2023 Makepad B.V., MIT License). See
//! host/web/lessons/credits.memex.
// r[impl shokado.opt.one-shot]

use naga::{Block, Function, Module, Span, Statement};

/// Counts of what [`unwrap_module`] changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StructuredStats {
    /// Loops that ran once and are now plain statements.
    pub loops_unwrapped: usize,
    /// Early-return guards that now hold the statements after them as `else`.
    pub guards_folded: usize,
}

/// `(break, continue)`: whether `stmts` leave the enclosing loop that way.
/// It does not look into a nested loop. In a `switch`, a `break` leaves the
/// switch, but a `continue` still goes to the loop.
fn escapes(stmts: &[Statement]) -> (bool, bool) {
    let mut brk = false;
    let mut cont = false;
    for s in stmts {
        match *s {
            Statement::Break => brk = true,
            Statement::Continue => cont = true,
            Statement::Block(ref b) => {
                let (b1, c1) = escapes(b);
                brk |= b1;
                cont |= c1;
            }
            Statement::If {
                ref accept,
                ref reject,
                ..
            } => {
                let (ba, ca) = escapes(accept);
                let (bb, cb) = escapes(reject);
                brk |= ba | bb;
                cont |= ca | cb;
            }
            Statement::Switch { ref cases, .. } => {
                for c in cases {
                    cont |= escapes(&c.body).1;
                }
            }
            _ => {}
        }
    }
    (brk, cont)
}

fn has_break(s: &Statement) -> bool {
    escapes(std::slice::from_ref(s)).0
}

fn ends_break(b: &Block) -> bool {
    matches!(b.last(), Some(Statement::Break))
}

/// `b` without its last statement when `trim` is set.
fn trimmed(b: &Block, trim: bool) -> &[Statement] {
    if trim {
        &b[..b.len() - 1]
    } else {
        &b[..]
    }
}

/// True when a loop body runs at most once and every break folds away.
// r[impl shokado.opt.one-shot.shape]
pub fn can_unwrap(body: &[Statement]) -> bool {
    if escapes(body).1 {
        return false;
    }
    let Some((last, prefix)) = body.split_last() else {
        return false;
    };
    match *last {
        Statement::Break => prefix.iter().all(|s| {
            if !has_break(s) {
                return true;
            }
            let Statement::If {
                ref accept,
                ref reject,
                ..
            } = *s
            else {
                return false;
            };
            let ta = ends_break(accept);
            let tr = ends_break(reject);
            (ta || tr) && !escapes(trimmed(accept, ta)).0 && !escapes(trimmed(reject, tr)).0
        }),
        Statement::Return { .. } | Statement::Kill => !escapes(prefix).0,
        _ => false,
    }
}

fn drop_last(b: &mut Block) {
    let n = b.len();
    b.cull(n - 1..);
}

/// The statements of a body that [`can_unwrap`] accepted, with no loop.
fn unwrap_body(body: Block, stats: &mut StructuredStats) -> Block {
    let mut stmts: Vec<(Statement, Span)> = body.span_into_iter().collect();
    if matches!(stmts.last(), Some((Statement::Break, _))) {
        stmts.pop();
    }
    // Walk back from the end. `tail` holds, in reverse, the statements that
    // run after the guard being looked at when its arm does not break.
    let mut tail: Vec<(Statement, Span)> = Vec::new();
    for (s, span) in stmts.into_iter().rev() {
        if !has_break(&s) {
            tail.push((s, span));
            continue;
        }
        let (condition, mut accept, mut reject) = match s {
            Statement::If {
                condition,
                accept,
                reject,
            } => (condition, accept, reject),
            // can_unwrap allows only an `if` to hold a break.
            other => {
                tail.push((other, span));
                continue;
            }
        };
        let ta = ends_break(&accept);
        let tr = ends_break(&reject);
        if ta {
            drop_last(&mut accept);
        }
        if tr {
            drop_last(&mut reject);
        }
        tail.reverse();
        match (ta, tr) {
            (true, false) => {
                for (t, sp) in tail.drain(..) {
                    reject.push(t, sp);
                }
            }
            (false, true) => {
                for (t, sp) in tail.drain(..) {
                    accept.push(t, sp);
                }
            }
            // Both arms leave the loop: nothing after the guard can run.
            _ => tail.clear(),
        }
        stats.guards_folded += 1;
        tail.push((
            Statement::If {
                condition,
                accept,
                reject,
            },
            span,
        ));
    }
    tail.reverse();
    let mut out = Block::with_capacity(tail.len());
    for (s, span) in tail {
        out.push(s, span);
    }
    out
}

/// Unwraps the one-shot loops of `block`, innermost first.
fn simplify_block(block: &mut Block, stats: &mut StructuredStats) {
    let old = std::mem::take(block);
    let mut out = Block::with_capacity(old.len());
    for (stmt, span) in old.span_into_iter() {
        match stmt {
            Statement::Block(mut b) => {
                simplify_block(&mut b, stats);
                out.push(Statement::Block(b), span);
            }
            Statement::If {
                condition,
                mut accept,
                mut reject,
            } => {
                simplify_block(&mut accept, stats);
                simplify_block(&mut reject, stats);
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
                    simplify_block(&mut c.body, stats);
                }
                out.push(Statement::Switch { selector, cases }, span);
            }
            Statement::Loop {
                mut body,
                mut continuing,
                break_if,
            } => {
                simplify_block(&mut body, stats);
                simplify_block(&mut continuing, stats);
                if continuing.is_empty() && break_if.is_none() && can_unwrap(&body) {
                    stats.loops_unwrapped += 1;
                    let flat = unwrap_body(body, stats);
                    for (s, sp) in flat.span_into_iter() {
                        out.push(s, sp);
                    }
                } else {
                    out.push(
                        Statement::Loop {
                            body,
                            continuing,
                            break_if,
                        },
                        span,
                    );
                }
            }
            other => out.push(other, span),
        }
    }
    *block = out;
}

/// Unwraps one-shot loops in one function.
pub fn unwrap_function(f: &mut Function) -> StructuredStats {
    let mut stats = StructuredStats::default();
    simplify_block(&mut f.body, &mut stats);
    stats
}

/// Unwraps one-shot loops in every function and entry point of `module`.
// r[impl shokado.opt.one-shot.module]
pub fn unwrap_module(module: &mut Module) -> StructuredStats {
    let mut stats = StructuredStats::default();
    for (_, f) in module.functions.iter_mut() {
        simplify_block(&mut f.body, &mut stats);
    }
    for ep in module.entry_points.iter_mut() {
        simplify_block(&mut ep.function.body, &mut stats);
    }
    stats
}
