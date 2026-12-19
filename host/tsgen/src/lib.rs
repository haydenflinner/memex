//! tsgen: eject one Nina (`.mimas`) file to one TypeScript (`.gen.ts`),
//! Svelte 5 component (`.gen.svelte`), or Svelte 5 store (`.gen.svelte.ts`),
//! plus `node:test` cases for every `check` line.
//!
//! The model is ReScript. One source file gives one readable output file in the
//! host language. The output sits beside the app's code, and the app imports it
//! as if a person wrote it. A codebase moves to Nina one file at a time.

pub mod batch;
pub mod cache;
mod checks;
mod emit;
mod names;
mod svelte;
mod ty;

use parse::{
    Attribute, Const, Enum, Function, Impl, Item, ItemKind, Let, Member, Parser, StmtKind, Struct,
    TypeAlias, Use, components::Annotation, lex::Lexer,
};
use shared::Located;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// The three paths, as they are written on the command line. They go into the
/// header comment and the tests' import line, so the output depends on them.
pub struct Paths<'a> {
    pub source: &'a str,
    pub module: &'a str,
    pub tests: Option<&'a str>,
}

pub struct Ejected {
    pub module: String,
    /// The `node:test` file. `None` when no tests path was given.
    pub tests: Option<String>,
}

/// One construct the tool does not eject, at one place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// 1-based line in the source.
    pub line: usize,
    /// 1-based column, counted in characters.
    pub col: usize,
    /// The construct's name: `while loop`, `==`.
    pub construct: String,
    pub why: String,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: cannot eject {}: {}", self.line, self.col, self.construct, self.why)
    }
}

/// What an imported symbol comes from (`module_spec`, `ts_name`, `local_name`, `is_type_only`, `is_default`, `is_namespace`).
#[derive(Debug, Clone)]
pub(crate) struct ImportedSym {
    pub module: String,
    pub ts_name: String,
    pub local_name: String,
    pub is_type: bool,
    pub is_default: bool,
    pub is_namespace: bool,
}

/// What the file (and its `use`d siblings / `@ts(import, ...)` stubs) declares.
#[derive(Default)]
pub(crate) struct Decls {
    pub structs: BTreeMap<String, Struct>,
    pub enums: BTreeMap<String, Enum>,
    pub type_aliases: BTreeMap<String, TypeAlias>,
    pub fns: BTreeMap<String, Function>,
    pub consts: BTreeMap<String, Const>,
    /// `impl Target { fn ... }` methods attached to a local struct (with per-method flags).
    pub impls: BTreeMap<String, Vec<(Function, BTreeSet<String>)>>,
    /// Structs marked `@ts(class)` or `@svelte(store)` that eject as ES classes.
    pub classes: BTreeSet<String>,
    /// Class superclass from `@ts(extends, "Base")`.
    pub class_extends: BTreeMap<String, String>,
    /// Functions marked `@ts(async)` that eject as `async function ...: Promise<T>`.
    pub async_fns: BTreeSet<String>,
    /// Functions marked `@browser` exported in the typed `__memexBrowserRpc` registry.
    pub browser_fns: BTreeSet<String>,
    /// Functions marked `@ts(init)` whose body statements emit directly at top level.
    pub init_fns: BTreeSet<String>,
    /// Top-level bindings marked `@ts(mutable)` (emit `let` instead of `const`).
    pub mutable_consts: BTreeSet<String>,
    /// Ambient JS globals declared with `@ts(global)` or `@ts(global, "jsName")` (no emit, no import).
    pub globals: BTreeMap<String, String>,
    /// Imported or global structs declared with zero fields (opaque FFI types).
    pub extern_structs: BTreeSet<String>,
    /// Items marked `@ts(private)` (emitted without `export`).
    pub private_names: BTreeSet<String>,
    /// Payload-free enums marked `@ts(string_union, ...)` that eject to TS string unions.
    pub string_enums: BTreeMap<String, names::CaseStyle>,
    /// Tagged enums marked `@ts(tag, "kind", snake_case)` with custom discriminator field/casing.
    pub tagged_enums: BTreeMap<String, (String, names::CaseStyle)>,
    /// Struct fields marked optional via `@ts(optional, field1, field2)` on the struct.
    pub optional_fields: BTreeMap<String, BTreeSet<String>>,
    /// Struct fields renamed for TS output via `@ts(rename, nina_name, "tsName")`.
    pub renamed_fields: BTreeMap<String, BTreeMap<String, String>>,
    /// Type aliases with an exact TS type body via `@ts(raw_type, "...")`.
    pub raw_types: BTreeMap<String, String>,
    /// Functions with an exact TS return type (e.g., type predicates `x is Foo`) via `@ts(ret_raw, "...")`.
    pub raw_returns: BTreeMap<String, String>,
    /// Names declared locally in this file (not imported).
    pub local_names: BTreeSet<String>,
    /// Symbols imported from sibling `.mimas` files or `@ts(import, "...")`.
    pub imported: BTreeMap<String, ImportedSym>,
    /// `use "kit" as k;`: the alias `k` and the `kit.gen.ts` module it names.
    /// The kit's items sit in the tables above as `k::name`.
    pub namespaces: BTreeMap<String, String>,
    /// Content digests of sibling `.lina` kits and `js_globals.lina` loaded into `Decls`.
    pub dep_digests: BTreeMap<String, String>,
}

impl Decls {
    pub fn variant_str(&self, enum_name: &str, variant: &str) -> Option<String> {
        let style = *self.string_enums.get(enum_name)?;
        Some(names::format_variant(variant, style))
    }

    pub fn enum_tag_field(&self, enum_name: &str) -> &str {
        self.tagged_enums.get(enum_name).map_or("tag", |(f, _)| f.as_str())
    }

    pub fn enum_tag_value(&self, enum_name: &str, variant: &str) -> String {
        match self.tagged_enums.get(enum_name) {
            Some((_, style)) => names::format_variant(variant, *style),
            None => variant.to_string(),
        }
    }

    /// The declared name a path expression spells: `S` for `S`, and
    /// `k::Op` for `k::Op` when `k` is a `use "kit" as k;` alias.
    pub fn path_name(&self, e: &parse::Expr) -> Option<String> {
        match e.kind() {
            parse::ExprKind::Ident(i) => Some(i.lexeme.clone()),
            parse::ExprKind::Access(parse::Access::DoubleColon { left, right }) => {
                let k = left.as_ident()?;
                self.namespaces.contains_key(&k.lexeme).then(|| format!("{}::{}", k.lexeme, right.lexeme))
            }
            _ => None,
        }
    }

    pub fn impl_method(&self, target: &str, method: &str) -> Option<&Function> {
        self.impls.get(target)?.iter().find(|(f, _)| f.name.lexeme == method).map(|(f, _)| f)
    }
}

/// Parse `@ts(string_union)` or `@ts(string_union, snake_case)` on an enum.
pub(crate) fn string_union_style(attrs: &[Attribute]) -> Option<names::CaseStyle> {
    for attr in attrs {
        if attr.name.lexeme == "ts" && attr.args.first().map(String::as_str) == Some("string_union") {
            let style = attr
                .args
                .get(1)
                .and_then(|s| names::CaseStyle::parse(s))
                .unwrap_or(names::CaseStyle::Snake);
            return Some(style);
        }
    }
    None
}

/// Parse `@ts(tag, "kind")` or `@ts(tag, "kind", snake_case)` on an enum.
pub(crate) fn tag_style(attrs: &[Attribute]) -> Option<(String, names::CaseStyle)> {
    for attr in attrs {
        if attr.name.lexeme == "ts" && attr.args.first().map(String::as_str) == Some("tag") {
            let field = attr.args.get(1)?.clone();
            let style = attr
                .args
                .get(2)
                .and_then(|s| names::CaseStyle::parse(s))
                .unwrap_or(names::CaseStyle::Pascal);
            return Some((field, style));
        }
    }
    None
}

