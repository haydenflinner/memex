//! A failing top-level statement stops only what depends on it.
//!
//! The VM stops a page's top level at its first fault. The host then
//! blanks the statement that was running, and every later top-level
//! statement or check that reads a name it binds, and runs the page
//! again, until it runs clean or the retries run out. Blanking keeps
//! every byte offset (each character becomes as many spaces as it had
//! bytes; newlines stay), so lines, columns and spans still point at the
//! page the user wrote.
//!
//! The dependency walk is by name: a statement reads the identifiers in
//! it, and through a call, the identifiers in the called top-level `fn`'s
//! body. A shadowing local can make it skip more than it needs to; a
//! dependency it misses leaves a reference to a blanked name, the second
//! compile fails, and the caller falls back to the first run. The old
//! stop-at-the-first-fault behaviour, never a wrong value.

use std::collections::{HashMap, HashSet};

use parse::components::{Pat, PatKind};
use parse::visit::{self, Visitor};
use parse::{Expr, ExprKind, ItemKind, StmtKind};
use shared::Located;

/// Retries after the first fault: each one blanks at least one statement.
pub(crate) const MAX_RETRIES: usize = 8;

/// One top-level statement or check line, by byte range.
#[derive(Debug)]
pub(crate) struct TopStmt {
    pub start: usize,
    pub end: usize,
    /// Names a `let` binds.
    pub defs: Vec<String>,
    /// Names it reads, through called `fn`s too.
    pub uses: HashSet<String>,
    pub check: bool,
    /// A top-level `fn`: never running, hoisted, so it dies with a name
    /// its body reads wherever it is declared; `defs` is its own name.
    pub func: bool,
}

struct Idents(HashSet<String>);
impl Visitor for Idents {
    fn expr(&mut self, e: &Expr) {
        if let ExprKind::Ident(i) = e.kind() {
            self.0.insert(i.lexeme.clone());
        }
    }
}

struct Binds(Vec<String>);
impl Visitor for Binds {
    fn pat(&mut self, p: &Pat) {
        if let PatKind::Ident(i) = p.kind() {
            self.0.push(i.lexeme.clone());
        }
    }
}

/// The program's top-level statements and checks, in source order.
pub(crate) fn top_stmts(src: &str) -> Vec<TopStmt> {
    let (ast, _) =
        parse::Parser::new_extending(parse::lex::Lexer::new(src, 0, "<isolate>".into())).into_ast();
    let mut fn_uses: HashMap<String, HashSet<String>> = HashMap::new();
    // The file's own statements only: the prelude rides ahead of them,
    // and its spans index prelude.mim. Counted here, its `quot_rem(a, b)`
    // read as a dependent of any failed `a` or `b`, and blanking its span
    // sliced the page out of bounds.
    for stmt in ast.own_stmts() {
        if let StmtKind::Item(item) = stmt.kind() {
            if let ItemKind::Function(f) = item.kind() {
                let mut v = Idents(HashSet::new());
                visit::walk_expr(&f.body, &mut v);
                fn_uses.insert(f.name.lexeme.clone(), v.0);
            }
        }
    }
    let close = |mut uses: HashSet<String>| {
        let mut stack: Vec<String> = uses.iter().cloned().collect();
        while let Some(n) = stack.pop() {
            for m in fn_uses.get(&n).into_iter().flatten() {
                if uses.insert(m.clone()) {
                    stack.push(m.clone());
                }
            }
        }
        uses
    };
    let mut out = Vec::new();
    for stmt in ast.own_stmts() {
        let span = stmt.location().span;
        let (defs, check, func) = match stmt.kind() {
            StmtKind::Let(l) => {
                let mut b = Binds(Vec::new());
                visit::walk_pat(&l.left, &mut b);
                (b.0, false, false)
            }
            StmtKind::Expr(_) | StmtKind::Assignment(_) => (Vec::new(), false, false),
            StmtKind::Item(item) => match item.kind() {
                ItemKind::Tests(_) => (Vec::new(), true, false),
                ItemKind::Function(f) => (vec![f.name.lexeme.clone()], false, true),
                _ => continue,
            },
            _ => continue,
        };
        let mut v = Idents(HashSet::new());
        visit::walk_stmt(stmt, &mut v);
        out.push(TopStmt {
            start: span.start(),
            end: span.end().min(src.len()),
            defs,
            uses: close(v.0),
            check,
            func,
        });
    }
    out
}

/// The statement whose range holds byte `at`, what the entry frame was
/// running when it faulted. Checks and `fn`s never run in the entry.
pub(crate) fn running_at(stmts: &[TopStmt], at: usize) -> Option<usize> {
    stmts
        .iter()
        .position(|s| !s.check && !s.func && s.start <= at && at < s.end.max(s.start + 1))
}

