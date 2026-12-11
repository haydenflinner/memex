//! Svelte 5 component ejection (`tsgen --svelte`) and Svelte 5 reactive store
//! ejection (`tsgen --store`).
//!
//! Reads one Nina (`.mimas`) file containing reactive markers (`#[svelte(props)]`,
//! `#[svelte(state)]`, `#[svelte(derived)]`, `#[svelte(effect)]`,
//! `#[svelte(view)]`, `#[svelte(style)]`, or `#[svelte(store)]`) plus standard
//! Nina types, helpers, `use "sibling";` imports and `#[ts(import, "...")]` /
//! `#[ts(default_import, "...")]` bindings, and emits one readable `.gen.svelte`
//! or `.gen.svelte.ts` file.

use crate::{
    Decls, Ejected, HeaderKind, LineIndex, Paths, Refusal,
    emit::{Gen, indent},
    header, names, preload_js_globals, register_host_use, register_item_decl, svelte_role, ts_import_attr,
    ty::Ty,
};
use parse::{
    Access, Call, Const, Expr, ExprKind, FStringPart, FieldKey, For, Function, If, ItemKind,
    Literal, Match, Member, Parser, StmtKind, Struct, Use, components::PatKind, lex::Lexer,
};
use shared::Located;
use std::path::Path;