/// Parse `@ts(import, "./path")`, `@ts(import, "./path", "tsName")`,
/// `@ts(default_import, "./Child.svelte")`, or `@ts(ns_import, "three")`.
/// Returns `(spec, alias, is_default, is_namespace)`.
pub(crate) fn ts_import_attr(attrs: &[Attribute]) -> Option<(String, Option<String>, bool, bool)> {
    for attr in attrs {
        if attr.name.lexeme == "ts" {
            match attr.args.first().map(String::as_str) {
                Some("import") => {
                    let spec = attr.args.get(1)?.clone();
                    let alias = attr.args.get(2).cloned();
                    return Some((spec, alias, false, false));
                }
                Some("default_import") => {
                    let spec = attr.args.get(1)?.clone();
                    let alias = attr.args.get(2).cloned();
                    return Some((spec, alias, true, false));
                }
                Some("ns_import") => {
                    let spec = attr.args.get(1)?.clone();
                    let alias = attr.args.get(2).cloned();
                    return Some((spec, alias, false, true));
                }
                _ => {}
            }
        }
    }
    None
}

/// Parse `@ts(optional, f1, f2)` on a struct.
pub(crate) fn ts_optional_fields(attrs: &[Attribute]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for attr in attrs {
        if attr.name.lexeme == "ts" && attr.args.first().map(String::as_str) == Some("optional") {
            for field in attr.args.iter().skip(1) {
                out.insert(field.clone());
            }
        }
    }
    out
}

pub(crate) fn ts_has_flag(attrs: &[Attribute], flag: &str) -> bool {
    attrs.iter().any(|a| a.name.lexeme == "ts" && a.args.first().map(String::as_str) == Some(flag))
}

// r[impl e2e.no-raw-js.browser-rpc]
/// True when an item carries `@ts(browser)` or `@browser` (typed browser RPC entry).
pub(crate) fn is_browser_fn(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.name.lexeme == "browser"
            || (a.name.lexeme == "ts" && a.args.first().map(String::as_str) == Some("browser"))
    })
}

/// Parse `@ts(global)` or `@ts(global, "jsName")`.
pub(crate) fn ts_global_attr(attrs: &[Attribute]) -> Option<Option<String>> {
    for attr in attrs {
        if attr.name.lexeme == "ts" && attr.args.first().map(String::as_str) == Some("global") {
            return Some(attr.args.get(1).cloned());
        }
    }
    None
}

/// Parse `@ts(reexport, "./spec")` or `@ts(reexport, "./spec", "a, b")`.
pub(crate) fn ts_reexport_attr(attrs: &[Attribute]) -> Option<(String, Option<String>)> {
    for attr in attrs {
        if attr.name.lexeme == "ts" && attr.args.first().map(String::as_str) == Some("reexport") {
            let spec = attr.args.get(1)?.clone();
            let names = attr.args.get(2).cloned();
            return Some((spec, names));
        }
    }
    None
}

/// Parse `@ts(rename, nina_name, "tsName")` on a struct (may appear multiple times).
pub(crate) fn ts_renamed_fields(attrs: &[Attribute]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for attr in attrs {
        if attr.name.lexeme == "ts" && attr.args.first().map(String::as_str) == Some("rename") {
            if let (Some(nina), Some(ts)) = (attr.args.get(1), attr.args.get(2)) {
                out.insert(nina.clone(), ts.clone());
            }
        }
    }
    out
}

/// Parse `@ts(field_init, "fieldName")` on an `impl` method.
pub(crate) fn ts_field_init_attr(attrs: &[Attribute]) -> Option<String> {
    for attr in attrs {
        if attr.name.lexeme == "ts" && attr.args.first().map(String::as_str) == Some("field_init") {
            return attr.args.get(1).cloned();
        }
    }
    None
}

/// Parse `@ts(raw_type, "...")` on a type alias.
pub(crate) fn ts_raw_type_attr(attrs: &[Attribute]) -> Option<String> {
    for attr in attrs {
        if attr.name.lexeme == "ts" && attr.args.first().map(String::as_str) == Some("raw_type") {
            return attr.args.get(1).cloned();
        }
    }
    None
}

/// Parse `@ts(ret_raw, "...")` on a function (e.g. TS type predicates `x is Foo`).
pub(crate) fn ts_ret_raw_attr(attrs: &[Attribute]) -> Option<String> {
    for attr in attrs {
        if attr.name.lexeme == "ts" && attr.args.first().map(String::as_str) == Some("ret_raw") {
            return attr.args.get(1).cloned();
        }
    }
    None
}

/// Parse `@ts(extends, "Base")`.
pub(crate) fn ts_extends_attr(attrs: &[Attribute]) -> Option<String> {
    for attr in attrs {
        if attr.name.lexeme == "ts" && attr.args.first().map(String::as_str) == Some("extends") {
            return attr.args.get(1).cloned();
        }
    }
    None
}

/// Parse `@svelte(kind)` attribute on an item.
pub(crate) fn svelte_role(attrs: &[Attribute]) -> Option<&str> {
    for attr in attrs {
        if attr.name.lexeme == "svelte" {
            return attr.args.first().map(String::as_str);
        }
    }
    None
}

pub(crate) fn register_host_use(
    root: &Path,
    u: &parse::HostUse,
    paths: &Paths,
    decls: &mut Decls,
) -> Result<(), String> {
    if matches!(u.name.as_str(), "enum-kit" | "html-kit") {
        return Ok(());
    }
    let Some(imports) = &u.imports else {
        return collect_sibling_decls(root, &u.name, paths, decls);
    };
    // If the specifier resolves to a sibling `.mimas` file, load its real
    // Mimas declarations first so callers get full static types.
    let source_dir = Path::new(paths.source).parent().unwrap_or_else(|| Path::new("."));
    let clean = u.name.strip_suffix(".lina").or_else(|| u.name.strip_suffix(".mimas")).unwrap_or(&u.name);
    let sibling_lina = root.join(source_dir).join(format!("{clean}.lina"));
    let sibling_candidate = if sibling_lina.is_file() { sibling_lina } else { root.join(source_dir).join(format!("{clean}.mimas")) };
    let has_sibling = sibling_candidate.is_file();
    if let (true, parse::HostImports::Default(alias)) = (has_sibling, imports) {
        // `lina run` loads `use "kit" as k;` as `module k;` (`k::name`).
        // The kit's `pub` items come in as `k::name` and eject through
        // `import * as k from "./kit.gen.ts"` (r[impl lina.use.page.as]).
        return collect_sibling_namespace(root, &u.name, &alias.lexeme, paths, decls);
    }
    if has_sibling {
        collect_sibling_decls(root, &u.name, paths, decls)?;
    }
    match imports {
        parse::HostImports::Default(alias) => {
            let local = alias.lexeme.clone();
            decls.extern_structs.insert(local.clone());
            decls.imported.insert(
                local.clone(),
                ImportedSym {
                    module: u.name.clone(),
                    ts_name: local.clone(),
                    local_name: local,
                    is_type: false,
                    is_default: true,
                    is_namespace: false,
                },
            );
        }
        parse::HostImports::Namespace(alias) => {
            let local = alias.lexeme.clone();
            decls.extern_structs.insert(local.clone());
            decls.imported.insert(
                local.clone(),
                ImportedSym {
                    module: u.name.clone(),
                    ts_name: local.clone(),
                    local_name: local,
                    is_type: false,
                    is_default: false,
                    is_namespace: true,
                },
            );
        }
        parse::HostImports::Named(items) => {
            for (orig, alias_opt) in items {
                let ts_name = orig.lexeme.clone();
                let local_name = alias_opt.as_ref().map_or_else(|| ts_name.clone(), |a| a.lexeme.clone());
                if has_sibling && decls.imported.contains_key(&ts_name) {
                    if let Some(alias) = alias_opt {
                        if let Some(existing) = decls.imported.get(&ts_name).cloned() {
                            decls.imported.insert(
                                alias.lexeme.clone(),
                                ImportedSym {
                                    local_name: alias.lexeme.clone(),
                                    ..existing
                                },
                            );
                        }
                    }
                    continue;
                }
                decls.extern_structs.insert(local_name.clone());
                decls.imported.insert(
                    local_name.clone(),
                    ImportedSym {
                        module: u.name.clone(),
                        ts_name,
                        local_name,
                        is_type: false,
                        is_default: false,
                        is_namespace: false,
                    },
                );
            }
        }
    }
    Ok(())
}

