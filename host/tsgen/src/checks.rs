//! Checks. Each Nina `check` line becomes one `node:test` case whose
//! name is the check's own text. The Nina VM proves the fact against
//! the source, and node proves the same fact against the ejected code.
//!
//! The parser rewrites a check into an assert with temporaries, so the
//! AST no longer holds the expression as it was written. This module
//! reads the check's text again from the source and parses that alone.
//!
//! | check                | test body                      |
//! | ---                  | ---                            |
//! | `check a == b`       | `assert.deepEqual(a, b)`       |
//! | `check a != b`       | `assert.notDeepEqual(a, b)`    |
//! | `check not e`        | `assert.equal(e, false)`       |
//! | `check e`            | `assert.equal(e, true)`        |
//!
//! `assert` is `node:assert/strict`, so `deepEqual` compares structs,
//! lists and dicts by value, as Nina's `==` does. Inside a check a
//! nested `==` follows the emitter's rule: one side must be a proven
//! scalar.

use crate::{
    emit::{Gen, collect_mutated, expr_has_await, indent},
    names,
};
use parse::{EqualityOp, Expr, ExprKind, LogicalOp, Parser, TestCase, UnaryOp, lex::Lexer};
use shared::Located;

/// One `test(..)` call for one check.
pub fn case(g: &mut Gen, case: &TestCase) -> String {
    let span = case.name.span();
    let (start, end) = (span.start(), span.end());
    // Everything before the check's text becomes blanks of the same
    // byte length, and line ends stay. The text then parses alone, and
    // every place in it keeps its line and column.
    let mut alone = String::with_capacity(end);
    for c in g.src[..start].chars() {
        match c {
            '\n' => alone.push('\n'),
            c => alone.push_str(&" ".repeat(c.len_utf8())),
        }
    }
    // The compiler reads a check that opens with `{` as one expression,
    // so `check { .. } == 6` compares the block's value and
    // `check { a: 1 } == x` compares the record. `Parser::expr` ends the
    // expression after a leading `{ .. }`, and inside parentheses too. An
    // operand after an infix operator reads as the compiler's check does,
    // so the blanks before the text take `o || ` and the operand is used.
    // Every place keeps its byte offset. r[impl tsgen.check.brace-open]
    let text = &g.src[start..end];
    const LEAD: &str = "o || ";
    let opens_brace = text.starts_with('{');
    if opens_brace {
        if !alone.ends_with(&" ".repeat(LEAD.len())) {
            return g.refuse(start, "check", "a check that opens with `{` must have the word `check` and a space before it on its line");
        }
        alone.truncate(alone.len() - LEAD.len());
        alone.push_str(LEAD);
    }
    alone.push_str(text);
    let (parsed, err) = parse::keep_spreads(|| {
        let mut parser = Parser::new(Lexer::new(&alone, 0, "check".into()));
        let e = parser.expr();
        (e, parser.errors().first().map(|err| err.to_string()))
    });
    if let Some(err) = err {
        return g.refuse(start, "check", &format!("its text does not parse alone: {err}"));
    }
    let e: &Expr = if opens_brace {
        match parsed.kind() {
            ExprKind::Logical(l)
                if l.op == LogicalOp::Or
                    && l.left.as_ident().is_some_and(|i| i.lexeme == "o")
                    && l.left.span().start() == start - LEAD.len() =>
            {
                &l.right
            }
            _ => {
                return g.refuse(
                    start,
                    "check",
                    "a check that opens with `{` and joins with `and`, `or`, `??` or `absolve` reads differently alone; put the block in parentheses: `check ({ .. }) and x`",
                );
            }
        }
    } else {
        &parsed
    };

    // A `let` that a loop in the check reassigns must be a TypeScript
    // `let`, as in a function body. r[impl tsgen.check.mutable-let]
    let prev_mut = g.mutated.clone();
    collect_mutated(e, &mut g.mutated);
    g.in_check = true;
    g.push_scope();
    let body = match skip_groups(e).kind() {
        ExprKind::Equality(eq) if eq.op == EqualityOp::Equal => format!("assert.deepEqual({}, {});", g.expr(&eq.left), g.expr(&eq.right)),
        ExprKind::Equality(eq) if eq.op == EqualityOp::NotEqual => format!("assert.notDeepEqual({}, {});", g.expr(&eq.left), g.expr(&eq.right)),
        ExprKind::Unary(u) if u.op == UnaryOp::Not => format!("assert.equal({}, false);", g.expr(&u.right)),
        _ => format!("assert.equal({}, true);", g.expr(e)),
    };
    g.pop_scope();
    g.in_check = false;
    g.mutated = prev_mut;

    // A comment above the line belongs to the line's first check.
    let (line, col) = g.lines.at(start);
    let before: String = g.src.lines().nth(line - 1).unwrap_or("").chars().take(col - 1).collect();
    let comments = if before.trim() == "check" { g.lines.comments_above(start - before.len()) } else { Vec::new() };
    // A check that awaits runs in an async test, which node waits for.
    // r[impl tsgen.check.await]
    let arrow = if expr_has_await(e) {
        "async () =>"
    } else {
        "() =>"
    };
    let test = [
        vec![format!(
            "test({}, {arrow} {{",
            names::quote(&case.name.lexeme)
        )],
        indent(vec![body]),
        vec!["});".into()],
    ]
    .concat();
    [comments, test].concat().join("\n")
}

/// The tests file's imports: node's runner, strict assert, and the
/// functions/constants of the module that the checks call. An empty
/// `module` is a tests-only file, whose functions sit in the file itself.
///
/// A type the module declares and a check names (`const s: Stumble`)
/// comes in with `import type`, so the tests file passes `tsc --noEmit`.
/// r[impl tsgen.check.type-import]
pub fn imports(g: &Gen, module: &str) -> String {
    let mut out =
        String::from("import test from 'node:test';\nimport assert from 'node:assert/strict';");
    if module.is_empty() {
        return out;
    }
    let used: Vec<&str> = g.used_fns.iter().map(String::as_str).collect();
    if !used.is_empty() {
        out.push_str(&format!(
            "\nimport {{ {} }} from {};",
            used.join(", "),
            names::quote(module)
        ));
    }
    let types: Vec<&str> = g
        .used_types
        .iter()
        .map(String::as_str)
        .filter(|t| !g.used_fns.contains(*t))
        .collect();
    if !types.is_empty() {
        out.push_str(&format!(
            "\nimport type {{ {} }} from {};",
            types.join(", "),
            names::quote(module)
        ));
    }
    out
}

fn skip_groups(mut e: &Expr) -> &Expr {
    while let ExprKind::Grouping(g) = e.kind() {
        e = &g.inner;
    }
    e
}