const VOID_ELEMENTS: &[&str] = &[
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

pub fn eject_svelte(root: &Path, src: &str, paths: &Paths) -> Result<Ejected, Vec<Refusal>> {
    let lines = LineIndex::new(src);
    let (ast, errors) = parse::keep_spreads(|| Parser::new(Lexer::new(src, 0, paths.source.to_string())).into_ast());
    if !errors.is_empty() {
        return Err(errors
            .iter()
            .map(|e| {
                let at = e.labels().and_then(|mut l| l.next()).map_or(0, |l| l.offset());
                let (line, col) = lines.at(at);
                Refusal { line, col, construct: "parse error".into(), why: e.to_string() }
            })
            .collect());
    }

    let own = ast.own_stmts();
    let mut decls = Decls::default();
    let mut use_errors: Vec<(usize, String)> = Vec::new();
    for stmt in own {
        match stmt.kind() {
            StmtKind::Let(l) => {
                if let Some(id) = l.left.as_ident() {
                    decls.mutable_consts.insert(id.lexeme.clone());
                }
            }
            StmtKind::Item(item) => {
                if let ItemKind::Use(Use::Host(u)) = item.kind() {
                    if let Err(why) = register_host_use(root, u, paths, &mut decls) {
                        use_errors.push((item.span().start(), why));
                    }
                } else {
                    register_item_decl(item, &mut decls, None);
                }
            }
            _ => {}
        }
    }
    preload_js_globals(root, src, paths, &mut decls);

    let mut g = Gen::new(src, &lines, &decls);
    g.exported_items = false;
    for (at, why) in use_errors {
        g.refuse(at, "use", &why);
    }

    g.push_scope();

    let mut script_blocks: Vec<String> = Vec::new();
    let mut view_expr: Option<&Expr> = None;
    let mut snippet_fns: Vec<&Function> = Vec::new();
    let mut styles: Vec<String> = Vec::new();
    // Collect synthesized struct field defaults (`fn __dflt_<Struct>_<field>() -> T { val }`)
    // so `props { count: int = 0 }` / `#[svelte(props)] struct Props { count: int = 0 }`
    // emits `let { count = 0 }: Props = $props();`
    let mut prop_defaults: std::collections::HashMap<(String, String), &Expr> =
        std::collections::HashMap::new();
    for stmt in own {
        if let StmtKind::Item(item) = stmt.kind()
            && let ItemKind::Function(f) = item.kind()
            && let Some(rest) = f.name.lexeme.strip_prefix("__dflt_")
            && let Some((st_name, field_name)) = rest.split_once('_')
        {
            prop_defaults.insert((st_name.to_string(), field_name.to_string()), &f.body);
        }
    }

    for stmt in own {
        match stmt.kind() {
            // Top-level `let x = init;` -> automatic Svelte 5 `$state(init)`!
            StmtKind::Let(l) => {
                let at = stmt.span().start();
                let block = emit_state_let(&mut g, l, at);
                let comments = g.lines.comments_above(at);
                script_blocks.push([comments, vec![block]].concat().join("\n"));
                continue;
            }
            // Top-level `effect { ... }`, `style { ... }`, `html { ... }`, or script init stmt (e.g. `onMount(...)`)
            StmtKind::Expr(e) => {
                let at = stmt.span().start();
                if let Some(eff_body) = extract_svelte_effect(e) {
                    let prev_mut = std::mem::take(&mut g.mutated);
                    crate::emit::collect_mutated(eff_body, &mut g.mutated);
                    let body = g.stmt_block(eff_body);
                    g.mutated = prev_mut;
                    let eff = [vec!["$effect(() => {".to_string()], indent(body), vec!["});".to_string()]]
                        .concat()
                        .join("\n");
                    let comments = g.lines.comments_above(at);
                    script_blocks.push([comments, vec![eff]].concat().join("\n"));
                    continue;
                }
                if is_css_sheet(e) {
                    if let Some(css) = emit_css_sheet(&mut g, e) {
                        styles.push(css);
                    }
                    continue;
                }
                if is_html_call(e) {
                    if view_expr.is_some() {
                        g.refuse(at, "duplicate view", "a component may have at most one `html { ... }` view");
                    } else {
                        view_expr = Some(e);
                    }
                    continue;
                }
                let prev_mut = std::mem::take(&mut g.mutated);
                crate::emit::collect_mutated(e, &mut g.mutated);
                let lines_out = g.stmt(stmt);
                g.mutated = prev_mut;
                if !lines_out.is_empty() {
                    let comments = g.lines.comments_above(at);
                    script_blocks.push([comments, lines_out].concat().join("\n"));
                }
                continue;
            }
            StmtKind::Item(_) => {}
            _ => {
                let at = stmt.span().start();
                g.refuse(at, "top-level statement", "a Svelte component holds props, let state, const derived, fns, effect, html and style");
                continue;
            }
        }
        let StmtKind::Item(item) = stmt.kind() else { unreachable!() };
        if matches!(item.kind(), ItemKind::Tests(_) | ItemKind::Use(Use::Host(_))) {
            continue;
        }
        if let ItemKind::Function(f) = item.kind()
            && f.name.lexeme.starts_with("__dflt_")
        {
            continue;
        }
        if ts_import_attr(item.attrs()).is_some() || crate::ts_global_attr(item.attrs()).is_some() {
            continue;
        }
        let at = item.span().start();
        let role = svelte_role(item.attrs());
        match (role, item.kind()) {
            (Some("nina_only"), _) => continue,
            (Some("props"), ItemKind::Struct(s)) => {
                let block = emit_props(&mut g, s, &prop_defaults, at);
                let comments = g.lines.comments_above(at);
                script_blocks.push([comments, vec![block]].concat().join("\n"));
            }
            (Some("state"), ItemKind::Const(c)) => {
                let block = emit_rune_const(&mut g, c, "let", "$state", at);
                let comments = g.lines.comments_above(at);
                script_blocks.push([comments, vec![block]].concat().join("\n"));
            }
            (Some("derived"), ItemKind::Const(c)) => {
                let block = emit_rune_const(&mut g, c, "const", "$derived", at);
                let comments = g.lines.comments_above(at);
                script_blocks.push([comments, vec![block]].concat().join("\n"));
            }
            (Some("effect"), ItemKind::Function(f)) => {
                let prev_mut = std::mem::take(&mut g.mutated);
                crate::emit::collect_mutated(&f.body, &mut g.mutated);
                let body = g.stmt_block(&f.body);
                g.mutated = prev_mut;
                let eff = [vec!["$effect(() => {".to_string()], indent(body), vec!["});".to_string()]]
                    .concat()
                    .join("\n");
                let comments = g.lines.comments_above(at);
                script_blocks.push([comments, vec![eff]].concat().join("\n"));
            }
            (Some("style"), ItemKind::Const(c)) => {
                if is_css_sheet(&c.right) {
                    if let Some(css) = emit_css_sheet(&mut g, &c.right) {
                        styles.push(css);
                    }
                } else if let ExprKind::Literal(Literal::String(css)) = c.right.kind() {
                    styles.push(css.trim().to_string());
                } else {
                    g.refuse(at, "#[svelte(style)]", "style must be a `style { ... }` block or string literal");
                }
            }
            (Some("snippet"), ItemKind::Function(f)) => {
                snippet_fns.push(f);
            }
            (Some("view"), ItemKind::Function(f)) => {
                if view_expr.is_some() {
                    g.refuse(at, "#[svelte(view)]", "a component may have at most one view");
                } else if !f.parameters.is_empty() {
                    g.refuse(
                        f.name.span().start(),
                        "#[svelte(view)] parameters",
                        "declare component inputs with `props { ... }`",
                    );
                } else {
                    view_expr = Some(&f.body);
                }
            }
            (Some(other), _) => {
                g.refuse(at, format!("#[svelte({other})]"), "supported roles are props, state, derived, effect, snippet, view, style, nina_only");
            }
            (None, ItemKind::Const(c)) => {
                if is_css_sheet(&c.right) {
                    if let Some(css) = emit_css_sheet(&mut g, &c.right) {
                        styles.push(css);
                    }
                } else if !is_static_literal_expr(&c.right) {
                    // Non-literal top-level `const` in a Svelte component automatically derives!
                    let block = emit_rune_const(&mut g, c, "const", "$derived", at);
                    let comments = g.lines.comments_above(at);
                    script_blocks.push([comments, vec![block]].concat().join("\n"));
                } else {
                    let text = g.item(item);
                    if !text.is_empty() {
                        script_blocks.push(text);
                    }
                }
            }
            (None, _) => {
                let text = g.item(item);
                if !text.is_empty() {
                    script_blocks.push(text);
                }
            }
        }
    }

    let Some(view_body) = view_expr else {
        g.refuse(0, "component without view", "add a top-level `html { ... }` block (or `#[svelte(view)] fn view() -> Html`)");
        return Err(g.into_refusals());
    };

    let mut template_lines = Vec::new();
    for sn in snippet_fns {
        template_lines.extend(emit_snippet(&mut g, sn));
    }
    template_lines.extend(emit_view_body(&mut g, view_body));
    g.pop_scope();

    let import_lines = g.emit_imports();
    let mut script_parts: Vec<String> = Vec::new();
    if let Some(fh) = lines.file_header(src) {
        script_parts.push(fh);
    }
    if !import_lines.is_empty() {
        script_parts.push(import_lines.join("\n"));
    }
    script_parts.extend(script_blocks);

    let mut sections: Vec<String> = vec![header(paths, HeaderKind::Svelte)];
    if !script_parts.is_empty() {
        let inner = indent(vec![script_parts.join("\n\n")]).join("\n");
        sections.push(format!("<script lang=\"ts\">\n{inner}\n</script>"));
    }
    if !template_lines.is_empty() {
        sections.push(template_lines.join("\n"));
    }
    if !styles.is_empty() {
        let css = styles.join("\n\n");
        let css_indented: Vec<String> = css
            .lines()
            .map(|l| if l.trim().is_empty() { String::new() } else { format!("    {l}") })
            .collect();
        sections.push(format!("<style>\n{}\n</style>", css_indented.join("\n")));
    }

    let module = sections.join("\n\n") + "\n";
    let refusals = g.into_refusals();
    if refusals.is_empty() {
        Ok(Ejected { module, tests: None })
    } else {
        Err(refusals)
    }
}

/// Eject a `.mimas` file containing `#[svelte(store)] struct Store { ... }` + `impl Store`
/// into a Svelte 5 reactive store module (`.gen.svelte.ts`).
pub fn eject_store(root: &Path, src: &str, paths: &Paths) -> Result<Ejected, Vec<Refusal>> {
    let lines = LineIndex::new(src);
    let (ast, errors) = parse::keep_spreads(|| Parser::new(Lexer::new(src, 0, paths.source.to_string())).into_ast());
    if !errors.is_empty() {
        return Err(errors
            .iter()
            .map(|e| {
                let at = e.labels().and_then(|mut l| l.next()).map_or(0, |l| l.offset());
                let (line, col) = lines.at(at);
                Refusal { line, col, construct: "parse error".into(), why: e.to_string() }
            })
            .collect());
    }

    let own = ast.own_stmts();
    let mut decls = Decls::default();
    let mut use_errors: Vec<(usize, String)> = Vec::new();
    for stmt in own {
        match stmt.kind() {
            StmtKind::Let(l) => {
                if let Some(id) = l.left.as_ident() {
                    decls.mutable_consts.insert(id.lexeme.clone());
                }
            }
            StmtKind::Item(item) => {
                if let ItemKind::Use(Use::Host(u)) = item.kind() {
                    if let Err(why) = register_host_use(root, u, paths, &mut decls) {
                        use_errors.push((item.span().start(), why));
                    }
                } else {
                    register_item_decl(item, &mut decls, None);
                }
            }
            _ => {}
        }
    }
    preload_js_globals(root, src, paths, &mut decls);

    let mut g = Gen::new(src, &lines, &decls);
    for (at, why) in use_errors {
        g.refuse(at, "use", &why);
    }

    let mut items = Vec::new();
    for stmt in own {
        let StmtKind::Item(item) = stmt.kind() else { continue };
        if matches!(item.kind(), ItemKind::Tests(_) | ItemKind::Use(Use::Host(_))) {
            continue;
        }
        if ts_import_attr(item.attrs()).is_some() || crate::ts_global_attr(item.attrs()).is_some() {
            continue;
        }
        let at = item.span().start();
        if svelte_role(item.attrs()) == Some("store") {
            if let ItemKind::Struct(s) = item.kind() {
                let body = g.class_item(s, at, true);
                let comments = g.lines.comments_above(at);
                items.push([comments, vec![body]].concat().join("\n"));
                continue;
            }
        }
        if svelte_role(item.attrs()) == Some("nina_only") {
            continue;
        }
        let text = g.item(item);
        if !text.is_empty() {
            items.push(text);
        }
    }

    let import_lines = g.emit_imports();
    let mut blocks = vec![header(paths, HeaderKind::Store)];
    if let Some(fh) = lines.file_header(src) {
        blocks.push(fh);
    }
    if !import_lines.is_empty() {
        blocks.push(import_lines.join("\n"));
    }
    blocks.extend(items);
    let module = blocks.join("\n\n") + "\n";

    let refusals = g.into_refusals();
    if refusals.is_empty() {
        Ok(Ejected { module, tests: None })
    } else {
        Err(refusals)
    }
}

fn emit_snippet(g: &mut Gen<'_>, f: &Function) -> Vec<String> {
    g.push_scope();
    let mut params = Vec::new();
    for p in &f.parameters {
        let p_at = p.location().span().start();
        let Some(ident) = p.left.as_ident() else { continue };
        let (ty, note) = match &p.annotation {
            Some(a) => (g.decls.ty(a), format!(": {}", g.ts_type(a, p_at))),
            None => (Ty::Any, String::new()),
        };
        let ts = g.declare_var(ident, ty);
        params.push(format!("{ts}{note}"));
    }
    let body = emit_view_body(g, &f.body);
    g.pop_scope();
    let mut out = vec![format!("{{#snippet {}({})}}", names::camel(&f.name.lexeme), params.join(", "))];
    out.extend(indent(body));
    out.push("{/snippet}".into());
    out
}

fn emit_props(
    g: &mut Gen<'_>,
    s: &Struct,
    prop_defaults: &std::collections::HashMap<(String, String), &Expr>,
    at: usize,
) -> String {
    let opt_fields = g.decls.optional_fields.get(&s.name.lexeme);
    let mut iface = vec![format!("interface {} {{", s.name.lexeme)];
    let mut destruct = Vec::new();
    for field in &s.fields {
        let f_at = field.location.span().start();
        let FieldKey::Ident(name) = &field.name else {
            g.refuse(f_at, "tuple props", "name every prop field");
            continue;
        };
        let default_expr = prop_defaults.get(&(s.name.lexeme.clone(), name.lexeme.clone())).copied();
        let is_opt = default_expr.is_some() || opt_fields.is_some_and(|set| set.contains(&name.lexeme));
        let (q, ts_ty) = if is_opt {
            if let parse::components::Annotation::Option(inner) = &field.annotation {
                ("?", g.ts_type(inner, f_at))
            } else {
                ("?", g.ts_type(&field.annotation, f_at))
            }
        } else {
            ("", g.ts_type(&field.annotation, f_at))
        };
        iface.push(format!("    {}{q}: {ts_ty};", name.lexeme));
        let ty = g.decls.ty(&field.annotation);
        let bound = g.declare_var(name, ty);
        let def_str = default_expr
            .map(|e| {
                let inner = match e.kind() {
                    ExprKind::Block(b) if b.body.is_empty() => b.yielded_expr.as_ref().unwrap_or(e),
                    _ => e,
                };
                format!(" = {}", g.expr(inner))
            })
            .unwrap_or_default();
        if bound == name.lexeme {
            destruct.push(format!("{bound}{def_str}"));
        } else {
            destruct.push(format!("{}: {bound}{def_str}", name.lexeme));
        }
    }
    iface.push("}".into());
    iface.push(format!("let {{ {} }}: {} = $props();", destruct.join(", "), s.name.lexeme));
    let _ = at;
    iface.join("\n")
}

fn emit_rune_const(g: &mut Gen<'_>, c: &Const, kw: &str, rune: &str, at: usize) -> String {
    let Some(ident) = c.left.as_ident() else {
        return g.refuse(at, "destructuring reactive const", "bind one name per reactive declaration");
    };
    let val = g.expr(&c.right);
    let (ty, note) = match &c.annotation {
        Some(a) => (g.decls.ty(a), format!(": {}", g.ts_type(a, at))),
        None => (g.prove(&c.right), String::new()),
    };
    let ts = g.declare_var(ident, ty);
    format!("{kw} {ts}{note} = {rune}({val});")
}

fn emit_state_let(g: &mut Gen<'_>, l: &parse::Let, at: usize) -> String {
    let Some(ident) = l.left.as_ident() else {
        return g.refuse(at, "destructuring reactive let", "bind one name per top-level `let` state variable");
    };
    let val = g.expr(&l.right);
    let (ty, note) = match &l.annotation {
        Some(a) => (g.decls.ty(a), format!(": {}", g.ts_type(a, at))),
        None => (g.prove(&l.right), String::new()),
    };
    let ts = g.declare_var(ident, ty);
    format!("let {ts}{note} = $state({val});")
}

/// True for pure compile-time literal expressions (so `const MAX = 10;` stays
/// plain `const` while `const loud = count > 3;` automatically becomes `$derived`).
fn is_static_literal_expr(e: &Expr) -> bool {
    match e.kind() {
        ExprKind::Grouping(g) => is_static_literal_expr(&g.inner),
        ExprKind::Unary(u) => is_static_literal_expr(&u.right),
        ExprKind::Literal(lit) => match lit {
            Literal::True | Literal::False | Literal::Null | Literal::Unit
            | Literal::String(_) | Literal::Int(_) | Literal::Float(_) | Literal::Hex(_) => true,
            Literal::Array(xs) | Literal::Tuple(xs) => xs.iter().all(is_static_literal_expr),
            Literal::Record(fs) => fs.iter().all(|(_, v)| is_static_literal_expr(v)),
            Literal::Struct(_) => false,
        },
        _ => false,
    }
}

fn extract_svelte_effect(e: &Expr) -> Option<&Expr> {
    let ExprKind::Call(c) = e.kind() else { return None };
    if !c.left.as_ident().is_some_and(|i| i.lexeme == "__svelte_effect") {
        return None;
    }
    let arg = c.arguments.first()?;
    match arg.value.kind() {
        ExprKind::Closure(cl) => Some(&cl.body),
        _ => Some(&arg.value),
    }
}

fn is_css_sheet(e: &Expr) -> bool {
    matches!(e.kind(), ExprKind::Call(c) if c.left.as_ident().is_some_and(|i| i.lexeme == "__css_sheet"))
}

// ------------------------------------------------------------ CSS AST (`style { ... }`) -> Svelte `<style>`

fn emit_css_sheet(g: &mut Gen<'_>, e: &Expr) -> Option<String> {
    let ExprKind::Call(c) = e.kind() else { return None };
    let ExprKind::Literal(Literal::Array(items)) = c.arguments.first()?.value.kind() else {
        return None;
    };
    let mut out = Vec::new();
    emit_css_items(g, items, "", "", &mut out);
    Some(out.join("\n"))
}

fn join_css_selector(parent: &str, child: &str) -> String {
    if parent.is_empty() {
        child.to_string()
    } else {
        // Handle comma-separated parent/child selectors cleanly
        let mut out = Vec::new();
        for p in parent.split(',').map(str::trim) {
            for ch in child.split(',').map(str::trim) {
                if ch.contains('&') {
                    out.push(ch.replace('&', p));
                } else {
                    out.push(format!("{p} {ch}"));
                }
            }
        }
        out.join(", ")
    }
}

fn emit_css_items(g: &mut Gen<'_>, items: &[Expr], parent: &str, indent_str: &str, out: &mut Vec<String>) {
    let mut decls: Vec<String> = Vec::new();
    let mut nested_blocks: Vec<String> = Vec::new();

    for item in items {
        let ExprKind::Call(c) = item.kind() else { continue };
        let Some(kind) = c.left.as_ident().map(|i| i.lexeme.as_str()) else { continue };
        match kind {
            "__css_decl" => {
                let (Some(p_arg), Some(v_arg)) = (c.arguments.first(), c.arguments.get(1)) else {
                    continue;
                };
                let ExprKind::Literal(Literal::String(prop)) = p_arg.value.kind() else {
                    continue;
                };
                let ExprKind::Literal(Literal::String(val)) = v_arg.value.kind() else {
                    g.refuse(
                        v_arg.value.span().start(),
                        "dynamic CSS interpolation in component <style>",
                        "use CSS custom properties (`var(--name)`) or `style:prop={expr}` on the element",
                    );
                    continue;
                };
                decls.push(format!("{indent_str}    {prop}: {val};"));
            }
            "__css_rule" => {
                let (Some(s_arg), Some(k_arg)) = (c.arguments.first(), c.arguments.get(1)) else {
                    continue;
                };
                let ExprKind::Literal(Literal::String(sel)) = s_arg.value.kind() else {
                    continue;
                };
                let ExprKind::Literal(Literal::Array(kids)) = k_arg.value.kind() else {
                    continue;
                };
                let full_sel = join_css_selector(parent, sel);
                emit_css_items(g, kids, &full_sel, indent_str, &mut nested_blocks);
            }
            "__css_at" => {
                let (Some(h_arg), Some(k_arg)) = (c.arguments.first(), c.arguments.get(1)) else {
                    continue;
                };
                let ExprKind::Literal(Literal::String(hdr)) = h_arg.value.kind() else {
                    continue;
                };
                let ExprKind::Literal(Literal::Array(kids)) = k_arg.value.kind() else {
                    continue;
                };
                if kids.is_empty() {
                    nested_blocks.push(format!("{indent_str}{hdr};"));
                } else {
                    let mut inner = Vec::new();
                    let next_indent = format!("{indent_str}    ");
                    emit_css_items(g, kids, parent, &next_indent, &mut inner);
                    nested_blocks.push(format!("{indent_str}{hdr} {{\n{}\n{indent_str}}}", inner.join("\n")));
                }
            }
            _ => {}
        }
    }

    if !parent.is_empty() && !decls.is_empty() {
        out.push(format!("{indent_str}{parent} {{\n{}\n{indent_str}}}", decls.join("\n")));
    }
    out.extend(nested_blocks);
}

// ------------------------------------------------------------ HTML AST -> Svelte 5 template

fn emit_view_body(g: &mut Gen<'_>, body: &Expr) -> Vec<String> {
    match body.kind() {
        ExprKind::Block(b) => {
            let mut out = Vec::new();
            g.push_scope();
            for s in &b.body {
                match s.kind() {
                    StmtKind::Let(l) => {
                        if let Some(ident) = l.left.as_ident() {
                            let val = g.expr(&l.right);
                            let ty = l.annotation.as_ref().map_or_else(|| g.prove(&l.right), |a| g.decls.ty(a));
                            let ts = g.declare_var(ident, ty);
                            out.push(format!("{{@const {ts} = {val}}}"));
                        } else {
                            g.refuse(s.span().start(), "destructuring let in view", "bind one name per let");
                        }
                    }
                    _ => {
                        g.refuse(s.span().start(), "statement in #[svelte(view)]", "put imperative code in helpers or #[svelte(effect)]");
                    }
                }
            }
            if let Some(y) = &b.yielded_expr {
                out.extend(emit_node(g, y));
            }
            g.pop_scope();
            out
        }
        _ => emit_node(g, body),
    }
}

fn is_empty_html(e: &Expr) -> bool {
    match e.kind() {
        ExprKind::Call(c) => {
            c.left.as_ident().is_some_and(|i| i.lexeme == "__html_empty")
                || (c.left.as_ident().is_some_and(|i| i.lexeme == "__html_text")
                    && c.arguments.first().is_some_and(|a| matches!(a.value.kind(), ExprKind::Literal(Literal::String(s)) if s.is_empty())))
        }
        ExprKind::Block(b) if b.body.is_empty() => b.yielded_expr.as_ref().is_none_or(is_empty_html),
        _ => false,
    }
}

fn is_html_call(e: &Expr) -> bool {
    match e.kind() {
        ExprKind::Call(c) => c.left.as_ident().is_some_and(|i| i.lexeme.starts_with("__html_")),
        ExprKind::If(_) | ExprKind::Match(_) | ExprKind::For(_) => true,
        ExprKind::Block(b) => b.yielded_expr.as_ref().is_some_and(is_html_call),
        _ => false,
    }
}

fn emit_node(g: &mut Gen<'_>, e: &Expr) -> Vec<String> {
    let at = e.span().start();
    match e.kind() {
        ExprKind::Grouping(gr) => emit_node(g, &gr.inner),
        ExprKind::Block(_) => emit_view_body(g, e),
        ExprKind::If(i) => emit_if(g, i, at, false),
        ExprKind::Match(m) => emit_match(g, m, at),
        ExprKind::Call(c) => {
            let Some(ident) = c.left.as_ident() else {
                return vec![format!("{{{}}}", g.expr(e))];
            };
            match ident.lexeme.as_str() {
                "__html_empty" => vec![],
                "__html_el" => emit_element(g, c, at),
                "__html_text" => {
                    let Some(arg) = c.arguments.first() else { return vec![] };
                    let text = emit_text(g, &arg.value);
                    if text.is_empty() { vec![] } else { vec![text] }
                }
                "__html_child" => {
                    let Some(arg) = c.arguments.first() else { return vec![] };
                    if is_html_call(&arg.value) {
                        emit_node(g, &arg.value)
                    } else {
                        vec![format!("{{{}}}", g.expr(&arg.value))]
                    }
                }
                "__html_frag" => {
                    let Some(arg) = c.arguments.first() else { return vec![] };
                    match arg.value.kind() {
                        ExprKind::Literal(Literal::Array(items)) => {
                            items.iter().flat_map(|item| emit_node(g, item)).collect()
                        }
                        ExprKind::For(f) => emit_for(g, f, at),
                        _ => emit_node(g, &arg.value),
                    }
                }
                "__html_raw" => {
                    let Some(arg) = c.arguments.first() else { return vec![] };
                    vec![format!("{{@html {}}}", g.expr(&arg.value))]
                }
                "__html_render" => {
                    let Some(arg) = c.arguments.first() else { return vec![] };
                    vec![format!("{{@render {}}}", g.expr(&arg.value))]
                }
                "__html_keyed" => match c.arguments.get(1) {
                    Some(node) => emit_node(g, &node.value),
                    None => vec![],
                },
                _ => vec![format!("{{{}}}", g.expr(e))],
            }
        }
        _ => vec![format!("{{{}}}", g.expr(e))],
    }
}

fn emit_element(g: &mut Gen<'_>, c: &Call, at: usize) -> Vec<String> {
    let (Some(tag_arg), Some(attrs_arg), Some(kids_arg)) =
        (c.arguments.first(), c.arguments.get(1), c.arguments.get(2))
    else {
        g.refuse(at, "html element", "malformed __html_el call");
        return vec![];
    };
    let ExprKind::Literal(Literal::String(tag)) = tag_arg.value.kind() else {
        g.refuse(at, "html tag", "element tag must be a string literal");
        return vec![];
    };
    // PascalCase tag names reference an imported child Svelte component.
    let is_component = tag.chars().next().is_some_and(|ch| ch.is_ascii_uppercase());
    if is_component {
        g.note_value_use(tag);
    }
    let mut attr_parts: Vec<String> = Vec::new();
    if let ExprKind::Literal(Literal::Array(attrs)) = attrs_arg.value.kind() {
        for a in attrs {
            if let Some(s) = emit_attr(g, a) {
                attr_parts.push(s);
            }
        }
    }
    let open = if attr_parts.is_empty() {
        format!("<{tag}>")
    } else {
        format!("<{tag} {}>", attr_parts.join(" "))
    };
    let mut kids_nodes: Vec<&Expr> = Vec::new();
    if let ExprKind::Literal(Literal::Array(kids)) = kids_arg.value.kind() {
        kids_nodes.extend(kids.iter());
    }
    if kids_nodes.is_empty() && (is_component || VOID_ELEMENTS.contains(&tag.as_str())) {
        return vec![if attr_parts.is_empty() {
            format!("<{tag} />")
        } else {
            format!("<{tag} {} />", attr_parts.join(" "))
        }];
    }
    if kids_nodes.is_empty() {
        return vec![format!("{open}</{tag}>")];
    }

    let all_inline = kids_nodes.iter().all(|k| is_inline_leaf(k));
    if all_inline {
        let mut inline = String::new();
        for k in &kids_nodes {
            for part in emit_node(g, k) {
                inline.push_str(&part);
            }
        }
        let one_line = format!("{open}{inline}</{tag}>");
        if !one_line.contains('\n') && one_line.len() <= 140 {
            return vec![one_line];
        }
    }

    let rendered: Vec<String> = kids_nodes.iter().flat_map(|k| emit_node(g, k)).collect();
    if rendered.len() == 1 && !rendered[0].contains('\n') && open.len() + rendered[0].len() + tag.len() + 3 <= 120 {
        return vec![format!("{open}{}</{tag}>", rendered[0])];
    }
    let mut out = vec![open];
    out.extend(indent(rendered));
    out.push(format!("</{tag}>"));
    out
}

fn is_inline_leaf(e: &Expr) -> bool {
    match e.kind() {
        ExprKind::Call(c) => match c.left.as_ident().map(|i| i.lexeme.as_str()) {
            Some("__html_text") => true,
            Some("__html_child") => c.arguments.first().is_some_and(|a| !is_html_call(&a.value)),
            _ => false,
        },
        _ => false,
    }
}

fn emit_attr(g: &mut Gen<'_>, e: &Expr) -> Option<String> {
    let ExprKind::Call(c) = e.kind() else {
        g.refuse(e.span().start(), "html attribute", "expected html attribute expression");
        return None;
    };
    let kind = c.left.as_ident()?.lexeme.as_str();
    if kind == "__html_spread" {
        let val = &c.arguments.first()?.value;
        return Some(format!("{{...{}}}", g.expr(val)));
    }
    let ExprKind::Literal(Literal::String(name)) = c.arguments.first()?.value.kind() else {
        g.refuse(e.span().start(), "html attribute name", "attribute name must be a literal");
        return None;
    };
    let val = &c.arguments.get(1)?.value;
    match kind {
        "__html_attr" => match val.kind() {
            ExprKind::Literal(Literal::String(s)) => Some(format!("{name}=\"{}\"", escape_attr(s))),
            ExprKind::FString(f) => {
                let mut out = String::new();
                for part in &f.parts {
                    match part {
                        FStringPart::Literal(s) => out.push_str(&escape_attr(s)),
                        FStringPart::Expr(hole) => out.push_str(&format!("{{{}}}", g.expr(hole))),
                    }
                }
                Some(format!("{name}=\"{out}\""))
            }
            _ => Some(format!("{name}={{{}}}", g.expr(val))),
        },
        "__html_bool_attr" => match val.kind() {
            ExprKind::Literal(Literal::True) => Some(name.clone()),
            _ => Some(format!("{name}={{{}}}", g.expr(val))),
        },
        "__html_class_toggle" => Some(format!("class:{name}={{{}}}", g.expr(val))),
        "__html_on" => Some(format!("on{name}={{{}}}", g.expr(val))),
        "__html_bind" => {
            let expr_ts = g.expr(val);
            if expr_ts == *name {
                Some(format!("bind:{name}"))
            } else {
                Some(format!("bind:{name}={{{expr_ts}}}"))
            }
        }
        "__html_use" => {
            if matches!(val.kind(), ExprKind::Literal(Literal::Null)) {
                Some(format!("use:{name}"))
            } else {
                Some(format!("use:{name}={{{}}}", g.expr(val)))
            }
        }
        "__html_style_prop" => Some(format!("style:{name}={{{}}}", g.expr(val))),
        _ => {
            g.refuse(e.span().start(), format!("html attr `{kind}`"), "unsupported attribute helper");
            None
        }
    }
}

fn emit_text(g: &mut Gen<'_>, e: &Expr) -> String {
    match e.kind() {
        ExprKind::Literal(Literal::String(s)) => escape_svelte_text(s),
        ExprKind::FString(f) => {
            let mut out = String::new();
            for part in &f.parts {
                match part {
                    FStringPart::Literal(s) => out.push_str(&escape_svelte_text(s)),
                    FStringPart::Expr(hole) => out.push_str(&format!("{{{}}}", g.expr(hole))),
                }
            }
            out
        }
        _ => format!("{{{}}}", g.expr(e)),
    }
}

fn emit_if(g: &mut Gen<'_>, i: &If, at: usize, is_else_if: bool) -> Vec<String> {
    if i.binding.is_some() {
        g.refuse(at, "if let in view", "use `match opt { null => \"\", val? => ... }`");
        return vec![];
    }
    let cond = g.expr(&i.condition);
    let head = if is_else_if {
        format!("{{:else if {cond}}}")
    } else {
        format!("{{#if {cond}}}")
    };
    let then_lines = emit_node(g, &i.main_body);

    let else_branch = i.else_expr.as_ref().filter(|el| !is_empty_html(el));
    if !is_else_if
        && else_branch.is_none()
        && then_lines.len() == 1
        && !then_lines[0].contains('\n')
        && !then_lines[0].starts_with("{@const")
        && head.len() + then_lines[0].len() + 6 <= 115
    {
        return vec![format!("{head}{}{{ /if }}", then_lines[0]).replace("{ /if }", "{/if}")];
    }

    let mut out = vec![head];
    out.extend(indent(then_lines));
    if let Some(el) = else_branch {
        match el.kind() {
            ExprKind::If(nested) => {
                out.extend(emit_if(g, nested, el.span().start(), true));
                return out;
            }
            _ => {
                out.push("{:else}".into());
                out.extend(indent(emit_node(g, el)));
            }
        }
    }
    out.push("{/if}".into());
    out
}

fn emit_match(g: &mut Gen<'_>, m: &Match, at: usize) -> Vec<String> {
    if m.panic_terminator {
        g.refuse(at, "match with `!` arm in view", "cover every case or end with `_`");
        return vec![];
    }
    let subj = g.expr(&m.identity);
    let subj_ty = g.prove(&m.identity);

    let is_null = |p: &PatKind| matches!(p, PatKind::Literal(Literal::Null));
    if m.cases.iter().any(|c| is_null(c.pat().kind()) || matches!(c.pat().kind(), PatKind::NullBind(_))) {
        let Ty::Opt(inner) = subj_ty else {
            g.refuse(at, "match on null in view", "value is not declared as an option");
            return vec![];
        };
        let null_arm = m.cases.iter().find(|c| is_null(c.pat().kind()));
        let bind_arm = m.cases.iter().find_map(|c| match c.pat().kind() {
            PatKind::NullBind(p) => p.as_ident().map(|id| (id, c)),
            _ => None,
        });
        let (Some(null_arm), Some((binder, bind_arm)), 2) = (null_arm, bind_arm, m.cases.len()) else {
            g.refuse(at, "option match in view", "write exactly two arms: `null => ...` and `name? => ...`");
            return vec![];
        };
        let null_empty = is_empty_html(null_arm.body());
        g.push_scope();
        let bound_ts = g.declare_var(binder, *inner);
        let some_lines = emit_node(g, bind_arm.body());
        g.pop_scope();
        let bind_line = format!("{{@const {bound_ts} = {subj}}}");
        if null_empty {
            let mut out = vec![format!("{{#if {subj}}}")];
            out.push(format!("    {bind_line}"));
            out.extend(indent(some_lines));
            out.push("{/if}".into());
            return out;
        }
        let null_lines = emit_node(g, null_arm.body());
        let mut out = vec![format!("{{#if {subj} == null}}")];
        out.extend(indent(null_lines));
        out.push("{:else}".into());
        out.push(format!("    {bind_line}"));
        out.extend(indent(some_lines));
        out.push("{/if}".into());
        return out;
    }

    let is_str_enum = matches!(&subj_ty, Ty::Enum(n) if g.decls.string_enums.contains_key(n));
    let enum_name = match &subj_ty {
        Ty::Enum(n) => Some(n.clone()),
        _ => None,
    };
    let mut out = Vec::new();
    for (idx, case) in m.cases.iter().enumerate() {
        let pat_at = case.pat().span().start();
        g.push_scope();
        let mut consts: Vec<String> = Vec::new();
        let cond: Option<String> = match case.pat().kind() {
            PatKind::Ident(i) if i.lexeme == "_" => None,
            PatKind::Literal(Literal::String(s)) => Some(format!("{subj} === {}", names::quote(s))),
            PatKind::Literal(Literal::Int(n)) => Some(format!("{subj} === {n}")),
            PatKind::Literal(Literal::True) => Some(format!("{subj} === true")),
            PatKind::Literal(Literal::False) => Some(format!("{subj} === false")),
            PatKind::Variant(path) | PatKind::TupleVariant(path, _) | PatKind::Struct(path, _) => {
                if let Some(en) = enum_name.as_deref() {
                    if let ExprKind::Access(Access::DoubleColon { left, right }) = path.kind() {
                        if left.as_ident().is_some_and(|l| l.lexeme == en) {
                            if let Some(member) = g.decls.member(en, &right.lexeme) {
                                if is_str_enum {
                                    let formatted = g.decls.variant_str(en, &right.lexeme).unwrap_or_else(|| right.lexeme.clone());
                                    Some(format!("{subj} === {}", names::quote(&formatted)))
                                } else {
                                    collect_view_payload_binds(g, case.pat().kind(), member, &subj, &mut consts);
                                    let tf = g.decls.enum_tag_field(en);
                                    let tv = g.decls.enum_tag_value(en, &right.lexeme);
                                    Some(format!("{subj}.{tf} === {}", names::quote(&tv)))
                                }
                            } else {
                                g.refuse(pat_at, "variant pattern in view", "unknown enum variant");
                                None
                            }
                        } else {
                            g.refuse(pat_at, "variant pattern in view", "variant belongs to another enum");
                            None
                        }
                    } else {
                        g.refuse(pat_at, "variant pattern in view", "write `Enum::Variant`");
                        None
                    }
                } else {
                    g.refuse(pat_at, "variant pattern in view", "subject is not proven to be an enum");
                    None
                }
            }
            _ => {
                g.refuse(pat_at, "match pattern in view", "unsupported pattern in view match");
                None
            }
        };
        let body_lines = emit_node(g, case.body());
        g.pop_scope();
        match (idx, cond) {
            (0, Some(c)) => out.push(format!("{{#if {c}}}")),
            (_, Some(c)) => out.push(format!("{{:else if {c}}}")),
            (0, None) => {
                out.extend(body_lines);
                return out;
            }
            (_, None) => out.push("{:else}".into()),
        }
        for c_line in consts {
            out.push(format!("    {c_line}"));
        }
        out.extend(indent(body_lines));
    }
    if !out.is_empty() {
        out.push("{/if}".into());
    }
    out
}

fn collect_view_payload_binds(g: &mut Gen<'_>, pat: &PatKind, member: &Member, subj: &str, out: &mut Vec<String>) {
    match (pat, member) {
        (PatKind::TupleVariant(_, pats), Member::Tuple(tys)) => {
            for (i, (p, a)) in pats.iter().zip(tys).enumerate() {
                if let Some(id) = p.as_ident() {
                    if id.lexeme != "_" {
                        let ts = g.declare_var(id, g.decls.ty(a));
                        out.push(format!("{{@const {ts} = {subj}._{i}}}"));
                    }
                }
            }
        }
        (PatKind::Struct(_, pats), Member::Struct(fields)) => {
            for (field, p) in pats {
                if let Some(id) = p.as_ident() {
                    if let Some(decl) = fields.iter().find(|f| matches!(&f.name, FieldKey::Ident(i) if i.lexeme == *field)) {
                        let ts = g.declare_var(id, g.decls.ty(&decl.annotation));
                        out.push(format!("{{@const {ts} = {subj}.{field}}}"));
                    }
                }
            }
        }
        _ => {}
    }
}

fn emit_for(g: &mut Gen<'_>, f: &For, at: usize) -> Vec<String> {
    let Some(var) = f.binding.as_ident() else {
        g.refuse(at, "for pattern in view", "bind one item name per for loop");
        return vec![];
    };
    let elem_ty = match g.prove(&f.iterator) {
        Ty::List(inner) => *inner,
        _ => Ty::Unknown,
    };
    let iter_ts = g.expr(&f.iterator);

    let inner = match f.body.kind() {
        ExprKind::Block(b) => match b.body.first().map(|s| s.kind()) {
            Some(StmtKind::Expr(e)) => match e.kind() {
                ExprKind::Collect(c) => Some(&c.value),
                _ => Some(e),
            },
            _ => b.yielded_expr.as_ref(),
        },
        _ => Some(&f.body),
    };
    let Some(inner) = inner else { return vec![] };

    g.push_scope();
    let var_ts = g.declare_var(var, elem_ty);
    let (key_ts, item_node) = match inner.kind() {
        ExprKind::Call(c) if c.left.as_ident().is_some_and(|i| i.lexeme == "__html_keyed") => {
            let k = c.arguments.first().map(|a| g.expr(&a.value));
            let node = c.arguments.get(1).map(|a| &a.value).unwrap_or(inner);
            (k, node)
        }
        _ => (None, inner),
    };
    let body_lines = emit_node(g, item_node);
    g.pop_scope();

    let head = match key_ts {
        Some(k) => format!("{{#each {iter_ts} as {var_ts} ({k})}}"),
        None => format!("{{#each {iter_ts} as {var_ts}}}"),
    };
    let mut out = vec![head];
    out.extend(indent(body_lines));
    out.push("{/each}".into());
    out
}

fn escape_svelte_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '{' => out.push_str("&#123;"),
            '}' => out.push_str("&#125;"),
            _ => out.push(ch),
        }
    }
    out
}

fn escape_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}