fn collect_sibling_decls(root: &Path, use_name: &str, paths: &Paths, decls: &mut Decls) -> Result<(), String> {
    let source_dir = Path::new(paths.source).parent().unwrap_or_else(|| Path::new("."));
    let clean = use_name.strip_suffix(".lina").or_else(|| use_name.strip_suffix(".mimas")).unwrap_or(use_name);
    let cand_lina = root.join(source_dir).join(format!("{clean}.lina"));
    let candidate = if cand_lina.is_file() { cand_lina } else { root.join(source_dir).join(format!("{clean}.mimas")) };
    let src = std::fs::read_to_string(&candidate)
        .map_err(|_| format!("sibling file `{}` was not found", candidate.display()))?;
    let (ast, errors) = parse::keep_spreads(|| Parser::new(Lexer::new(&src, 0, candidate.to_string_lossy().into_owned())).into_ast());
    if let Some(err) = errors.first() {
        return Err(format!("sibling `{}` did not parse: {err}", candidate.display()));
    }
    let spec = kit_module_spec(paths, use_name, clean)?;
    decls.dep_digests.insert(
        format!("sib:{spec}"),
        cache::cache_key_from_parts(&src, "", &[]),
    );
    for stmt in ast.own_stmts() {
        let StmtKind::Item(item) = stmt.kind() else { continue };
        register_item_decl(item, decls, Some(&spec));
    }
    Ok(())
}