/// What goes with `failed`: every later statement or check that reads a
/// name it binds, directly or through a statement skipped for it, and
/// every `fn` (wherever declared) whose body reads one, and then what
/// calls that `fn`. `(index, the failed name)`, in source order. A later
/// `let` of the same name binds it afresh for the statements after it.
pub(crate) fn dependents(stmts: &[TopStmt], failed: usize) -> Vec<(usize, String)> {
    let seed: Vec<String> = stmts[failed].defs.clone();
    let mut dead_fns: HashMap<String, String> = HashMap::new();
    loop {
        let (out, dead_names) = sweep(stmts, failed, &seed, &dead_fns);
        let mut grew = false;
        for s in stmts.iter().filter(|s| s.func) {
            if dead_fns.contains_key(&s.defs[0]) {
                continue;
            }
            let mut reads: Vec<&String> = s
                .uses
                .iter()
                .filter(|u| dead_names.contains_key(*u))
                .collect();
            reads.sort();
            if let Some(n) = reads.first() {
                dead_fns.insert(s.defs[0].clone(), dead_names[*n].clone());
                grew = true;
            }
        }
        if !grew {
            let mut all = out;
            for (j, s) in stmts.iter().enumerate() {
                if s.func {
                    if let Some(root) = dead_fns.get(&s.defs[0]) {
                        all.push((j, root.clone()));
                    }
                }
            }
            all.sort_by_key(|(j, _)| *j);
            return all;
        }
    }
}

/// One in-order pass over the statements after `failed`, with the `fn`s
/// already known dead: what it skips, and every name dead anywhere.
fn sweep(
    stmts: &[TopStmt],
    failed: usize,
    seed: &[String],
    dead_fns: &HashMap<String, String>,
) -> (Vec<(usize, String)>, HashMap<String, String>) {
    let mut dead: HashMap<String, String> = seed.iter().map(|d| (d.clone(), d.clone())).collect();
    dead.extend(dead_fns.iter().map(|(k, v)| (k.clone(), v.clone())));
    let mut ever = dead.clone();
    let mut out = Vec::new();
    for (j, s) in stmts.iter().enumerate().skip(failed + 1) {
        if s.func {
            continue;
        }
        let mut reads: Vec<&String> = s.uses.iter().filter(|u| dead.contains_key(*u)).collect();
        reads.sort();
        if let Some(n) = reads.first() {
            let root = dead[*n].clone();
            for d in &s.defs {
                dead.insert(d.clone(), root.clone());
                ever.insert(d.clone(), root.clone());
            }
            out.push((j, root));
        } else {
            for d in &s.defs {
                dead.remove(d);
            }
        }
    }
    (out, ever)
}

/// `src` with `[start, end)`, and a `;` right after it, turned to
/// spaces, newlines kept, byte offsets unchanged.
pub(crate) fn blank(src: &str, start: usize, end: usize) -> String {
    let rest = &src[end..];
    let pad = rest.len() - rest.trim_start_matches([' ', '\t']).len();
    let end = if rest[pad..].starts_with(';') {
        end + pad + 1
    } else {
        end
    };
    let mut out = String::with_capacity(src.len());
    out.push_str(&src[..start]);
    for c in src[start..end].chars() {
        if c == '\n' {
            out.push('\n');
        } else {
            out.extend(std::iter::repeat(' ').take(c.len_utf8()));
        }
    }
    out.push_str(&src[end..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dependents_follow_names_and_fns() {
        let src = "fn f() -> int { a + 1 }\nlet a = 1 / 0;\nlet b = a + 1;\nlet c = 5;\nlet d = f();\nlet a = 2;\nlet e = a;\ncheck b == 2\ncheck c == 5\n";
        let s = top_stmts(src);
        let failed = running_at(&s, src.find("1 / 0").unwrap()).unwrap();
        let deps = dependents(&s, failed);
        let lines: Vec<&str> = deps
            .iter()
            .map(|(j, _)| src[s[*j].start..s[*j].end].trim())
            .collect();
        assert_eq!(
            lines,
            [
                "fn f() -> int { a + 1 }",
                "let b = a + 1",
                "let d = f()",
                "check b == 2"
            ],
            "{deps:?}"
        );
        assert!(deps.iter().all(|(_, n)| n == "a"));
    }

    #[test]
    fn blank_keeps_offsets_and_lines() {
        let src = "let π = 1 ;\nlet b = 2;\n";
        let out = blank(src, 0, src.find(" ;").unwrap());
        assert_eq!(out.len(), src.len());
        assert_eq!(out.lines().count(), 2);
        assert!(out.lines().next().unwrap().trim().is_empty());
        assert_eq!(out.lines().nth(1), Some("let b = 2;"));
    }
}
