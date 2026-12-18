//! What a double-click on a name can offer: the kind of thing it names, its
//! type, where it was declared, and every place it is used. Reads the same
//! solver resolutions the language server does, so "uses" means "resolves to
//! the same declaration", not "spelled the same".

use api::Library;
use parse::{walk_stmts, Expr, Ident, NodeId, Visitor};
use shared::Located;
use solve::{Resolutions, ResolvedDeclKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolKind {
    /// A `let` binding or a parameter.
    Local,
    Function,
    Constant,
    Type,
    Variant,
    Pact,
}

impl SymbolKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SymbolKind::Local => "local",
            SymbolKind::Function => "function",
            SymbolKind::Constant => "constant",
            SymbolKind::Type => "type",
            SymbolKind::Variant => "variant",
            SymbolKind::Pact => "pact",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    /// Byte range in the source.
    pub start: usize,
    pub end: usize,
    /// 1-based line and the trimmed text of that line, for a preview.
    pub line: usize,
    pub text: String,
    pub is_declaration: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SymbolInfo {
    pub name: String,
    pub kind: SymbolKind,
    pub ty: String,
    /// Where the name is declared; `None` for natives and builtins.
    pub declaration: Option<Occurrence>,
    /// Every ident resolving to the same declaration, in source order, the
    /// declaration itself included.
    pub occurrences: Vec<Occurrence>,
    /// A constant's literal value, in source form, a `const` is a
    /// compile-time name, so its value is knowable without any run.
    pub value: Option<String>,
    /// For natives: a GitHub link to the Rust def site at the interpreter's build commit.
    pub src: Option<crate::srcmap::SrcLink>,
    /// For natives: the `///` docstring harvested at the def site, so the
    /// popover can say what a built-in does without sending you to GitHub.
    pub doc: Option<String>,
}

impl SymbolInfo {
    /// The menu entries worth offering for this kind of symbol.
    pub fn actions(&self) -> &'static [&'static str] {
        match self.kind {
            SymbolKind::Function => &["uses", "definition", "rename"],
            SymbolKind::Constant => &["uses", "definition", "rename", "tweak"],
            SymbolKind::Local => &["uses", "definition", "rename", "values"],
            SymbolKind::Type | SymbolKind::Variant | SymbolKind::Pact => {
                &["uses", "definition", "rename"]
            }
        }
    }
}

/// Every eval-path compile gets std + `game`, so the library matches.
pub(crate) fn library() -> Library<()> {
    lina::vm::Vm::new().install_library(|api| {
        crate::runtime::install(api, crate::runtime::Runtime::Notebook);
    })
}

thread_local! {
    /// The std + host notebook library, built once per thread and shared across
    /// `symbols` (`symbol_at`, `dims_at`) and `refactor`: installing it is most
    /// of a solve's cost.
    static LIBRARY: Library<()> = library();
}

pub(crate) fn with_library<R>(f: impl FnOnce(&Library<()>) -> R) -> R {
    LIBRARY.with(f)
}

pub(crate) fn idents(ast: &parse::Ast) -> Vec<(NodeId, shared::Span)> {
    #[derive(Default)]
    struct Idents(Vec<(NodeId, shared::Span)>);
    impl Visitor for Idents {
        fn ident(&mut self, ident: &Ident) {
            self.0.push((ident.id, ident.location.span));
        }
    }
    let mut v = Idents::default();
    walk_stmts(ast.own_stmts(), &mut v);
    v.0.sort_by_key(|(_, span)| span.start);
    v.0
}

fn occurrence(source: &str, span: shared::Span, is_declaration: bool) -> Occurrence {
    let line_start = source[..span.start].rfind('\n').map_or(0, |i| i + 1);
    let line_end = source[span.start..]
        .find('\n')
        .map_or(source.len(), |i| span.start + i);
    Occurrence {
        start: span.start,
        end: span.end,
        line: source[..span.start].matches('\n').count() + 1,
        text: source[line_start..line_end].trim().to_string(),
        is_declaration,
    }
}