/// The import specifier, from `paths.module`, of the module the kit
/// `use "<use_name>"` ejects to. `clean` is `use_name` without `.lina`.
///
/// A kit under one of the batch roots lands where `tsgen sync` puts it
/// (`host/web/memex/x.lina` is `host/web/src/x.gen.ts`), so a component
/// reaches a rule kit with `../memex/x`. Any other kit is placed the way
/// the importer itself is: the importer's folder swap (`rules/` to `src/`)
/// applied to the kit's path. A kit outside the importer's source tree has
/// no known place, and the `use` is refused: a guessed `./x.gen.ts` would
/// compile and fail at load time. r[impl tsgen.use.cross-folder]
pub(crate) fn kit_module_spec(
    paths: &Paths,
    use_name: &str,
    clean: &str,
) -> Result<String, String> {
    let source_dir = paths.source.rsplit_once(['/', '\\']).map_or("", |(d, _)| d);
    let kit = names::normalize(&format!("{source_dir}/{clean}"));
    let kit_path = kit.join("/");
    if let Some(module) = batch::rule_module_for(&format!("{kit_path}.lina")) {
        return Ok(names::relative_import(paths.module, &module));
    }
    let strip_src = |p: &str| -> String {
        let p = p
            .strip_suffix(".lina")
            .or_else(|| p.strip_suffix(".mimas"))
            .unwrap_or(p);
        p.strip_suffix(".svelte")
            .or_else(|| p.strip_suffix(".test"))
            .unwrap_or(p)
            .to_string()
    };
    let strip_out = |p: &str| -> String {
        [
            ".gen.svelte.ts",
            ".gen.svelte",
            ".gen.test.ts",
            ".gen.ts",
            ".ts",
        ]
        .iter()
        .find_map(|ext| p.strip_suffix(ext))
        .unwrap_or(p)
        .to_string()
    };
    let mut src_dirs = names::normalize(&strip_src(paths.source));
    let mut out_dirs = names::normalize(&strip_out(paths.module));
    src_dirs.pop();
    out_dirs.pop();
    // The folders both paths end with are the part the swap keeps.
    let kept = src_dirs
        .iter()
        .rev()
        .zip(out_dirs.iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let src_root = &src_dirs[..src_dirs.len() - kept];
    let out_root = &out_dirs[..out_dirs.len() - kept];
    if kit.len() > src_root.len() && kit[..src_root.len()] == *src_root {
        let mut target: Vec<String> = out_root.to_vec();
        target.extend(kit[src_root.len()..].iter().cloned());
        let target = target.join("/");
        let target = match target.strip_suffix(".svelte") {
            Some(stem) => format!("{stem}.gen.svelte.ts"),
            None => format!("{target}.gen.ts"),
        };
        return Ok(names::relative_import(paths.module, &target));
    }
    let root = if src_root.is_empty() {
        ".".to_string()
    } else {
        src_root.join("/")
    };
    Err(format!(
        "`use \"{use_name}\"` reads `{kit_path}.lina`, outside `{root}/`, the folder this file ejects from, so tsgen cannot tell where that kit's `.gen.ts` lands; \
         move the kit under `{root}/` or `host/web/memex/`, or import the ejected module by path with `use \"<path>.gen\"::name`"
    ))
}

/// The shared stub file of ambient JS globals, from the repository root.
pub const JS_GLOBALS: &str = "host/web/memex/js-globals.lina";

/// The `JS_GLOBALS` file above `source`: the first ancestor of `root/source`
/// that holds it. A tree without one (a test's temp dir) preloads nothing.
fn js_globals_file(root: &Path, source: &str) -> Option<PathBuf> {
    let start = std::path::absolute(root.join(source)).ok()?;
    start.ancestors().skip(1).map(|dir| dir.join(JS_GLOBALS)).find(|p| p.is_file())
}

thread_local! {
    /// The parsed `@ts(global)` items of the last `JS_GLOBALS` file read.
    static JS_GLOBAL_ITEMS: RefCell<Option<(PathBuf, Rc<Vec<Item>>)>> = const { RefCell::new(None) };
}

fn js_global_items(file: &Path) -> Rc<Vec<Item>> {
    JS_GLOBAL_ITEMS.with(|cell| {
        if let Some((p, items)) = cell.borrow().as_ref()
            && p == file
        {
            return items.clone();
        }
        let src = std::fs::read_to_string(file).unwrap_or_default();
        let (ast, _errors) = parse::keep_spreads(|| Parser::new(Lexer::new(&src, 0, file.to_string_lossy().into_owned())).into_ast());
        let items: Vec<Item> = ast
            .own_stmts()
            .iter()
            .filter_map(|stmt| match stmt.kind() {
                StmtKind::Item(item) if ts_global_attr(item.attrs()).is_some() => Some(item.clone()),
                _ => None,
            })
            .collect();
        let items = Rc::new(items);
        *cell.borrow_mut() = Some((file.to_path_buf(), items.clone()));
        items
    })
}

/// The name a global stub declares: `struct X {}` or `const x: JsAny = null;`.
fn stub_name(item: &Item) -> Option<&str> {
    match item.kind() {
        ItemKind::Struct(s) => Some(s.name.lexeme.as_str()),
        ItemKind::Const(c) => c.left.as_ident().map(|i| i.lexeme.as_str()),
        ItemKind::Function(f) => Some(f.name.lexeme.as_str()),
        ItemKind::TypeAlias(t) => Some(t.name.lexeme.as_str()),
        _ => None,
    }
}

/// Every name `src` spells as a bare identifier: not a field after `.`.
fn bare_idents(src: &str) -> BTreeSet<&str> {
    let mut out = BTreeSet::new();
    let mut after_dot = false;
    for tok in Lexer::new(src, 0, String::new()) {
        if let parse::lex::TokKind::Ident(name) = tok.kind
            && !after_dot
        {
            out.insert(name);
        }
        after_dot = matches!(tok.kind, parse::lex::TokKind::Dot);
    }
    out
}

impl Decls {
    /// Whether this module already declares, imports or aliases `name`.
    fn declares(&self, name: &str) -> bool {
        self.structs.contains_key(name)
            || self.enums.contains_key(name)
            || self.type_aliases.contains_key(name)
            || self.fns.contains_key(name)
            || self.consts.contains_key(name)
            || self.imported.contains_key(name)
            || self.globals.contains_key(name)
            || self.namespaces.contains_key(name)
    }
}

/// Registers each `JS_GLOBALS` stub that `src` names and does not declare
/// itself, so a module calls `setTimeout` or `Math` with no stub of its own.
/// A module that declares the name (a stub of another form, or its own
/// item) keeps its declaration.
pub(crate) fn preload_js_globals(root: &Path, src: &str, paths: &Paths, decls: &mut Decls) {
    if paths.source.ends_with(JS_GLOBALS) {
        return;
    }
    let Some(file) = js_globals_file(root, paths.source) else { return };
    if let Ok(raw) = std::fs::read_to_string(&file) {
        decls.dep_digests.insert(
            "js_globals".to_string(),
            cache::cache_key_from_parts(&raw, "", &[]),
        );
    }
    let items = js_global_items(&file);
    if items.is_empty() {
        return;
    }
    let named = bare_idents(src);
    for item in items.iter() {
        let Some(name) = stub_name(item) else { continue };
        if named.contains(name) && !decls.declares(name) {
            register_item_decl(item, decls, None);
        }
    }
}

/// Register the `pub` items of the sibling kit `use_name` under
/// `alias::name`. Bare names in their signatures that the kit declares
/// become `alias::name` too, so a field or return type resolves to the
/// kit's own type and not to a same-named type of this file.
fn collect_sibling_namespace(root: &Path, use_name: &str, alias: &str, paths: &Paths, decls: &mut Decls) -> Result<(), String> {
    let source_dir = Path::new(paths.source).parent().unwrap_or_else(|| Path::new("."));
    let clean = use_name.strip_suffix(".lina").or_else(|| use_name.strip_suffix(".mimas")).unwrap_or(use_name);
    let cand_lina = root.join(source_dir).join(format!("{clean}.lina"));
    let candidate = if cand_lina.is_file() { cand_lina } else { root.join(source_dir).join(format!("{clean}.mimas")) };
    let src = std::fs::read_to_string(&candidate)
        .map_err(|_| format!("sibling file `{}` was not found", candidate.display()))?;
    let (ast, errors) = parse::keep_spreads(|| Parser::new(Lexer::new(&src, 0, candidate.to_string_lossy().into_owned())).into_ast());
    if let Some(err) = errors.first() {
        return Err(format!("sibling `{}` did not parse: {err}", candidate.display()));
    }
    let spec = kit_module_spec(paths, use_name, clean)?;
    decls.dep_digests.insert(
        format!("ns:{alias}:{spec}"),
        cache::cache_key_from_parts(&src, "", &[]),
    );
    let mut kit_types: BTreeSet<String> = BTreeSet::new();
    for stmt in ast.own_stmts() {
        let StmtKind::Item(item) = stmt.kind() else { continue };
        match item.kind() {
            ItemKind::Struct(s) => {
                kit_types.insert(s.name.lexeme.clone());
            }
            ItemKind::Enum(e) => {
                kit_types.insert(e.head.lexeme.clone());
            }
            ItemKind::TypeAlias(t) => {
                kit_types.insert(t.name.lexeme.clone());
            }
            _ => {}
        }
    }
    let mut kit = Decls::default();
    for stmt in ast.own_stmts() {
        let StmtKind::Item(item) = stmt.kind() else { continue };
        if item.public() {
            register_item_decl(item, &mut kit, Some(&spec));
        }
    }
    let q = |n: &str| format!("{alias}::{n}");
    let fix = |a: &mut Annotation| qualify_annotation(a, alias, &kit_types);
    for (n, mut st) in std::mem::take(&mut kit.structs) {
        st.fields.iter_mut().for_each(|f| fix(&mut f.annotation));
        decls.structs.insert(q(&n), st);
    }
    for (n, mut en) in std::mem::take(&mut kit.enums) {
        for (_, m) in &mut en.members {
            match m {
                Member::Tuple(ps) => ps.iter_mut().for_each(fix),
                Member::Struct(fs) => fs.iter_mut().for_each(|f| fix(&mut f.annotation)),
            }
        }
        decls.enums.insert(q(&n), en);
    }
    for (n, mut ta) in std::mem::take(&mut kit.type_aliases) {
        fix(&mut ta.annotation);
        decls.type_aliases.insert(q(&n), ta);
    }
    for (n, mut f) in std::mem::take(&mut kit.fns) {
        f.parameters.iter_mut().filter_map(|b| b.annotation.as_mut()).for_each(fix);
        if let Some(r) = f.return_type.as_mut() {
            fix(r);
        }
        decls.fns.insert(q(&n), f);
    }
    for (n, mut c) in std::mem::take(&mut kit.consts) {
        if let Some(a) = c.annotation.as_mut() {
            fix(a);
        }
        decls.consts.insert(q(&n), c);
    }
    for (n, v) in std::mem::take(&mut kit.string_enums) {
        decls.string_enums.insert(q(&n), v);
    }
    for (n, v) in std::mem::take(&mut kit.tagged_enums) {
        decls.tagged_enums.insert(q(&n), v);
    }
    for (n, v) in std::mem::take(&mut kit.optional_fields) {
        decls.optional_fields.insert(q(&n), v);
    }
    for (n, v) in std::mem::take(&mut kit.renamed_fields) {
        decls.renamed_fields.insert(q(&n), v);
    }
    for (n, v) in std::mem::take(&mut kit.raw_returns) {
        decls.raw_returns.insert(q(&n), v);
    }
    for n in std::mem::take(&mut kit.async_fns) {
        decls.async_fns.insert(q(&n));
    }
    for n in std::mem::take(&mut kit.classes) {
        decls.classes.insert(q(&n));
    }
    decls.namespaces.insert(alias.to_string(), spec);
    Ok(())
}

/// Rewrite each bare type name of `kit` in `a` to `alias::name`.
fn qualify_annotation(a: &mut Annotation, alias: &str, kit: &BTreeSet<String>) {
    let go = |x: &mut Annotation| qualify_annotation(x, alias, kit);
    match a {
        Annotation::Ty(name) if kit.contains(&name.lexeme) => name.lexeme = format!("{alias}::{}", name.lexeme),
        Annotation::Applied(path, args) => {
            if let [head] = path.as_mut_slice() {
                if kit.contains(&head.lexeme) {
                    head.lexeme = format!("{alias}::{}", head.lexeme);
                }
            }
            args.iter_mut().for_each(go);
        }
        Annotation::Option(x)
        | Annotation::Result(x)
        | Annotation::Dictionary(x)
        | Annotation::Array(x, _)
        | Annotation::Inout(_, x)
        | Annotation::Graded(x, _, _) => go(x),
        Annotation::Map(k, v, _) | Annotation::Difference(k, v) => {
            go(k);
            go(v);
        }
        Annotation::Tuple(xs) | Annotation::Union(xs) => xs.iter_mut().for_each(go),
        Annotation::Function(ps, r) => {
            ps.iter_mut().for_each(go);
            go(r);
        }
        _ => {}
    }
}

pub(crate) fn register_item_decl(item: &Item, decls: &mut Decls, from_sibling: Option<&str>) {
    if ts_reexport_attr(item.attrs()).is_some() {
        return;
    }
    let foreign = ts_import_attr(item.attrs());
    let global_attr = ts_global_attr(item.attrs());
    let is_priv = ts_has_flag(item.attrs(), "private");
    if from_sibling.is_some() && (is_priv || global_attr.is_some()) {
        return;
    }
    match item.kind() {
        ItemKind::Struct(s) => {
            let name = s.name.lexeme.clone();
            let opts = ts_optional_fields(item.attrs());
            if !opts.is_empty() {
                decls.optional_fields.insert(name.clone(), opts);
            }
            let rens = ts_renamed_fields(item.attrs());
            if !rens.is_empty() {
                decls.renamed_fields.insert(name.clone(), rens);
            }
            if ts_has_flag(item.attrs(), "class") || svelte_role(item.attrs()) == Some("store") {
                decls.classes.insert(name.clone());
            }
            if let Some(base) = ts_extends_attr(item.attrs()) {
                decls.class_extends.insert(name.clone(), base);
            }
            if is_priv && from_sibling.is_none() {
                decls.private_names.insert(name.clone());
            }
            if (foreign.is_some() || global_attr.is_some()) && s.fields.is_empty() {
                decls.extern_structs.insert(name.clone());
            }
            decls.structs.insert(name.clone(), s.clone());
            let is_val_class = decls.classes.contains(&name);
            if let Some(js_alias) = global_attr {
                decls.globals.insert(name.clone(), js_alias.unwrap_or(name));
            } else if let Some((spec, alias, is_default, is_namespace)) = foreign {
                decls.imported.insert(
                    name.clone(),
                    ImportedSym { module: spec, ts_name: alias.unwrap_or_else(|| name.clone()), local_name: name, is_type: !is_val_class && !is_default && !is_namespace, is_default, is_namespace },
                );
            } else if let Some(spec) = from_sibling {
                decls.imported.insert(
                    name.clone(),
                    ImportedSym { module: spec.to_string(), ts_name: name.clone(), local_name: name, is_type: !is_val_class, is_default: false, is_namespace: false },
                );
            } else {
                decls.local_names.insert(name);
            }
        }
        ItemKind::Enum(e) => {
            let name = e.head.lexeme.clone();
            if let Some(style) = string_union_style(item.attrs()) {
                decls.string_enums.insert(name.clone(), style);
            }
            if let Some(tag_cfg) = tag_style(item.attrs()) {
                decls.tagged_enums.insert(name.clone(), tag_cfg);
            }
            if is_priv && from_sibling.is_none() {
                decls.private_names.insert(name.clone());
            }
            decls.enums.insert(name.clone(), e.clone());
            if let Some(js_alias) = global_attr {
                decls.globals.insert(name.clone(), js_alias.unwrap_or(name));
            } else if let Some((spec, alias, is_default, is_namespace)) = foreign {
                decls.imported.insert(
                    name.clone(),
                    ImportedSym { module: spec, ts_name: alias.unwrap_or_else(|| name.clone()), local_name: name, is_type: true, is_default, is_namespace },
                );
            } else if let Some(spec) = from_sibling {
                decls.imported.insert(
                    name.clone(),
                    ImportedSym { module: spec.to_string(), ts_name: name.clone(), local_name: name, is_type: true, is_default: false, is_namespace: false },
                );
            } else {
                decls.local_names.insert(name);
            }
        }
        ItemKind::TypeAlias(ta) => {
            let name = ta.name.lexeme.clone();
            if let Some(raw) = ts_raw_type_attr(item.attrs()) {
                decls.raw_types.insert(name.clone(), raw);
            }
            if is_priv && from_sibling.is_none() {
                decls.private_names.insert(name.clone());
            }
            decls.type_aliases.insert(name.clone(), ta.clone());
            if let Some(js_alias) = global_attr {
                decls.globals.insert(name.clone(), js_alias.unwrap_or(name));
            } else if let Some((spec, alias, is_default, is_namespace)) = foreign {
                decls.imported.insert(
                    name.clone(),
                    ImportedSym { module: spec, ts_name: alias.unwrap_or_else(|| name.clone()), local_name: name, is_type: true, is_default, is_namespace },
                );
            } else if let Some(spec) = from_sibling {
                decls.imported.insert(
                    name.clone(),
                    ImportedSym { module: spec.to_string(), ts_name: name.clone(), local_name: name, is_type: true, is_default: false, is_namespace: false },
                );
            } else {
                decls.local_names.insert(name);
            }
        }
        ItemKind::Function(f) => {
            let name = f.name.lexeme.clone();
            if ts_has_flag(item.attrs(), "init") {
                decls.init_fns.insert(name);
                return;
            }
            if ts_has_flag(item.attrs(), "async") {
                decls.async_fns.insert(name.clone());
            }
            if is_browser_fn(item.attrs()) {
                decls.browser_fns.insert(name.clone());
            }
            if let Some(rr) = ts_ret_raw_attr(item.attrs()) {
                decls.raw_returns.insert(name.clone(), rr);
            }
            if is_priv && from_sibling.is_none() {
                decls.private_names.insert(name.clone());
            }
            decls.fns.insert(name.clone(), f.clone());
            if let Some(js_alias) = global_attr {
                decls.globals.insert(name.clone(), js_alias.unwrap_or_else(|| names::camel(&name)));
            } else if let Some((spec, alias, is_default, is_namespace)) = foreign {
                let local_ts = if is_default || is_namespace { name.clone() } else { names::camel(&name) };
                let ts_name = alias.unwrap_or_else(|| local_ts.clone());
                decls.imported.insert(name, ImportedSym { module: spec, ts_name, local_name: local_ts, is_type: false, is_default, is_namespace });
            } else if let Some(spec) = from_sibling {
                let c = names::camel(&name);
                decls.imported.insert(
                    name,
                    ImportedSym { module: spec.to_string(), ts_name: c.clone(), local_name: c, is_type: false, is_default: false, is_namespace: false },
                );
            } else {
                decls.local_names.insert(name);
            }
        }
        ItemKind::Const(c) => {
            if let Some(ident) = c.left.as_ident() {
                let name = ident.lexeme.clone();
                if ts_has_flag(item.attrs(), "mutable") {
                    decls.mutable_consts.insert(name.clone());
                }
                if is_priv && from_sibling.is_none() {
                    decls.private_names.insert(name.clone());
                }
                decls.consts.insert(name.clone(), c.clone());
                if let Some(js_alias) = global_attr {
                    decls.globals.insert(name.clone(), js_alias.unwrap_or(name));
                } else if let Some((spec, alias, is_default, is_namespace)) = foreign {
                    let local_ts = if is_default || is_namespace { name.clone() } else { names::camel(&name) };
                    let ts_name = alias.unwrap_or_else(|| local_ts.clone());
                    decls.imported.insert(name, ImportedSym { module: spec, ts_name, local_name: local_ts, is_type: false, is_default, is_namespace });
                } else if let Some(spec) = from_sibling {
                    let c = names::camel(&name);
                    decls.imported.insert(
                        name,
                        ImportedSym { module: spec.to_string(), ts_name: c.clone(), local_name: c, is_type: false, is_default: false, is_namespace: false },
                    );
                } else {
                    decls.local_names.insert(name);
                }
            }
        }
        ItemKind::Impl(imp) => {
            register_impl_decl(imp, decls);
        }
        _ => {}
    }
}

fn register_impl_decl(imp: &Impl, decls: &mut Decls) {
    if imp.pact.is_some() || imp.shape.is_some() {
        return;
    }
    let target = imp.target.lexeme.clone();
    let entry = decls.impls.entry(target).or_default();
    for item in &imp.items {
        if let ItemKind::Function(f) = item.kind() {
            let key = format!("{}::{}", imp.target.lexeme, f.name.lexeme);
            let mut flags = BTreeSet::new();
            for flag in ["async", "static", "get", "set", "private", "constructor"] {
                if ts_has_flag(item.attrs(), flag) {
                    flags.insert(flag.to_string());
                }
            }
            if let Some(fi) = ts_field_init_attr(item.attrs()) {
                flags.insert(format!("field_init:{fi}"));
            }
            for attr in item.attrs() {
                if attr.name.lexeme == "ts" && attr.args.first().map(String::as_str) == Some("rename") {
                    if let Some(ts_name) = attr.args.get(1) {
                        flags.insert(format!("rename:{ts_name}"));
                    }
                }
            }
            if flags.contains("async") {
                decls.async_fns.insert(key);
            }
            entry.push((f.clone(), flags));
        }
    }
}

/// Eject `src` to TypeScript (`.gen.ts`). All refusals come back together, in source order.
pub fn eject(src: &str, paths: &Paths) -> Result<Ejected, Vec<Refusal>> {
    eject_in(Path::new("."), src, paths)
}

/// Same as `eject`, resolving sibling `use "..."` files relative to `root`.
pub fn eject_in(root: &Path, src: &str, paths: &Paths) -> Result<Ejected, Vec<Refusal>> {
    eject_any(root, src, paths, false, None, None)
}

/// Same as `eject_in`, reusing per-function emitted chunks from `fn_cache`.
pub fn eject_in_cached(
    root: &Path,
    src: &str,
    paths: &Paths,
    fn_cache: &mut cache::ChunkCache,
) -> Result<Ejected, Vec<Refusal>> {
    eject_any(root, src, paths, false, None, Some(fn_cache))
}

/// Eject a tests-only file (`host/web/checks/x.test.lina`) to one
/// `node:test` file, written at `paths.module`. The file has no module
/// of its own: its functions, fixtures, `@ts(import, ..)` imports and
/// checks all go into the tests file. Import specifiers are written
/// relative to the tests file.
pub fn eject_tests_in(root: &Path, src: &str, paths: &Paths) -> Result<Ejected, Vec<Refusal>> {
    eject_any(root, src, paths, true, None, None)
}

/// r[impl page.live-image]
/// A browser module only sees the ambient stubs supplied by the caller.
/// TypeScript's transpileModule erases types before the browser imports it.
pub fn eject_live(path: &str, src: &str, globals: &str) -> Result<String, Vec<Refusal>> {
    let paths = Paths { source: path, module: "live.ts", tests: None };
    eject_any(Path::new(""), src, &paths, false, Some(globals), None).map(|e| e.module)
}

fn decls_context_key(src: &str, paths: &Paths, own: &[parse::Stmt], decls: &Decls) -> String {
    use std::fmt::Write as _;
    let mut ctx = String::new();
    let _ = writeln!(ctx, "v3|{}|{}", paths.source, paths.module);
    for stmt in own {
        let StmtKind::Item(item) = stmt.kind() else {
            continue;
        };
        let sp = item.span();
        if sp.end() > src.len() {
            continue;
        }
        match item.kind() {
            ItemKind::Tests(_) => {}
            ItemKind::Function(f) => {
                // Hash attrs + signature header without body bytes or NodeIds so
                // editing one function body keeps sibling functions cached.
                let head_end = f.body.span().start().min(sp.end()).max(sp.start());
                let _ = writeln!(ctx, "FHEAD|{}", &src[sp.start()..head_end]);
            }
            _ => {
                let _ = writeln!(ctx, "OWN|{}", &src[sp.start()..sp.end()]);
            }
        }
    }
    for (k, d) in &decls.dep_digests {
        let _ = writeln!(ctx, "DEP|{k}|{d}");
    }
    for (k, imp) in &decls.imported {
        let _ = writeln!(
            ctx,
            "I|{k}|{}|{}|{}|{}|{}|{}",
            imp.module, imp.ts_name, imp.local_name, imp.is_type, imp.is_default, imp.is_namespace
        );
    }
    for (a, s) in &decls.namespaces {
        let _ = writeln!(ctx, "NS|{a}|{s}");
    }
    for (k, v) in &decls.globals {
        let _ = writeln!(ctx, "G|{k}|{v}");
    }
    for n in &decls.classes {
        let _ = writeln!(ctx, "CL|{n}");
    }
    for (k, v) in &decls.class_extends {
        let _ = writeln!(ctx, "CE|{k}|{v}");
    }
    for n in &decls.async_fns {
        let _ = writeln!(ctx, "AS|{n}");
    }
    for n in &decls.browser_fns {
        let _ = writeln!(ctx, "BR|{n}");
    }
    for n in &decls.init_fns {
        let _ = writeln!(ctx, "IN|{n}");
    }
    for n in &decls.mutable_consts {
        let _ = writeln!(ctx, "MC|{n}");
    }
    for n in &decls.extern_structs {
        let _ = writeln!(ctx, "ES|{n}");
    }
    for n in &decls.private_names {
        let _ = writeln!(ctx, "PR|{n}");
    }
    for (k, v) in &decls.string_enums {
        let _ = writeln!(ctx, "SE|{k}|{v:?}");
    }
    for (k, (f, s)) in &decls.tagged_enums {
        let _ = writeln!(ctx, "TE|{k}|{f}|{s:?}");
    }
    for (k, v) in &decls.optional_fields {
        let _ = writeln!(ctx, "OF|{k}|{v:?}");
    }
    for (k, v) in &decls.renamed_fields {
        let _ = writeln!(ctx, "RF|{k}|{v:?}");
    }
    for (k, v) in &decls.raw_types {
        let _ = writeln!(ctx, "RT|{k}|{v}");
    }
    for (k, v) in &decls.raw_returns {
        let _ = writeln!(ctx, "RR|{k}|{v}");
    }
    for n in &decls.local_names {
        let _ = writeln!(ctx, "LN|{n}");
    }
    cache::cache_key_from_parts(&ctx, "", &[])
}

fn eject_any(
    root: &Path,
    src: &str,
    paths: &Paths,
    test_only: bool,
    ambient: Option<&str>,
    fn_cache: Option<&mut cache::ChunkCache>,
) -> Result<Ejected, Vec<Refusal>> {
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
        let StmtKind::Item(item) = stmt.kind() else { continue };
        if let ItemKind::Use(Use::Host(u)) = item.kind() {
            if ambient.is_some() {
                use_errors.push((item.span().start(), "live modules require explicit @ts imports".into()));
            } else if let Err(why) = register_host_use(root, u, paths, &mut decls) {
                use_errors.push((item.span().start(), why));
            }
        } else {
            register_item_decl(item, &mut decls, None);
        }
    }
    if let Some(globals) = ambient {
        let (stubs, _) = parse::keep_spreads(|| Parser::new(Lexer::new(globals, 0, JS_GLOBALS.to_string())).into_ast());
        let named = bare_idents(src);
        for stmt in stubs.own_stmts() {
            if let StmtKind::Item(item) = stmt.kind()
                && ts_global_attr(item.attrs()).is_some()
                && let Some(name) = stub_name(item)
                && named.contains(name) && !decls.declares(name)
            {
                register_item_decl(item, &mut decls, None);
            }
        }
    } else {
        preload_js_globals(root, src, paths, &mut decls);
    }

    let mut g = emit::Gen::new(src, &lines, &decls);
    g.live_hooks = ambient.is_none() && !test_only && paths.source.starts_with("host/web/memex/")
        && !paths.source.ends_with(".svelte.lina") && !paths.source.ends_with("/liveimage.lina");
    if let Some(cache) = fn_cache
        && !test_only
        && cache::enabled()
    {
        let ctx_key = decls_context_key(src, paths, own, &decls);
        for stmt in own {
            if let StmtKind::Item(item) = stmt.kind()
                && let ItemKind::Function(f) = item.kind()
                && ts_import_attr(item.attrs()).is_none()
                && ts_global_attr(item.attrs()).is_none()
                && ts_reexport_attr(item.attrs()).is_none()
            {
                let sp = item.span();
                if sp.end() <= src.len() {
                    let fn_src = &src[sp.start()..sp.end()];
                    let key = cache::cache_key_from_parts(&ctx_key, fn_src, &[&f.name.lexeme]);
                    g.codegen_keys.insert(f.name.lexeme.clone(), key);
                }
            }
        }
        g.fn_cache = Some(cache);
    }
    for (at, why) in use_errors {
        g.refuse(at, "use", &why);
    }

    let mut items: Vec<String> = Vec::new();
    let mut fixture_lets: Vec<&Let> = Vec::new();
    let mut test_stmts: Vec<&parse::TestCase> = Vec::new();
    let has_checks = own.iter().any(|s| matches!(s.kind(), StmtKind::Item(it) if matches!(it.kind(), ItemKind::Tests(_))));

    for stmt in own {
        match stmt.kind() {
            StmtKind::Item(item) => match item.kind() {
                ItemKind::Tests(tests) => {
                    for case in &tests.cases {
                        test_stmts.push(case);
                    }
                }
                ItemKind::Use(Use::Host(_)) => {}
                _ if ts_import_attr(item.attrs()).is_some() || ts_global_attr(item.attrs()).is_some() => {}
                _ if ts_reexport_attr(item.attrs()).is_some() => {
                    if let Some((spec, list)) = ts_reexport_attr(item.attrs()) {
                        let line = match (spec.is_empty(), list) {
                            (true, Some(names_list)) if !names_list.trim().is_empty() => {
                                format!("export {{ {} }};", names_list.trim())
                            }
                            (false, Some(names_list)) if !names_list.trim().is_empty() => {
                                format!("export {{ {} }} from {};", names_list.trim(), names::quote(&spec))
                            }
                            (false, _) => format!("export * from {};", names::quote(&spec)),
                            (true, _) => String::new(),
                        };
                        if !line.is_empty() {
                            items.push(line);
                        }
                    }
                }
                _ => {
                    let text = g.item(item);
                    if !text.is_empty() {
                        items.push(text);
                    }
                }
            },
            StmtKind::Let(l) if paths.tests.is_some() || has_checks || test_only => {
                fixture_lets.push(l);
            }
            other => {
                let what = format!("top-level {}", emit::stmt_name(other));
                g.refuse(stmt.span().start(), what, "the top level holds struct, enum, type, const, fn, impl, use and check only");
            }
        }
    }

    // Emit test fixtures and check cases in a dedicated fixture scope.
    let mut fixture_lines: Vec<String> = Vec::new();
    let mut cases: Vec<String> = Vec::new();
    if !fixture_lets.is_empty() || !test_stmts.is_empty() {
        g.in_check = true;
        g.push_scope();
        for l in &fixture_lets {
            let at = l.left.span().start();
            let stmt_lines = g.emit_let_fixture(l, at);
            fixture_lines.extend(stmt_lines);
        }
        g.in_check = false;
        for case in &test_stmts {
            cases.push(checks::case(&mut g, case));
        }
        g.pop_scope();
    }

    g.check_module_names();
    if (paths.tests.is_some() || test_only) && cases.is_empty() {
        g.refuse(0, "file with no checks", "the tests file would prove nothing; add check lines or drop --tests");
    }

    if test_only {
        let import_lines = g.emit_all_imports();
        let mut tblocks = vec![header_tests_only(paths), checks::imports(&g, "")];
        if let Some(fh) = lines.file_header(src) {
            tblocks.push(fh);
        }
        if !import_lines.is_empty() {
            tblocks.push(import_lines.join("\n"));
        }
        tblocks.extend(items);
        if !fixture_lines.is_empty() {
            tblocks.push(fixture_lines.join("\n"));
        }
        tblocks.extend(cases);
        let module = tblocks.join("\n\n") + "\n";
        let refusals = g.into_refusals();
        return if refusals.is_empty() { Ok(Ejected { module, tests: None }) } else { Err(refusals) };
    }

    let import_lines = g.emit_imports();
    let mut blocks = vec![header(paths, HeaderKind::Ts)];
    if let Some(fh) = lines.file_header(src) {
        blocks.push(fh);
    }
    if ambient.is_some() {
        let names = g.bindings();
        blocks.push(format!("const {{ {names} }} = (globalThis as any).__memexLive[{}].bindings();", names::quote(paths.source)));
    } else if !import_lines.is_empty() {
        blocks.push(import_lines.join("\n"));
    }
    if !g.hooks.is_empty() {
        let key = names::quote(paths.source);
        let vars = g.bindings();
        let hooks = &g.hooks;
        // var permits calls through an import cycle before registration.
        blocks.push(format!(
            "var __liveSlot: any = typeof window === 'undefined' ? null : \
             (((globalThis as any).__memexLive ??= Object.create(null))[{key}] ??= {{}});\n\
             if (__liveSlot) {{\n    Object.assign(__liveSlot, {{ bindings: () => ({{ {vars} }}), hooks: {hooks:?} }});\n    \
             if (__liveSlot.ready) queueMicrotask(__liveSlot.ready);\n}}"
        ));
    }
    let mut browser_entries: Vec<(String, String, String)> = Vec::new();
    let has_export = items.iter().any(|it| it.lines().any(|l| l.starts_with("export ")));
    for stmt in own {
        if let StmtKind::Item(item) = stmt.kind()
            && let ItemKind::Function(f) = item.kind()
            && is_browser_fn(item.attrs())
            && ts_import_attr(item.attrs()).is_none()
            && ts_global_attr(item.attrs()).is_none()
        {
            let sp = item.span();
            let fn_src = if sp.end() <= src.len() { &src[sp.start()..sp.end()] } else { "" };
            let name = f.name.lexeme.clone();
            let ts_name = names::camel(&name);
            let hash = cache::cache_key_from_parts(paths.source, fn_src, &[&name]);
            browser_entries.push((name, ts_name, hash));
        }
    }
    blocks.extend(items);
    if !browser_entries.is_empty() {
        let mut reg = String::from(
            "export interface __MemexBrowserRpcEntry {\n    hash: string;\n    fn: (...args: any[]) => unknown;\n}\n\nexport const __memexBrowserRpc: Record<string, __MemexBrowserRpcEntry> = {\n",
        );
        for (name, ts_name, hash) in &browser_entries {
            let key = names::quote(name);
            let h = names::quote(hash);
            reg.push_str(&format!(
                "    {key}: {{ hash: {h}, fn: (...args) => {ts_name}(...(args as Parameters<typeof {ts_name}>)) }},\n"
            ));
        }
        reg.push_str(
            "};\nif (typeof globalThis !== 'undefined') {\n    const __rpc = ((globalThis as any).__memexBrowserRpc ??= Object.create(null));\n    Object.assign(__rpc, __memexBrowserRpc);\n}",
        );
        blocks.push(reg);
    } else if !has_export && import_lines.is_empty() {
        blocks.push("export {};".into());
    }
    let module = blocks.join("\n\n") + "\n";

    let tests = paths.tests.map(|tests_path| {
        let import = checks::imports(&g, &names::relative_import(tests_path, paths.module));
        let mut tblocks = vec![header(paths, HeaderKind::Ts), import];
        let check_imports = g.emit_check_imports(|spec| respec(spec, paths.module, tests_path));
        if !check_imports.is_empty() {
            tblocks.push(check_imports.join("\n"));
        }
        if !fixture_lines.is_empty() {
            tblocks.push(fixture_lines.join("\n"));
        }
        tblocks.extend(cases);
        tblocks.join("\n\n") + "\n"
    });
    let refusals = g.into_refusals();
    if refusals.is_empty() { Ok(Ejected { module, tests }) } else { Err(refusals) }
}

/// Eject `src` to a Svelte 5 component (`.gen.svelte`).
pub fn eject_svelte(src: &str, paths: &Paths) -> Result<Ejected, Vec<Refusal>> {
    svelte::eject_svelte(Path::new("."), src, paths)
}

/// Same as `eject_svelte`, resolving sibling `use "..."` files relative to `root`.
pub fn eject_svelte_in(root: &Path, src: &str, paths: &Paths) -> Result<Ejected, Vec<Refusal>> {
    svelte::eject_svelte(root, src, paths)
}

/// Eject `src` to a Svelte 5 reactive store module (`.gen.svelte.ts`).
pub fn eject_store(src: &str, paths: &Paths) -> Result<Ejected, Vec<Refusal>> {
    svelte::eject_store(Path::new("."), src, paths)
}

/// Same as `eject_store`, resolving sibling `use "..."` files relative to `root`.
pub fn eject_store_in(root: &Path, src: &str, paths: &Paths) -> Result<Ejected, Vec<Refusal>> {
    svelte::eject_store(root, src, paths)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeaderKind {
    Ts,
    Svelte,
    Store,
}

/// A relative import specifier written for `module` (`./x.ts`), as the
/// tests file `tests` reaches the same file. A package name stays.
fn respec(spec: &str, module: &str, tests: &str) -> String {
    if !(spec.starts_with("./") || spec.starts_with("../")) {
        return spec.to_string();
    }
    let dir = module.rsplit_once(['/', '\\']).map_or("", |(d, _)| d);
    let target = if dir.is_empty() { spec.to_string() } else { format!("{dir}/{spec}") };
    let out = names::relative_import(tests, &target);
    if out.starts_with('.') { out } else { format!("./{out}") }
}

/// The comment a tests-only file starts with.
fn header_tests_only(paths: &Paths) -> String {
    format!(
        "// Generated by tsgen (host/tsgen) from {src}. Do not edit this file.\n\
         // Edit the .lina source, then run this from the repo root:\n\
         //   cargo run -p tsgen -- --tests-only {src} {module}",
        src = paths.source,
        module = paths.module,
    )
}

/// The comment every generated file starts with.
pub(crate) fn header(paths: &Paths, kind: HeaderKind) -> String {
    let flag = match kind {
        HeaderKind::Ts => "",
        HeaderKind::Svelte => " --svelte",
        HeaderKind::Store => " --store",
    };
    let tests = paths.tests.map_or(String::new(), |t| format!(" --tests {t}"));
    if kind == HeaderKind::Svelte {
        format!(
            "<!-- Generated by tsgen (host/tsgen) from {src}. Do not edit this file.\n\
             Edit the .lina source, then run this from the repo root:\n\
               cargo run -p tsgen --{flag} {src} {module}{tests} -->",
            src = paths.source,
            module = paths.module,
        )
    } else {
        format!(
            "// Generated by tsgen (host/tsgen) from {src}. Do not edit this file.\n\
             // Edit the .lina source, then run this from the repo root:\n\
             //   cargo run -p tsgen --{flag} {src} {module}{tests}",
            src = paths.source,
            module = paths.module,
        )
    }
}

/// Byte offsets to lines and columns, and the comments that sit above
/// a place in the source.
pub(crate) struct LineIndex<'a> {
    src: &'a str,
    starts: Vec<usize>,
}