/// The symbol under byte `offset` of `source`, or `Ok(None)` when the spot
/// isn't a resolvable name. `Err` when the page doesn't compile. The caller
/// should fall back to the compile error it already shows.
pub fn symbol_at(source: &str, offset: usize) -> Result<Option<SymbolInfo>, String> {
    let terminated;
    let src: &str = if source.ends_with('\n') {
        source
    } else {
        terminated = format!("{source}\n");
        &terminated
    };
    let loaded = with_library(|lib| solve::load_files([("page", src)], lib));
    let Some(ast) = loaded.asts.first() else {
        return Ok(None);
    };
    if !loaded.errors.is_empty() {
        return Err(format!(
            "{} error(s); fix the page first",
            loaded.errors.len()
        ));
    }
    let resolutions = Resolutions::from(loaded.solver);
    let Some((node, span)) = ast.node_at(offset) else {
        return Ok(None);
    };
    let Some(&dec_id) = resolutions.node_decs.get(&node) else {
        return Ok(None);
    };
    let dec = &resolutions.decs[dec_id];
    let declared = dec.location.span;
    let has_source = dec.location.file_id == 0 && !declared.is_empty() && source.get(declared.start..declared.end).is_some();

    let occurrences: Vec<Occurrence> = idents(ast)
        .into_iter()
        .filter(|(id, _)| resolutions.node_decs.get(id) == Some(&dec_id))
        .filter(|(_, s)| source.get(s.start..s.end).is_some())
        .map(|(_, s)| occurrence(source, s, has_source && s == declared))
        .collect();
    let declaration = has_source.then(|| occurrence(source, declared, true));
    let kind = match &dec.kind {
        ResolvedDeclKind::Local => SymbolKind::Local,
        ResolvedDeclKind::Global => SymbolKind::Local,
        ResolvedDeclKind::Item { .. } => SymbolKind::Function,
        ResolvedDeclKind::Constant(_) => SymbolKind::Constant,
        ResolvedDeclKind::Variant { .. } => SymbolKind::Variant,
        ResolvedDeclKind::Adt(_) | ResolvedDeclKind::TypeAlias => SymbolKind::Type,
        ResolvedDeclKind::Pact(_) => SymbolKind::Pact,
    };
    let value = match &dec.kind {
        ResolvedDeclKind::Constant(lit) => Some(lit.to_string()),
        _ => None,
    };
    let (src, doc) = match &dec.kind {
        ResolvedDeclKind::Item { src, doc, .. } => (
            src.and_then(|(file, manifest, line)| crate::srcmap::locate(file, manifest, line)),
            doc.clone(),
        ),
        _ => (None, None),
    };
    let ty = match resolutions.node_tys.get(&node) {
        Some(ty) => ty.display(&resolutions),
        None => dec.ty.display(&resolutions),
    };
    Ok(Some(SymbolInfo {
        name: source[span.start..span.end].to_string(),
        kind,
        ty,
        declaration,
        occurrences,
        value,
        src,
        doc,
    }))
}

/// UTF-16 code units in `s[..byte]`, what a JS string index counts.
pub fn utf16_at(s: &str, byte: usize) -> usize {
    s[..byte].encode_utf16().count()
}

/// The byte offset of UTF-16 index `unit` (clamped to the end).
pub(crate) fn byte_at(s: &str, unit: usize) -> usize {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        if n >= unit {
            return i;
        }
        n += c.len_utf16();
    }
    s.len()
}

/// [`symbol_at`] for a JS caller: `offset` and every returned `start`/`end`
/// are UTF-16 indices into `source`, so they index the editor's strings
/// directly.
pub fn symbol_at_utf16(source: &str, offset: usize) -> Result<Option<SymbolInfo>, String> {
    let Some(mut info) = symbol_at(source, byte_at(source, offset))? else {
        return Ok(None);
    };
    let conv = |o: &mut Occurrence| {
        o.start = utf16_at(source, o.start);
        o.end = utf16_at(source, o.end);
    };
    info.occurrences.iter_mut().for_each(conv);
    info.declaration.as_mut().map(conv);
    Ok(Some(info))
}

/// A direction hint for one expression, in the coordinates diagnostics
/// use: `line` is 1-based in `source`, `col`/`len` UTF-16 columns on it.
/// `dim` is the canonical annotation (`px↔`, `float@snorm`); `tag` is
/// the axis suffix alone (`↔`, `@snorm`), what an inlay writes after
/// the expr.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DimHint {
    pub line: usize,
    pub col: usize,
    pub len: usize,
    pub dim: String,
    pub tag: String,
}