impl<'a> LineIndex<'a> {
    pub(crate) fn new(src: &'a str) -> Self {
        let mut starts = vec![0];
        starts.extend(src.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i + 1));
        LineIndex { src, starts }
    }

    pub fn at(&self, byte: usize) -> (usize, usize) {
        let idx = self.starts.partition_point(|&s| s <= byte).saturating_sub(1);
        let col = self.src[self.starts[idx]..byte.min(self.src.len())].chars().count() + 1;
        (idx + 1, col)
    }

    /// Leading `//` lines at the top of the file, when a blank line parts
    /// them from the first item.
    pub(crate) fn file_header(&self, src: &str) -> Option<String> {
        let mut out = Vec::new();
        for line in src.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("//") {
                out.push(trimmed.to_string());
            } else if trimmed.is_empty() && !out.is_empty() {
                return Some(out.join("\n"));
            } else {
                return None;
            }
        }
        None
    }

    /// The `//` and `///` lines directly above byte `at`.
    pub fn comments_above(&self, at: usize) -> Vec<String> {
        let (line, _) = self.at(at);
        let mut out = Vec::new();
        for n in (1..line).rev() {
            let raw = self.line_text(n).trim();
            if raw.starts_with("//") {
                out.push(raw.to_string());
            } else {
                break;
            }
        }
        out.reverse();
        if out.len() == line - 1 && self.file_header(self.src).is_some() {
            return Vec::new();
        }
        out
    }

    fn line_text(&self, line: usize) -> &'a str {
        let start = self.starts[line - 1];
        let end = self.starts.get(line).copied().unwrap_or(self.src.len());
        self.src[start..end].trim_end_matches(['\r', '\n'])
    }
}

#[cfg(test)]
mod live_tests {
    // r[verify page.live-image]
    #[test]
    fn no_disk_or_recursive_dispatch() {
        let src = r#"fn read() -> int @ts(import, "./data") { 0 }
fn twice() -> int { read() * 2 }"#;
        let output = super::eject_live("missing/app.lina", src, "").unwrap();
        assert!(output.contains("const { read }"));
        assert!(output.contains("export function twice"));
        assert!(!output.contains("__liveSlot"));
        assert!(super::eject_live("missing/app.lina", "use \"./disk\";", "").is_err());
    }

    #[test]
    fn live_editor_hooks_compile_with_only_ambient_stubs() {
        let globals = include_str!("../../web/memex/js-globals.lina");
        for (key, src) in [
            ("pointer", include_str!("../../web/memex/app/pointer.lina")),
            ("sourceface", include_str!("../../web/memex/app/sourceface.lina")),
            ("gotodef", include_str!("../../web/memex/gotodef.lina")),
            ("symhi", include_str!("../../web/memex/symhi.lina")),
            ("symbolmenu", include_str!("../../web/memex/symbolmenu.lina")),
        ] {
            let module = super::eject_live(key, src, globals).unwrap();
            assert!(module.contains(".bindings()"));
            assert!(!module.lines().any(|line| line.starts_with("import ")));
        }
    }
}