/// The axis-carrying dims of every expr in `source`. The demanded dim
/// wins when the slot declared one (`want_dims` — an argument's tag is
/// the parameter's direction); else the expr's own (`node_dims`). An
/// expr holding a tagged descendant drops out, the atoms carry the
/// tags — `f(v.x + v.y)` marks `v.x` and `v.y`, not the sum. Dims
/// without axes emit nothing: a plain `px` is already written in the
/// source. `Err` when the page doesn't compile, the caller falls back
/// to the diagnostic it already shows.
// r[impl app.dimhints]
pub fn dims_at(source: &str) -> Result<Vec<DimHint>, String> {
    let terminated;
    let src: &str = if source.ends_with('\n') {
        source
    } else {
        terminated = format!("{source}\n");
        &terminated
    };
    let loaded = with_library(|lib| solve::load_files([("page", src)], lib));
    let Some(ast) = loaded.asts.first() else {
        return Ok(Vec::new());
    };
    if !loaded.errors.is_empty() {
        return Err(format!(
            "{} error(s); fix the page first",
            loaded.errors.len()
        ));
    }
    let resolutions = Resolutions::from(loaded.solver);
    struct Hints<'x> {
        res: &'x Resolutions,
        out: Vec<(shared::Span, shared::units::Dim)>,
    }
    impl parse::Visitor for Hints<'_> {
        fn expr(&mut self, e: &Expr) {
            let dim = self
                .res
                .want_dims
                .get(&e.id())
                .filter(|d| d.axes() != 0)
                .or_else(|| {
                    self.res
                        .node_dims
                        .get(&e.id())
                        .filter(|d| d.axes() != 0)
                });
            if let Some(&d) = dim {
                self.out.push((e.location().span, d));
            }
        }
    }
    let mut v = Hints {
        res: &resolutions,
        out: Vec::new(),
    };
    walk_stmts(ast.own_stmts(), &mut v);
    let mut hints = Vec::new();
    for (i, &(span, d)) in v.out.iter().enumerate() {
        let holds = v
            .out
            .iter()
            .enumerate()
            .any(|(j, &(t, _))| i != j && t.start >= span.start && t.end <= span.end && t != span);
        if holds {
            continue;
        }
        let dim = d.name();
        // `name()` is `<bare><axis suffix>`; the suffix starts at the
        // first `@` or the first non-ASCII glyph (`↔`, `↕`).
        let tag = dim
            .find(|c: char| c == '@' || !c.is_ascii())
            .map_or_else(|| dim.clone(), |i| dim[i..].to_string());
        let line_start = source[..span.start].rfind('\n').map_or(0, |i| i + 1);
        hints.push(DimHint {
            line: source[..span.start].matches('\n').count() + 1,
            col: utf16_at(&source[line_start..], span.start - line_start) + 1,
            len: utf16_at(&source[span.start..], span.end - span.start).max(1),
            dim,
            tag,
        });
    }
    hints.sort_by_key(|h| (h.line, h.col));
    hints.dedup_by(|a, b| a.line == b.line && a.col == b.col);
    Ok(hints)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "const LIMIT = 3\n\nfn double(n: int) -> int {\n    n * 2\n}\n\nlet a = double(LIMIT)\nlet b = double(a)\n";

    fn at(needle: &str, nth: usize) -> usize {
        SRC.match_indices(needle).nth(nth).unwrap().0
    }

    #[test]
    fn function_uses_include_every_call_and_the_declaration() {
        let info = symbol_at(SRC, at("double", 1)).unwrap().unwrap();
        assert_eq!(info.kind, SymbolKind::Function);
        assert_eq!(info.name, "double");
        assert_eq!(info.occurrences.len(), 3);
        assert_eq!(
            info.occurrences.iter().filter(|o| o.is_declaration).count(),
            1
        );
        assert_eq!(info.declaration.as_ref().unwrap().line, 3);
        assert!(info.actions().contains(&"uses"));
    }

    #[test]
    fn constant_offers_the_tweak_action() {
        let info = symbol_at(SRC, at("LIMIT", 1)).unwrap().unwrap();
        assert_eq!(info.kind, SymbolKind::Constant);
        assert_eq!(info.occurrences.len(), 2);
        assert_eq!(info.value.as_deref(), Some("3"));
        assert!(info.actions().contains(&"tweak"));
    }

    #[test]
    fn native_symbol_carries_source_link() {
        let src = "let l = Vec2 { x = 1.0, y = 2.0 }.len()\n";
        let info = symbol_at(src, src.find("len").unwrap()).unwrap().unwrap();
        assert!(info.declaration.is_none());
        let link = info.src.expect("native method carries a source link");
        // std's `Vec2` (one vector type since item 4): its `len` is in std's math
        assert!(link.file.ends_with("std_lib/math.rs"), "{link:?}");
        assert!(link.url.contains("/blob/"), "{:?}", link.url);
        assert!(link.url.contains(&link.file), "{:?}", link.url);
        assert!(
            link.url.ends_with(&format!("#L{}", link.line)),
            "{:?}",
            link.url
        );
    }

    #[test]
    fn native_symbol_carries_doc() {
        let src = "let l = Vec2 { x = 1.0, y = 2.0 }.len()\n";
        let info = symbol_at(src, src.find("len").unwrap()).unwrap().unwrap();
        assert!(
            info.doc.as_deref().is_some_and(|d| d.contains("straight-line length")),
            "{:?}",
            info.doc
        );
    }

    #[test]
    fn locals_resolve_by_declaration_not_spelling() {
        // the parameter `n` and a later `n` elsewhere are different symbols
        let src = "fn f(n: int) -> int { n }\nfn g(n: int) -> int { n + 1 }\n";
        let first = src.find("n }").unwrap();
        let info = symbol_at(src, first).unwrap().unwrap();
        assert_eq!(info.kind, SymbolKind::Local);
        assert_eq!(info.occurrences.len(), 2);
    }

    #[test]
    fn utf16_offsets_survive_astral_characters() {
        // 😀 is 4 bytes, 2 UTF-16 units
        let src = "let s = \"😀\"\nlet t = s\n";
        let unit = src.encode_utf16().count() - "s\n".len();
        let info = symbol_at_utf16(src, unit).unwrap().unwrap();
        assert_eq!(info.name, "s");
        let last = info.occurrences.last().unwrap();
        let units: Vec<u16> = src.encode_utf16().collect();
        assert_eq!(
            String::from_utf16(&units[last.start..last.end]).unwrap(),
            "s"
        );
    }

    #[test]
    fn whitespace_and_broken_pages() {
        assert_eq!(symbol_at(SRC, SRC.find("\n\n").unwrap() + 1), Ok(None));
        assert!(symbol_at("let = ", 0).is_err());
    }

    #[test]
    // r[verify app.dimhints]
    fn dims_at_tags_args_with_the_slots_axes() {
        let src = "fn f(x: px↔, y: px↕) -> px↔ {\n    x\n}\nlet v = f(3.0px, 4.0px)\n";
        let hints = dims_at(src).unwrap();
        // The body's `x` (computed px↔) and the two args tag (the
        // params' declared axes); the call itself computes px↔ too
        // but its span holds the args', the atoms win.
        assert_eq!(hints.len(), 3);
        let x = &hints[0];
        assert_eq!((x.line, x.tag.as_str()), (2, "↔"));
        assert_eq!(x.dim, "px↔");
        let (a, b) = (&hints[1], &hints[2]);
        assert_eq!(
            (a.line, a.tag.as_str(), b.line, b.tag.as_str()),
            (4, "↔", 4, "↕")
        );
        // `4.0px` is columns 18-22 on its line (1-based col, UTF-16 len).
        assert_eq!((b.col, b.len), (18, 5));
    }

    #[test]
    fn dims_at_names_norms_and_skips_plain_units() {
        // `0.5` lands in a `snorm` slot, `v` computes one; the bare
        // `3.0px` is axis-free and tags nothing.
        let src = "fn g(v: snorm) -> snorm { v }\nlet s = g(0.5)\nlet w = 3.0px\n";
        let hints = dims_at(src).unwrap();
        assert_eq!(hints.len(), 2);
        assert!(hints
            .iter()
            .all(|h| h.dim == "float@snorm" && h.tag == "@snorm"));
        assert_eq!((hints[0].line, hints[1].line), (1, 2));
        // A broken page reports rather than tagging stale spans.
        assert!(dims_at("let = ").is_err());
    }
}
