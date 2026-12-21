//! The emitter: items, statements and expressions.
//!
//! A Nina block is an expression, and TypeScript's is not. So the
//! emitter knows two positions. In *tail* position the value of an
//! expression is what the function returns: an `if` becomes early
//! returns and a `match` becomes a `switch` whose cases return. In
//! *value* position an `if` becomes `a ? b : c`, and a pure-arm `match`
//! becomes a chained ternary.

use crate::{
    Decls, LineIndex, Refusal, names, string_union_style, ts_has_flag,
    ty::{Ty, is_same_test, is_value_literal, yielded},
};
use parse::{
    Access, AccessKind, Argument, AssignmentOp, Call, Closure, Const, Enum, EqualityOp, EvaluationOp, Expr, ExprKind,
    FStringPart, FieldKey, FnRole, Function, Ident, If, Impl, Item, ItemKind, Let, Literal, LogicalOp, Match, Member,
    Stmt, StmtKind, Struct, TypeAlias, UnaryOp, Use,
    components::{Pat, PatKind, TypeParam},
};
use shared::Located;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// What an emitted line holds where a construct was refused. No file
/// with a refusal is written, so this text is never seen.
const REFUSED: &str = "/* refused */";

// TypeScript operator precedence, lowest first. An operand is put in
// parentheses when its own level is below the level its place needs.
pub(crate) const P_TERNARY: u8 = 1;
pub(crate) const P_COALESCE: u8 = 2;
pub(crate) const P_OR: u8 = 3;
pub(crate) const P_AND: u8 = 4;
pub(crate) const P_EQUALITY: u8 = 8;
pub(crate) const P_RELATIONAL: u8 = 9;
pub(crate) const P_ADDITIVE: u8 = 11;
pub(crate) const P_MULTIPLICATIVE: u8 = 12;
pub(crate) const P_UNARY: u8 = 14;
pub(crate) const P_POSTFIX: u8 = 17;
pub(crate) const P_PRIMARY: u8 = 20;

#[derive(Default)]
struct Scope {
    /// Nina name to what the prover knows of it.
    vars: HashMap<String, Ty>,
    /// TypeScript name to the Nina name that took it.
    taken: HashMap<String, String>,
}

#[derive(Default, Clone)]
struct ImportBucket {
    default_name: Option<String>,
    namespace_name: Option<String>,
    types: BTreeSet<String>,
    vals: BTreeSet<String>,
}

fn import_lines(map: &BTreeMap<String, ImportBucket>, respec: impl Fn(&str) -> String) -> Vec<String> {
    let mut out = Vec::new();
    for (spec, bucket) in map {
        let json_attr = if spec.ends_with(".json") { " with { type: 'json' }" } else { "" };
        let spec = respec(spec);
        if let Some(ns) = &bucket.namespace_name {
            out.push(format!("import * as {ns} from {}{json_attr};", names::quote(&spec)));
        }
        let mut named: Vec<String> = Vec::new();
        for v in &bucket.vals {
            named.push(v.clone());
        }
        for t in &bucket.types {
            if !bucket.vals.contains(t) {
                if bucket.vals.is_empty() && bucket.default_name.is_none() {
                    named.push(t.clone());
                } else {
                    named.push(format!("type {t}"));
                }
            }
        }
        match (&bucket.default_name, named.is_empty()) {
            (Some(def), true) => {
                out.push(format!("import {def} from {}{json_attr};", names::quote(&spec)));
            }
            (Some(def), false) => {
                out.push(format!("import {def}, {{ {} }} from {}{json_attr};", named.join(", "), names::quote(&spec)));
            }
            (None, false) => {
                let kw = if bucket.vals.is_empty() { "import type" } else { "import" };
                out.push(format!("{kw} {{ {} }} from {}{json_attr};", named.join(", "), names::quote(&spec)));
            }
            (None, true) => {}
        }
    }
    out
}

pub struct Gen<'a> {
    pub live_hooks: bool,
    pub hooks: Vec<String>,
    pub src: &'a str,
    pub lines: &'a LineIndex<'a>,
    pub decls: &'a Decls,
    scopes: Vec<Scope>,
    type_param_stack: Vec<BTreeSet<String>>,
    /// Locals reassigned in the current function body -> emit `let` instead of `const`.
    pub(crate) mutated: BTreeSet<String>,
    refusals: Vec<Refusal>,
    /// The file's functions and consts that the checks call: the tests' imports.
    pub used_fns: BTreeSet<String>,
    /// Imported modules -> default / type-only / value names actually referenced.
    used_imports: BTreeMap<String, ImportBucket>,
    /// The same, for names that only checks and fixtures reference: the
    /// tests file imports them, so a check may call an imported function.
    check_imports: BTreeMap<String, ImportBucket>,
    /// True while a check or fixture is emitted. A check may index a list.
    pub in_check: bool,
    /// Loop nesting depth (allows `continue`/`break` inside `for`/`while`/`loop`).
    loop_depth: usize,
    range_reads: BTreeSet<u64>,
    dependent: Option<u64>,
    /// Emit `export` before top-level declarations (`true` for `.gen.ts`, `false` inside Svelte `<script>`).
    pub exported_items: bool,
    /// Current class name when emitting methods of a `@ts(class)` or `@svelte(store)`.
    current_class: Option<String>,
    /// Nesting depth inside closures (closures may capture `let`s declared later in an enclosing block).
    closure_depth: usize,
    /// Pre-scanned `let` names in enclosing blocks (for forward captures from closures).
    enclosing_lets: Vec<BTreeSet<String>>,
    /// The type each emitted IIFE block yields, by the block's start
    /// offset: proved while the block's own scope was alive, so a `let`
    /// bound to the block keeps its annotation after that scope is gone.
    pub(crate) block_tys: BTreeMap<usize, Ty>,
    /// The comprehensions being emitted, innermost last: the array each
    /// `collect` pushes to, and the element type joined so far.
    collects: Vec<(String, Option<Ty>)>,
    /// Types the module declares that a check or fixture names: the tests
    /// file imports them with `import type` (r[impl tsgen.check.type-import]).
    pub used_types: BTreeSet<String>,
    /// Optional per-function emitted TS chunk cache keyed on `CodegenKey::hex()`.
    pub fn_cache: Option<&'a mut crate::cache::ChunkCache>,
    /// Optional function name -> `CodegenKey::hex()` map (`Tier::Tsgen`).
    pub codegen_keys: BTreeMap<String, String>,
}

impl<'a> Gen<'a> {
    pub fn new(src: &'a str, lines: &'a LineIndex<'a>, decls: &'a Decls) -> Self {
        Gen {
            live_hooks: false,
            hooks: Vec::new(),
            src,
            lines,
            decls,
            scopes: Vec::new(),
            type_param_stack: Vec::new(),
            mutated: BTreeSet::new(),
            refusals: Vec::new(),
            used_fns: BTreeSet::new(),
            used_imports: BTreeMap::new(),
            check_imports: BTreeMap::new(),
            block_tys: BTreeMap::new(),
            in_check: false,
            loop_depth: 0,
            range_reads: BTreeSet::new(),
            dependent: None,
            exported_items: true,
            current_class: None,
            closure_depth: 0,
            enclosing_lets: Vec::new(),
            collects: Vec::new(),
            used_types: BTreeSet::new(),
            fn_cache: None,
            codegen_keys: BTreeMap::new(),
        }
    }

    pub(crate) fn in_closure(&self) -> bool {
        self.closure_depth > 0
    }

    pub(crate) fn has_enclosing_let(&self, name: &str) -> bool {
        self.enclosing_lets.iter().any(|s| s.contains(name))
    }

    pub fn current_class(&self) -> Option<&str> {
        self.current_class.as_deref()
    }

    pub fn push_type_params(&mut self, params: &[TypeParam]) -> String {
        let mut set = BTreeSet::new();
        let mut names_vec = Vec::new();
        for p in params {
            set.insert(p.name.lexeme.clone());
            names_vec.push(p.name.lexeme.clone());
        }
        self.type_param_stack.push(set);
        if names_vec.is_empty() {
            String::new()
        } else {
            format!("<{}>", names_vec.join(", "))
        }
    }

    pub fn pop_type_params(&mut self) {
        self.type_param_stack.pop();
    }

    pub fn has_type_param(&self, name: &str) -> bool {
        self.type_param_stack.iter().rev().any(|s| s.contains(name))
    }

    /// Record a refusal at byte `at`. The text it returns stands in for
    /// the construct so the walk can go on and find the next one.
    pub fn refuse(&mut self, at: usize, construct: impl Into<String>, why: &str) -> String {
        let (line, col) = self.lines.at(at);
        self.refusals.push(Refusal { line, col, construct: construct.into(), why: why.into() });
        REFUSED.into()
    }

    pub fn into_refusals(mut self) -> Vec<Refusal> {
        self.refusals.sort_by_key(|r| (r.line, r.col));
        self.refusals.dedup();
        self.refusals
    }

    /// `k::name` from `use "kit" as k;` needs `import * as k`.
    /// A check or fixture that names `k::x` puts the namespace import in
    /// the tests file, not in the module.
    pub fn note_namespace_use(&mut self, name: &str) {
        let alias = name.split_once("::").map_or(name, |(k, _)| k);
        if let Some(spec) = self.decls.namespaces.get(alias) {
            let map = if self.in_check {
                &mut self.check_imports
            } else {
                &mut self.used_imports
            };
            map.entry(spec.clone()).or_default().namespace_name = Some(alias.to_string());
        }
    }

    pub fn note_type_use(&mut self, name: &str) {
        self.note_namespace_use(name);
        // A check's annotation (`const s: Stumble`) can name a type the
        // module declares. The tests file is a module of its own, so it
        // must import that type from the module. r[impl tsgen.check.type-import]
        if self.in_check
            && self.decls.local_names.contains(name)
            && !self.decls.private_names.contains(name)
            && (self.decls.structs.contains_key(name)
                || self.decls.enums.contains_key(name)
                || self.decls.type_aliases.contains_key(name))
        {
            // A class is a value too: a plain import serves both uses.
            if self.decls.classes.contains(name) {
                self.used_fns.insert(name.to_string());
            } else {
                self.used_types.insert(name.to_string());
            }
        }
        if let Some(imp) = self.decls.imported.get(name) {
            let map = if self.in_check { &mut self.check_imports } else { &mut self.used_imports };
            let entry = map.entry(imp.module.clone()).or_default();
            let spec_name = if imp.ts_name != imp.local_name {
                format!("{} as {}", imp.ts_name, imp.local_name)
            } else {
                imp.ts_name.clone()
            };
            if imp.is_namespace {
                entry.namespace_name = Some(imp.local_name.clone());
            } else if imp.is_default {
                entry.default_name = Some(imp.local_name.clone());
            } else {
                entry.types.insert(spec_name);
            }
        }
    }

    pub fn note_value_use(&mut self, name: &str) {
        self.note_namespace_use(name);
        if let Some(imp) = self.decls.imported.get(name) {
            let map = if self.in_check { &mut self.check_imports } else { &mut self.used_imports };
            let entry = map.entry(imp.module.clone()).or_default();
            let spec_name = if imp.ts_name != imp.local_name {
                format!("{} as {}", imp.ts_name, imp.local_name)
            } else {
                imp.ts_name.clone()
            };
            if imp.is_namespace {
                entry.namespace_name = Some(imp.local_name.clone());
            } else if imp.is_default {
                entry.default_name = Some(imp.local_name.clone());
            } else if imp.is_type {
                entry.types.insert(spec_name);
            } else {
                entry.vals.insert(spec_name);
            }
        }
    }

    /// Emit ES `import` lines for all referenced sibling and `@ts(import, ...)` symbols.
    pub fn emit_imports(&self) -> Vec<String> {
        import_lines(&self.used_imports, |spec| spec.to_string())
    }

    // Capture Vite's actual bindings, including aliases and bare package imports.
    // Delay reads until installation so circular modules can finish initializing.
    pub fn bindings(&self) -> String {
        self.used_imports.values().flat_map(|b| {
            b.default_name.iter().chain(&b.namespace_name).map(String::as_str)
                .chain(b.vals.iter().map(|s| s.rsplit(" as ").next().unwrap()))
        }).collect::<Vec<_>>().join(", ")
    }

    /// Every import in one list: a tests-only file has no module to split them over.
    pub fn emit_all_imports(&self) -> Vec<String> {
        let mut all = self.used_imports.clone();
        for (spec, b) in &self.check_imports {
            let e = all.entry(spec.clone()).or_default();
            if e.default_name.is_none() {
                e.default_name = b.default_name.clone();
            }
            if e.namespace_name.is_none() {
                e.namespace_name = b.namespace_name.clone();
            }
            e.types.extend(b.types.iter().cloned());
            e.vals.extend(b.vals.iter().cloned());
        }
        import_lines(&all, |spec| spec.to_string())
    }

    /// The import lines of the tests file: the names only checks and
    /// fixtures use. `respec` moves a relative specifier from the module's
    /// folder to the tests file's folder.
    pub fn emit_check_imports(&self, respec: impl Fn(&str) -> String) -> Vec<String> {
        import_lines(&self.check_imports, respec)
    }

    pub fn push_scope(&mut self) {
        self.scopes.push(Scope::default());
    }

    pub fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    pub fn lookup(&self, name: &str) -> Option<&Ty> {
        self.scopes.iter().rev().find_map(|s| s.vars.get(name))
    }

    pub fn declare_var(&mut self, name: &Ident, ty: Ty) -> String {
        self.declare(name, ty)
    }

    /// The Lina name of an imported or global value whose TypeScript
    /// name is `ts`: `toggleAddonBar` from `use "./x"::toggleAddonBar`,
    /// `thumb` from a sibling kit's `fn thumb`, `setTimeout` from a
    /// `@ts(global)` stub. Type-only imports do not count: TypeScript keeps
    /// types and values apart.
    pub(crate) fn imported_value_named(&self, ts: &str) -> Option<&'a str> {
        let decls = self.decls;
        let imported = decls
            .imported
            .iter()
            .find(|(_, imp)| !imp.is_type && !imp.is_namespace && imp.local_name == ts)
            .map(|(lina, _)| lina.as_str());
        imported.or_else(|| {
            decls
                .globals
                .iter()
                .find(|(_, js)| js.as_str() == ts)
                .map(|(lina, _)| lina.as_str())
        })
    }

    /// Refuse a local whose TypeScript name is the name of an imported
    /// value under a different Lina name. `toggle_addon_bar` and the import
    /// `toggleAddonBar` are two names in Lina and one in TypeScript, so
    /// every use of the import in that scope would reach the local instead.
    /// r[impl tsgen.name.import-shadow]
    fn refuse_import_shadow(&mut self, lina: &str, ts: &str, at: usize) -> bool {
        let Some(other) = self.imported_value_named(ts) else {
            return false;
        };
        if other == lina {
            return false;
        }
        let why = format!(
            "it becomes `{ts}` in TypeScript, the name of the imported `{other}`, so code that calls `{other}` would reach `{lina}` instead; rename `{lina}`"
        );
        self.refuse(at, format!("name `{lina}`"), &why);
        true
    }

    /// Bind `name` in the innermost scope and give its TypeScript name.
    fn declare(&mut self, name: &Ident, ty: Ty) -> String {
        let at = name.span().start();
        let ts = self.value_name(&name.lexeme, at);
        self.refuse_import_shadow(&name.lexeme, &ts, at);
        let scope = self.scopes.last_mut().expect("a binding sits inside a function or a check");
        match scope.taken.insert(ts.clone(), name.lexeme.clone()) {
            Some(prior) if prior == name.lexeme => {
                self.refuse(at, format!("second `let {}` in one block", name.lexeme), "a TypeScript const cannot be declared twice; give it a new name");
            }
            Some(prior) => {
                let why = format!("`{prior}` in the same block has the same TypeScript name `{ts}`");
                self.refuse(at, format!("name `{}`", name.lexeme), &why);
            }
            None => {}
        }
        self.scopes.last_mut().unwrap().vars.insert(name.lexeme.clone(), ty);
        ts
    }

    /// The TypeScript name of a function, parameter or local.
    pub fn value_name(&mut self, name: &str, at: usize) -> String {
        let ts = names::camel(name);
        if !names::is_ident(name) {
            return self.refuse(at, format!("name `{name}`"), "only ASCII letters, digits and `_` make a TypeScript name here");
        }
        if names::is_reserved(&ts) {
            return self.refuse(at, format!("name `{name}`"), "it is a reserved word in TypeScript");
        }
        ts
    }

    /// Two of the file's local names in the same namespace (types vs values) must not share one TypeScript name.
    pub fn check_module_names(&mut self) {
        let mut taken_types: BTreeMap<String, &str> = BTreeMap::new();
        let mut taken_vals: BTreeMap<String, &str> = BTreeMap::new();
        let decls = self.decls;
        let structs = decls.structs.iter().filter(|(n, _)| decls.local_names.contains(*n)).map(|(n, s)| (n, s.name.span().start(), false));
        let enums = decls.enums.iter().filter(|(n, _)| decls.local_names.contains(*n)).map(|(n, e)| (n, e.head.span().start(), false));
        let aliases = decls.type_aliases.iter().filter(|(n, _)| decls.local_names.contains(*n)).map(|(n, a)| (n, a.name.span().start(), false));
        let fns = decls.fns.iter().filter(|(n, _)| decls.local_names.contains(*n)).map(|(n, f)| (n, f.name.span().start(), true));
        let consts = decls.consts.iter().filter(|(n, _)| decls.local_names.contains(*n)).map(|(n, c)| (n, c.left.span().start(), true));
        for (name, at, is_val) in structs.chain(enums).chain(aliases).chain(fns).chain(consts) {
            let ts = if is_val { names::camel(name) } else { name.clone() };
            if !names::is_ident(name) {
                self.refuse(at, format!("name `{name}`"), "only ASCII letters, digits and `_` make a TypeScript name here");
            }
            let taken = if is_val { &mut taken_vals } else { &mut taken_types };
            if let Some(prior) = taken.insert(ts.clone(), name.as_str()) {
                let why = format!("`{prior}` has the same TypeScript name `{ts}`");
                self.refuse(at, format!("name `{name}`"), &why);
            }
            // A module-level `fn toggle_addon_bar` beside the import
            // `toggleAddonBar` is one TypeScript name twice: the import
            // clashes, or a call meant for the import recurses into the
            // local. The same Lina name twice is a clash too.
            // r[impl tsgen.name.import-shadow]
            if is_val && let Some(other) = self.imported_value_named(&ts) {
                let why = if other == name.as_str() {
                    format!(
                        "this file also imports `{other}`, and TypeScript cannot hold the import and the local under one name `{ts}`; rename one"
                    )
                } else {
                    format!(
                        "it becomes `{ts}` in TypeScript, the name of the imported `{other}`, so a call of `{other}` would reach this local (a call inside it recurses into itself); rename `{name}`"
                    )
                };
                self.refuse(at, format!("name `{name}`"), &why);
            }
        }
    }

    fn export_prefix(&self, name: &str) -> &'static str {
        if self.exported_items && !self.decls.private_names.contains(name) {
            "export "
        } else {
            ""
        }
    }

    // ------------------------------------------------------------ items

    pub fn item(&mut self, item: &Item) -> String {
        let at = item.span().start();
        for attr in item.attrs() {
            // `@scans` is a hint for Lina's loop-call lint (a fn that resumes a
            // scan from a cursor); it has no runtime meaning, so it ejects to nothing.
            if !matches!(
                attr.name.lexeme.as_str(),
                "ts" | "svelte"
                    | "effects"
                    | "scans"
                    | "never_panics"
                    | "total"
                    | "refines"
                    | "linear"
                    | "opaque"
                    | "external"
            ) {
                return self.refuse(
                    at,
                    format!("attribute `#[{}]`", attr.name.lexeme),
                    "write a `check` line for a test; other attributes are outside the subset",
                );
            }
        }
        let body = match item.kind() {
            ItemKind::Struct(s) => {
                if self.decls.classes.contains(&s.name.lexeme) {
                    self.class_item(s, at, false)
                } else {
                    self.struct_item(s, at)
                }
            }
            ItemKind::Enum(e) => self.enum_item(e, item.attrs(), at),
            ItemKind::TypeAlias(ta) => self.type_alias_item(ta, at),
            ItemKind::Function(f) => {
                if ts_has_flag(item.attrs(), "init") {
                    let prev_mut = std::mem::take(&mut self.mutated);
                    collect_mutated(&f.body, &mut self.mutated);
                    let stmts = self.stmt_block(&f.body);
                    self.mutated = prev_mut;
                    stmts.join("\n")
                } else {
                    let is_async = ts_has_flag(item.attrs(), "async");
                    let exported = self.exported_items && !self.decls.private_names.contains(&f.name.lexeme);
                    let cache_key = self
                        .codegen_keys
                        .get(&f.name.lexeme)
                        .map(|base| crate::cache::keyed_with_flags_live(base, exported, is_async, self.live_hooks));
                    let track_cache = !self.in_check
                        && cache_key.is_some()
                        && self.fn_cache.is_some();
                    if track_cache
                        && let (Some(key), Some(cache)) = (cache_key.as_deref(), self.fn_cache.as_mut())
                        && let Some(hit) = cache.get(key)
                    {
                        let code = hit.code.clone();
                        let imports = hit.imports.clone();
                        let hooks = hit.hooks.clone();
                        for imp in imports {
                            let bucket = self.used_imports.entry(imp.spec).or_default();
                            if bucket.default_name.is_none() {
                                bucket.default_name = imp.default_name;
                            }
                            if bucket.namespace_name.is_none() {
                                bucket.namespace_name = imp.namespace_name;
                            }
                            bucket.types.extend(imp.types);
                            bucket.vals.extend(imp.vals);
                        }
                        self.hooks.extend(hooks);
                        return [self.lines.comments_above(at), vec![code]].concat().join("\n");
                    }
                    let refusals_before = self.refusals.len();
                    let hooks_before = self.hooks.len();
                    let saved_imports = track_cache.then(|| std::mem::take(&mut self.used_imports));
                    let emitted = self.function_full(f, at, exported, is_async);
                    if let Some(mut prior_imports) = saved_imports {
                        let own_imports = std::mem::replace(&mut self.used_imports, BTreeMap::new());
                        let mut cached_imports = Vec::new();
                        for (spec, own) in own_imports {
                            let bucket = prior_imports.entry(spec.clone()).or_default();
                            if bucket.default_name.is_none() {
                                bucket.default_name = own.default_name.clone();
                            }
                            if bucket.namespace_name.is_none() {
                                bucket.namespace_name = own.namespace_name.clone();
                            }
                            bucket.types.extend(own.types.iter().cloned());
                            bucket.vals.extend(own.vals.iter().cloned());
                            cached_imports.push(crate::cache::CachedImport {
                                spec,
                                default_name: own.default_name,
                                namespace_name: own.namespace_name,
                                types: own.types,
                                vals: own.vals,
                            });
                        }
                        self.used_imports = prior_imports;
                        if self.refusals.len() == refusals_before
                            && let (Some(key), Some(cache)) = (cache_key, self.fn_cache.as_mut())
                        {
                            let own_hooks = self.hooks[hooks_before..].to_vec();
                            cache.put(
                                key,
                                crate::cache::CachedFn {
                                    code: emitted.clone(),
                                    imports: cached_imports,
                                    hooks: own_hooks,
                                },
                            );
                        }
                    }
                    emitted
                }
            }
            ItemKind::Const(c) => self.const_item(c, at),
            ItemKind::Impl(imp) => {
                if imp
                    .pact
                    .as_ref()
                    .is_some_and(|p| matches!(p.lexeme.as_str(), "Upgrade" | "FromList" | "FromMap"))
                {
                    return String::new();
                }
                if (self.decls.classes.contains(&imp.target.lexeme)
                    || self.decls.imported.contains_key(&imp.target.lexeme)
                    || self.decls.globals.contains_key(&imp.target.lexeme))
                    && imp.pact.is_none()
                    && imp.shape.is_none()
                {
                    return String::new(); // emitted inside class_item or FFI-only
                }
                self.impl_refusal(imp, at)
            }
            ItemKind::Use(Use::Host(_)) => return String::new(),
            ItemKind::Use(_) => self.refuse(at, "use", "only sibling `use \"name\";` files are supported"),
            ItemKind::Pact(_) => self.refuse(at, "pact", "pacts are outside the subset"),
            ItemKind::Tests(_) => self.refuse(at, "`@tests` list", "write `check` lines"),
            ItemKind::Machine(_) | ItemKind::Refines(_) => return String::new(),
            ItemKind::Poison(_) => self.refuse(at, "item", "it did not parse"),
        };
        if body.is_empty() {
            return body;
        }
        [self.lines.comments_above(at), vec![body]].concat().join("\n")
    }

    fn impl_refusal(&mut self, _imp: &Impl, at: usize) -> String {
        self.refuse(at, "impl block", "add `@ts(class)` on the struct to emit a class, or write a top-level fn")
    }

    fn type_alias_item(&mut self, ta: &TypeAlias, at: usize) -> String {
        let tparams = self.push_type_params(&ta.type_params);
        let rhs = if let Some(raw) = self.decls.raw_types.get(&ta.name.lexeme) {
            for tok in raw.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                if !tok.is_empty() && !self.has_type_param(tok) {
                    if self.decls.imported.get(tok).is_some_and(|imp| !imp.is_type) {
                        self.note_value_use(tok);
                    } else {
                        self.note_type_use(tok);
                    }
                }
            }
            raw.clone()
        } else {
            self.ts_type(&ta.annotation, at)
        };
        self.pop_type_params();
        let exp = self.export_prefix(&ta.name.lexeme);
        format!("{exp}type {}{tparams} = {rhs};", ta.name.lexeme)
    }

    fn const_item(&mut self, c: &Const, at: usize) -> String {
        let Some(ident) = c.left.as_ident() else {
            return self.refuse(at, "destructuring const", "bind one name per const");
        };
        let name = self.value_name(&ident.lexeme, ident.span().start());
        let ty_note = c
            .annotation
            .as_ref()
            .map(|a| format!(": {}", self.ts_type(a, at)))
            .unwrap_or_default();
        let prev_mut = std::mem::take(&mut self.mutated);
        collect_mutated(&c.right, &mut self.mutated);
        // A block initializer binds its own names: give them a scope.
        self.push_scope();
        let val = self.expr(&c.right);
        self.pop_scope();
        self.mutated = prev_mut;
        let exp = self.export_prefix(&ident.lexeme);
        let kw = if self.decls.mutable_consts.contains(&ident.lexeme) { "let" } else { "const" };
        if matches!(c.right.kind(), ExprKind::Call(call) if call.left.as_ident().is_some_and(|i| i.lexeme == "js_uninit") && call.arguments.is_empty()) {
            return format!("{exp}{kw} {name}{ty_note};");
        }
        format!("{exp}{kw} {name}{ty_note} = {val};")
    }

    fn struct_item(&mut self, s: &Struct, at: usize) -> String {
        let _ = at;
        let tparams = self.push_type_params(&s.type_params);
        let opt_fields = self.decls.optional_fields.get(&s.name.lexeme);
        let exp = self.export_prefix(&s.name.lexeme);
        let ext = self
            .decls
            .class_extends
            .get(&s.name.lexeme)
            .map(|b| {
                for tok in b.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                    if !tok.is_empty() {
                        self.note_type_use(tok);
                    }
                }
                format!(" extends {b}")
            })
            .unwrap_or_default();
        let mut out = vec![format!("{exp}interface {}{tparams}{ext} {{", s.name.lexeme)];
        for field in &s.fields {
            let field_at = field.location.span().start();
            let FieldKey::Ident(name) = &field.name else {
                self.pop_type_params();
                return self.refuse(field_at, "tuple struct", "name the fields");
            };
            if !names::is_ident(&name.lexeme) {
                self.refuse(field_at, format!("field `{}`", name.lexeme), "only ASCII letters, digits and `_` make a field name here");
            }
            out.extend(indent(self.lines.comments_above(field_at)));
            let is_opt = opt_fields.is_some_and(|set| set.contains(&name.lexeme));
            let (q, ty_str) = if is_opt {
                if let parse::components::Annotation::Option(inner) = &field.annotation {
                    ("?", self.ts_type(inner, field_at))
                } else {
                    ("?", self.ts_type(&field.annotation, field_at))
                }
            } else {
                ("", self.ts_type(&field.annotation, field_at))
            };
            let ts_field = self
                .decls
                .renamed_fields
                .get(&s.name.lexeme)
                .and_then(|m| m.get(&name.lexeme))
                .map(String::as_str)
                .unwrap_or(&name.lexeme);
            out.push(format!("    {ts_field}{q}: {ty_str};"));
        }
        out.push("}".into());
        self.pop_type_params();
        out.join("\n")
    }

    /// Emit a `@ts(class)` or `@svelte(store)` struct + its `impl` methods as a TypeScript class.
    pub fn class_item(&mut self, s: &Struct, at: usize, is_svelte_store: bool) -> String {
        let _ = at;
        let tparams = self.push_type_params(&s.type_params);
        let opt_fields = self.decls.optional_fields.get(&s.name.lexeme);
        let exp = self.export_prefix(&s.name.lexeme);
        let ext = self
            .decls
            .class_extends
            .get(&s.name.lexeme)
            .map(|b| {
                for tok in b.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                    if !tok.is_empty() {
                        self.note_value_use(tok);
                    }
                }
                format!(" extends {b}")
            })
            .unwrap_or_default();
        let mut out = vec![format!("{exp}class {}{tparams}{ext} {{", s.name.lexeme)];

        // Collect field initializers and static markers from `@ts(field_init, "name")` impl methods.
        let mut field_inits: BTreeMap<String, String> = BTreeMap::new();
        let mut static_fields: BTreeSet<String> = BTreeSet::new();
        if let Some(methods) = self.decls.impls.get(&s.name.lexeme) {
            let methods_owned = methods.clone();
            let prev_cls = self.current_class.replace(s.name.lexeme.clone());
            for (m, flags) in &methods_owned {
                if let Some(fname) = flags.iter().find_map(|f| f.strip_prefix("field_init:")) {
                    if flags.contains("static") {
                        static_fields.insert(fname.to_string());
                    }
                    let prev_mut = std::mem::take(&mut self.mutated);
                    collect_mutated(&m.body, &mut self.mutated);
                    if let Some(y) = yielded(&m.body) {
                        let is_uninit = matches!(y.kind(), ExprKind::Call(c) if c.left.as_ident().is_some_and(|i| i.lexeme == "js_uninit") && c.arguments.is_empty());
                        if !is_uninit {
                            field_inits.insert(fname.to_string(), self.expr(y));
                        }
                    } else {
                        let body = self.tail(&m.body);
                        field_inits.insert(fname.to_string(), format!("(() => {{\n{}\n}})()", indent(body).join("\n")));
                    }
                    self.mutated = prev_mut;
                }
            }
            self.current_class = prev_cls;
        }

        let has_explicit_ctor = self.decls.impls.get(&s.name.lexeme).is_some_and(|ms| {
            ms.iter().any(|(m, fl)| m.name.lexeme == "constructor" || fl.contains("constructor"))
        });

        let mut ctor_params = Vec::new();
        let mut ctor_assigns = Vec::new();
        for field in &s.fields {
            let field_at = field.location.span().start();
            let FieldKey::Ident(name) = &field.name else {
                self.pop_type_params();
                return self.refuse(field_at, "tuple class", "name the fields");
            };
            out.extend(indent(self.lines.comments_above(field_at)));
            let is_opt = opt_fields.is_some_and(|set| set.contains(&name.lexeme));
            let (q, ty_str) = if is_opt {
                if let parse::components::Annotation::Option(inner) = &field.annotation {
                    ("?", self.ts_type(inner, field_at))
                } else {
                    ("?", self.ts_type(&field.annotation, field_at))
                }
            } else {
                ("", self.ts_type(&field.annotation, field_at))
            };
            let ts_field = self
                .decls
                .renamed_fields
                .get(&s.name.lexeme)
                .and_then(|m| m.get(&name.lexeme))
                .map(String::as_str)
                .unwrap_or(&name.lexeme);
            let is_static = static_fields.contains(&name.lexeme) || static_fields.contains(ts_field);
            let st_kw = if is_static { "static " } else { "" };
            if let Some(init_expr) = field_inits.get(&name.lexeme).or_else(|| field_inits.get(ts_field)) {
                if ty_str == "any"
                    || ty_str == "any | null"
                    || ty_str == "any | undefined"
                    || init_expr.starts_with("$state<")
                    || init_expr.starts_with("$state.raw<")
                {
                    out.push(format!("    {st_kw}{ts_field}{q} = {init_expr};"));
                } else {
                    out.push(format!("    {st_kw}{ts_field}{q}: {ty_str} = {init_expr};"));
                }
            } else if is_svelte_store {
                out.push(format!("    {st_kw}{ts_field}{q}: {ty_str} = $state() as {ty_str};"));
            } else if has_explicit_ctor && !is_opt && !is_static {
                out.push(format!("    {ts_field}!: {ty_str};"));
            } else {
                out.push(format!("    {st_kw}{ts_field}{q}: {ty_str};"));
            }
            if !is_static && !field_inits.contains_key(&name.lexeme) && !field_inits.contains_key(ts_field) {
                ctor_params.push(format!("{ts_field}{q}: {ty_str}"));
                ctor_assigns.push(format!("        this.{ts_field} = init.{ts_field};"));
            }
        }
        if !ctor_params.is_empty() && !has_explicit_ctor && field_inits.is_empty() {
            out.push(format!("    constructor(init: {{ {} }}) {{", ctor_params.join("; ")));
            out.extend(ctor_assigns);
            out.push("    }".into());
        }

        if let Some(methods) = self.decls.impls.get(&s.name.lexeme) {
            let methods_owned = methods.clone();
            let prev_cls = self.current_class.replace(s.name.lexeme.clone());
            for (m, flags) in &methods_owned {
                if flags.iter().any(|f| f.starts_with("field_init:")) {
                    continue;
                }
                let m_at = m.name.span().start();
                let is_async = flags.contains("async");
                let m_text = self.class_method(m, m_at, is_async, flags);
                out.push(String::new());
                out.extend(indent(vec![m_text]));
            }
            self.current_class = prev_cls;
        }
        out.push("}".into());
        self.pop_type_params();
        out.join("\n")
    }

    fn class_method(&mut self, f: &Function, at: usize, is_async: bool, flags: &BTreeSet<String>) -> String {
        let is_ctor = f.name.lexeme == "constructor" || flags.contains("constructor");
        let name = if is_ctor {
            "constructor".to_string()
        } else if let Some(rn) = flags.iter().find_map(|fl| fl.strip_prefix("rename:")) {
            rn.to_string()
        } else {
            names::camel(&f.name.lexeme)
        };
        let tparams = self.push_type_params(&f.type_params);
        let prev_mut = std::mem::take(&mut self.mutated);
        collect_mutated(&f.body, &mut self.mutated);
        self.push_scope();
        let mut params = Vec::new();
        for p in &f.parameters {
            let p_at = p.left.span().start();
            let Some(ident) = p.left.as_ident() else {
                self.refuse(p_at, "parameter without a name", "name every parameter");
                continue;
            };
            if ident.is_receiver() {
                continue;
            }
            let Some(annotation) = &p.annotation else {
                self.refuse(p_at, "parameter without a name and a type", "an exported signature needs both");
                continue;
            };
            let ty = self.ts_type(annotation, p_at);
            let ts = self.declare(ident, self.decls.ty(annotation));
            let is_rest = p.rest || p.right.as_ref().is_some_and(|d| {
                matches!(d.kind(), ExprKind::Call(c) if c.left.as_ident().is_some_and(|i| i.lexeme == "js_rest") && c.arguments.is_empty())
            });
            let is_opt_undef = !is_rest && (p.optional || p.right.as_ref().is_some_and(|d| {
                matches!(d.kind(), ExprKind::Ident(i) if i.lexeme == "undefined")
                    || matches!(d.kind(), ExprKind::Call(c) if c.left.as_ident().is_some_and(|i| i.lexeme == "js_undef") && c.arguments.is_empty())
            }));
            if is_rest {
                params.push(format!("...{ts}: {ty}"));
            } else if is_opt_undef {
                params.push(format!("{ts}?: {ty}"));
            } else {
                let def = p.right.as_ref().map(|d| format!(" = {}", self.expr(d))).unwrap_or_default();
                params.push(format!("{ts}: {ty}{def}"));
            }
        }
        let is_void = is_ctor || matches!(&f.return_type, Some(parse::components::Annotation::Unit) | None);
        let ret = match &f.return_type {
            Some(parse::components::Annotation::Unit) | None => {
                if is_async { "Promise<void>".to_string() } else { "void".to_string() }
            }
            Some(a) => {
                let r = self.ts_type(a, at);
                if is_async { format!("Promise<{r}>") } else { r }
            }
        };
        let body = if is_void { self.stmt_block(&f.body) } else { self.tail(&f.body) };
        self.pop_scope();
        self.mutated = prev_mut;
        self.pop_type_params();
        let priv_kw = if flags.contains("private") { "private " } else { "" };
        let static_kw = if flags.contains("static") { "static " } else { "" };
        let async_kw = if is_async { "async " } else { "" };
        let acc_kw = if flags.contains("get") {
            "get "
        } else if flags.contains("set") {
            "set "
        } else {
            ""
        };
        let head = if is_ctor || flags.contains("set") {
            format!("{priv_kw}{static_kw}{acc_kw}{name}{tparams}({}) {{", params.join(", "))
        } else {
            format!("{priv_kw}{static_kw}{async_kw}{acc_kw}{name}{tparams}({}): {ret} {{", params.join(", "))
        };
        [vec![head], indent(body), vec!["}".into()]].concat().join("\n")
    }

    /// An enum is either a string union (when marked `@ts(string_union, ...)`
    /// and payload-free) or a union of tagged objects `{ tag: 'Variant', ... }`.
    fn enum_item(&mut self, e: &Enum, attrs: &[parse::Attribute], at: usize) -> String {
        let tparams = self.push_type_params(&e.type_params);
        let exp = self.export_prefix(&e.head.lexeme);
        if let Some(style) = string_union_style(attrs) {
            let mut lits = Vec::new();
            for (name, member) in &e.members {
                let name_at = name.span().start();
                let is_empty = match member {
                    Member::Struct(fs) => fs.is_empty(),
                    Member::Tuple(ps) => ps.is_empty(),
                };
                if !is_empty {
                    self.pop_type_params();
                    return self.refuse(name_at, "string_union variant with payload", "string_union enums must be payload-free");
                }
                let formatted = names::format_variant(&name.lexeme, style);
                lits.push(names::quote(&formatted));
            }
            self.pop_type_params();
            if lits.is_empty() {
                return self.refuse(at, "enum with no variants", "TypeScript has no value of type never to tag");
            }
            return format!("{exp}type {}{tparams} = {};", e.head.lexeme, lits.join(" | "));
        }
        let tag_field = self.decls.enum_tag_field(&e.head.lexeme).to_string();
        let mut variants = Vec::new();
        for (name, member) in &e.members {
            let name_at = name.span().start();
            let tag_val = self.decls.enum_tag_value(&e.head.lexeme, &name.lexeme);
            let mut parts = vec![format!("{tag_field}: {}", names::quote(&tag_val))];
            match member {
                Member::Tuple(payload) => {
                    for (i, a) in payload.iter().enumerate() {
                        parts.push(format!("_{i}: {}", self.ts_type(a, name_at)));
                    }
                }
                Member::Struct(fields) => {
                    for field in fields {
                        let field_at = field.location.span().start();
                        match &field.name {
                            FieldKey::Ident(f) if f.lexeme == tag_field => {
                                self.refuse(field_at, format!("variant field `{tag_field}`"), &format!("`{tag_field}` holds the variant's name in the ejected object"));
                            }
                            FieldKey::Ident(f) => parts.push(format!("{}: {}", f.lexeme, self.ts_type(&field.annotation, field_at))),
                            FieldKey::Int(_) => drop(self.refuse(field_at, "numbered variant field", "name the fields")),
                        }
                    }
                }
            }
            variants.push(format!("{{ {} }}", parts.join("; ")));
        }
        self.pop_type_params();
        if variants.is_empty() {
            return self.refuse(at, "enum with no variants", "TypeScript has no value of type never to tag");
        }
        let one_line = format!("{exp}type {}{tparams} = {};", e.head.lexeme, variants.join(" | "));
        if one_line.len() <= 120 {
            return one_line;
        }
        format!("{exp}type {}{tparams} =\n    | {};", e.head.lexeme, variants.join("\n    | "))
    }

    pub fn function_full(&mut self, f: &Function, at: usize, exported: bool, is_async: bool) -> String {
        if f.name.lexeme.starts_with("__") {
            return self.refuse(at, "struct field default", "state every field where the struct is made");
        }
        if f.role != FnRole::Fn {
            return self.refuse(at, "multi fn or method arm", "dispatch is outside the subset");
        }
        if let Some(pred) = f.wheres.first() {
            return self.refuse(pred.span().start(), "where clause", "TypeScript has no call-site predicate");
        }
        let name = self.value_name(&f.name.lexeme, f.name.span().start());
        let tparams = self.push_type_params(&f.type_params);
        let prev_mut = std::mem::take(&mut self.mutated);
        collect_mutated(&f.body, &mut self.mutated);
        self.push_scope();
        let mut params = Vec::new();
        for p in &f.parameters {
            let p_at = p.left.span().start();
            let (Some(ident), Some(annotation)) = (p.left.as_ident(), &p.annotation) else {
                self.refuse(p_at, "parameter without a name and a type", "an exported signature needs both");
                continue;
            };
            if ident.is_receiver() {
                self.refuse(p_at, "method", "write a fn that takes the value as a named parameter");
                continue;
            }
            let ty = self.ts_type(annotation, p_at);
            let ts = self.declare(ident, self.decls.ty(annotation));
            let is_rest = p.rest || p.right.as_ref().is_some_and(|d| {
                matches!(d.kind(), ExprKind::Call(c) if c.left.as_ident().is_some_and(|i| i.lexeme == "js_rest") && c.arguments.is_empty())
            });
            let is_opt_undef = !is_rest && (p.optional || p.right.as_ref().is_some_and(|d| {
                matches!(d.kind(), ExprKind::Ident(i) if i.lexeme == "undefined")
                    || matches!(d.kind(), ExprKind::Call(c) if c.left.as_ident().is_some_and(|i| i.lexeme == "js_undef") && c.arguments.is_empty())
            }));
            if is_rest {
                params.push(format!("...{ts}: {ty}"));
            } else if is_opt_undef {
                params.push(format!("{ts}?: {ty}"));
            } else {
                let def = p.right.as_ref().map(|d| format!(" = {}", self.expr(d))).unwrap_or_default();
                params.push(format!("{ts}: {ty}{def}"));
            }
        }
        let is_void = matches!(&f.return_type, Some(parse::components::Annotation::Unit))
            && !self.decls.raw_returns.contains_key(&f.name.lexeme);
        let ret = if let Some(raw_ret) = self.decls.raw_returns.get(&f.name.lexeme) {
            for tok in raw_ret.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                if !tok.is_empty() {
                    self.note_type_use(tok);
                }
            }
            raw_ret.clone()
        } else {
            match &f.return_type {
                Some(parse::components::Annotation::Unit) => {
                    if is_async { "Promise<void>".to_string() } else { "void".to_string() }
                }
                Some(a) => {
                    let r = self.ts_type(a, f.name.span().start());
                    if is_async { format!("Promise<{r}>") } else { r }
                }
                None => self.refuse(f.name.span().start(), "function without a return type", "an exported signature states what it returns"),
            }
        };
        let mut body = if is_void { self.stmt_block(&f.body) } else { self.tail(&f.body) };
        if exported && self.live_hooks {
            self.hooks.push(name.to_string());
            body.insert(0, format!("if (__liveSlot?.invoke) return __liveSlot.invoke({name:?}, arguments, {name});"));
        }
        self.pop_scope();
        self.mutated = prev_mut;
        self.pop_type_params();
        let exp = if exported { "export " } else { "" };
        let async_kw = if is_async { "async " } else { "" };
        [vec![format!("{exp}{async_kw}function {name}{tparams}({}): {ret} {{", params.join(", "))], indent(body), vec!["}".into()]]
            .concat()
            .join("\n")
    }

    /// Emit a top-level `let` as a `const` test fixture in `.gen.test.ts`.
    pub fn emit_let_fixture(&mut self, l: &Let, at: usize) -> Vec<String> {
        // A block fixture reassigns its own `let`s like a function body
        // does: those become `let`, not `const`.
        let prev_mut = self.mutated.clone();
        collect_mutated(&l.right, &mut self.mutated);
        let out = self.emit_let(l, at);
        self.mutated = prev_mut;
        out
    }

    // ------------------------------------------------------- statements

    /// The lines that return the value of `e`.
    pub fn tail(&mut self, e: &Expr) -> Vec<String> {
        let at = e.span().start();
        match e.kind() {
            ExprKind::Block(b) => {
                let mut lets_here = BTreeSet::new();
                for s in &b.body {
                    if let StmtKind::Let(l) = s.kind() {
                        collect_pat_names(&l.left, &mut lets_here);
                    }
                }
                self.enclosing_lets.push(lets_here);
                let mut out: Vec<String> = b.body.iter().flat_map(|s| self.stmt(s)).collect();
                match &b.yielded_expr {
                    Some(y) => out.extend(self.tail(y)),
                    None if b.body.is_empty() => out.push(self.refuse(at, "block with no value", "end it with the value it gives")),
                    None => {}
                }
                self.enclosing_lets.pop();
                out
            }
            ExprKind::If(i) => self.tail_if(i, at),
            ExprKind::Match(m) => self.tail_match(m, at),
            ExprKind::For(f) => self.stmt_for(f, at),
            ExprKind::While(w) => self.stmt_while(w, at),
            ExprKind::Loop(l) => self.stmt_loop(l, at),
            ExprKind::Absolve(a) => self.stmt_absolve(a),
            ExprKind::Catch(c) => self.stmt_catch(c),
            ExprKind::Return(r) => match &r.value {
                Some(v) => self.tail(v),
                None => vec!["return;".into()],
            },
            ExprKind::Raise(r) => vec![self.emit_raise(r)],
            _ => vec![format!("return {};", self.expr(e))],
        }
    }

    fn emit_raise(&mut self, r: &parse::Raise) -> String {
        let ty = self.prove(&r.value);
        let val = self.expr(&r.value);
        if ty == Ty::Str {
            format!("throw new Error({val});")
        } else {
            format!("throw {val};")
        }
    }

    /// `if c { a } else { b }` as an early return and what follows it.
    fn tail_if(&mut self, i: &If, at: usize) -> Vec<String> {
        if i.binding.is_some() {
            return vec![self.refuse(at, "if let", "match on the option: `null => ..`, `x? => ..`")];
        }
        let Some(else_expr) = &i.else_expr else {
            return self.stmt_if(i, at);
        };
        let cond = self.expr(&i.condition);
        self.push_scope();
        let then = self.tail(&i.main_body);
        self.pop_scope();
        let always_exits = then.last().is_some_and(|l| {
            let t = l.trim();
            t.starts_with("return ") || t == "return;" || t.starts_with("throw ")
        });
        if always_exits {
            let mut out = branch(format!("if ({cond})"), then);
            out.extend(self.tail(else_expr));
            return out;
        }
        let mut out = [vec![format!("if ({cond}) {{")], indent(then)].concat();
        match else_expr.kind() {
            ExprKind::If(nested) => {
                let rest = self.tail_if(nested, else_expr.span().start());
                out.push(format!("}} else {}", rest[0]));
                out.extend(rest[1..].iter().cloned());
            }
            _ => {
                self.push_scope();
                let el = self.tail(else_expr);
                self.pop_scope();
                out.push("} else {".into());
                out.extend(indent(el));
                out.push("}".into());
            }
        }
        out
    }

    fn tail_match(&mut self, m: &Match, at: usize) -> Vec<String> {
        if m.panic_terminator {
            return vec![self.refuse(at, "match with a `!` arm", "cover every case, or end with `_`")];
        }
        if !is_path(&m.identity) {
            return vec![self.refuse(m.identity.span().start(), "match on a computed value", "bind it with let, then match on the name")];
        }
        if let Some(guard) = m.cases.iter().find_map(|c| c.guard()) {
            return vec![self.refuse(guard.span().start(), "match guard", "use if and else inside the arm")];
        }
        let subject = self.expr(&m.identity);
        let subject_ty = self.prove(&m.identity);
        let is_null = |p: &PatKind| matches!(p, PatKind::Literal(Literal::Null));
        if m.cases.iter().any(|c| is_null(c.pat().kind()) || matches!(c.pat().kind(), PatKind::NullBind(_))) {
            return self.option_match(m, &subject, subject_ty, at);
        }

        let mut out = Vec::new();
        let on_tag = m.cases.iter().any(|c| matches!(c.pat().kind(), PatKind::Variant(_) | PatKind::TupleVariant(..) | PatKind::Struct(..)));
        let enum_name = match (&subject_ty, on_tag) {
            (Ty::Enum(name), true) => Some(name.clone()),
            (_, true) => return vec![self.refuse(m.identity.span().start(), "match on variants", "the declared types do not prove which enum this value is")],
            (Ty::Str | Ty::Int | Ty::Bool, false) => None,
            (_, false) => return vec![self.refuse(m.identity.span().start(), "match on literals", "the value is not proven to be a str, an int or a bool")],
        };
        let is_str_enum = enum_name.as_deref().is_some_and(|n| self.decls.string_enums.contains_key(n));
        let tag_field = enum_name.as_deref().map_or("tag", |n| self.decls.enum_tag_field(n));
        out.push(if on_tag && !is_str_enum {
            format!("switch ({subject}.{tag_field}) {{")
        } else {
            format!("switch ({subject}) {{")
        });
        for case in &m.cases {
            let pat_at = case.pat().span().start();
            self.push_scope();
            let mut binds = Vec::new();
            let label = match case.pat().kind() {
                PatKind::Ident(i) if i.lexeme == "_" => "default:".to_string(),
                PatKind::Literal(Literal::String(s)) if !on_tag => format!("case {}:", names::quote(s)),
                PatKind::Literal(Literal::Int(n)) if !on_tag => format!("case {n}:"),
                PatKind::Literal(Literal::True) if !on_tag => "case true:".into(),
                PatKind::Literal(Literal::False) if !on_tag => "case false:".into(),
                PatKind::Variant(path) | PatKind::TupleVariant(path, _) | PatKind::Struct(path, _) => {
                    let enum_name = enum_name.as_deref().unwrap_or_default();
                    match self.variant_of(path, enum_name) {
                        Some((variant, member)) => {
                            if is_str_enum {
                                let formatted = self.decls.variant_str(enum_name, variant).unwrap_or_else(|| variant.to_string());
                                format!("case {}:", names::quote(&formatted))
                            } else {
                                binds = self.payload_binds(case.pat().kind(), member, &subject, pat_at);
                                let tag_val = self.decls.enum_tag_value(enum_name, variant);
                                format!("case {}:", names::quote(&tag_val))
                            }
                        }
                        None => self.refuse(pat_at, "variant pattern", &format!("it does not name a variant of `{enum_name}` as `{enum_name}::Variant`")),
                    }
                }
                PatKind::Ident(i) => self.refuse(pat_at, format!("pattern `{}`", i.lexeme), "a bare name binds or names a variant; write `Enum::Variant`, a literal or `_`"),
                _ => self.refuse(pat_at, "pattern", "the subset matches `Enum::Variant`, a str, int or bool literal, `null`, `x?` and `_`"),
            };
            let body = [binds, self.tail(case.body())].concat();
            self.pop_scope();
            let braces = body.iter().any(|l| l.starts_with("const ") || l.starts_with("let "));
            out.push(format!("    {label}{}", if braces { " {" } else { "" }));
            out.extend(indent(indent(body)));
            if braces {
                out.push("    }".into());
            }
        }
        out.push("}".into());
        out
    }

    /// A `match` whose value nothing reads: a statement. Arms become an
    /// `if` / `else if` chain, not a `switch`, so a `break` or `continue`
    /// in an arm still reaches the enclosing loop.
    /// r[impl tsgen.match.statement]
    fn stmt_match(&mut self, m: &Match, at: usize) -> Vec<String> {
        if m.panic_terminator {
            return vec![self.refuse(
                at,
                "match with a `!` arm",
                "cover every case, or end with `_`",
            )];
        }
        if !is_path(&m.identity) {
            return vec![self.refuse(
                m.identity.span().start(),
                "match on a computed value",
                "bind it with let, then match on the name",
            )];
        }
        if let Some(guard) = m.cases.iter().find_map(|c| c.guard()) {
            return vec![self.refuse(
                guard.span().start(),
                "match guard",
                "use if and else inside the arm",
            )];
        }
        let subject = self.expr(&m.identity);
        let subject_ty = self.prove(&m.identity);
        let is_null = |p: &PatKind| matches!(p, PatKind::Literal(Literal::Null));
        if m.cases
            .iter()
            .any(|c| is_null(c.pat().kind()) || matches!(c.pat().kind(), PatKind::NullBind(_)))
        {
            let Ty::Opt(inner) = subject_ty else {
                return vec![self.refuse(
                    at,
                    "match on null",
                    "the value is not declared as an option",
                )];
            };
            let null_arm = m.cases.iter().find(|c| is_null(c.pat().kind()));
            let bind_arm = m.cases.iter().find_map(|c| match c.pat().kind() {
                PatKind::NullBind(inner) => inner.as_ident().map(|i| (i, c)),
                _ => None,
            });
            let (Some(null_arm), Some((binder, bind_arm)), 2) = (null_arm, bind_arm, m.cases.len())
            else {
                return vec![self.refuse(
                    at,
                    "match on an option",
                    "write exactly two arms: `null => ..` and `name? => ..`",
                )];
            };
            self.push_scope();
            let on_null = self.effect(null_arm.body());
            self.pop_scope();
            self.push_scope();
            let mut on_some = Vec::new();
            if m.identity
                .as_ident()
                .is_some_and(|i| i.lexeme == binder.lexeme)
            {
                self.scopes
                    .last_mut()
                    .unwrap()
                    .vars
                    .insert(binder.lexeme.clone(), *inner);
            } else if binder.lexeme != "_" {
                let ts = self.declare(binder, *inner);
                on_some.push(format!("const {ts} = {subject};"));
            }
            on_some.extend(self.effect(bind_arm.body()));
            self.pop_scope();
            return match (on_null.is_empty(), on_some.is_empty()) {
                (true, true) => Vec::new(),
                (true, false) => branch(format!("if ({subject} != null)"), on_some),
                (false, true) => branch(format!("if ({subject} == null)"), on_null),
                (false, false) => [
                    vec![format!("if ({subject} == null) {{")],
                    indent(on_null),
                    vec!["} else {".into()],
                    indent(on_some),
                    vec!["}".into()],
                ]
                .concat(),
            };
        }
        let on_tag = m.cases.iter().any(|c| {
            matches!(
                c.pat().kind(),
                PatKind::Variant(_) | PatKind::TupleVariant(..) | PatKind::Struct(..)
            )
        });
        let enum_name = match (&subject_ty, on_tag) {
            (Ty::Enum(name), true) => Some(name.clone()),
            (_, true) => {
                return vec![self.refuse(
                    m.identity.span().start(),
                    "match on variants",
                    "the declared types do not prove which enum this value is",
                )];
            }
            (Ty::Str | Ty::Int | Ty::Bool, false) => None,
            (_, false) => {
                return vec![self.refuse(
                    m.identity.span().start(),
                    "match on literals",
                    "the value is not proven to be a str, an int or a bool",
                )];
            }
        };
        let is_str_enum = enum_name
            .as_deref()
            .is_some_and(|n| self.decls.string_enums.contains_key(n));
        let tag_field = enum_name
            .as_deref()
            .map_or("tag", |n| self.decls.enum_tag_field(n))
            .to_string();
        let tested = if on_tag && !is_str_enum {
            format!("{subject}.{tag_field}")
        } else {
            subject.clone()
        };
        let mut out: Vec<String> = Vec::new();
        let mut closed = false;
        for case in &m.cases {
            if closed {
                // An arm after `_` never runs; Lina warns about it.
                break;
            }
            let pat_at = case.pat().span().start();
            self.push_scope();
            let mut binds = Vec::new();
            let cond = match case.pat().kind() {
                PatKind::Ident(i) if i.lexeme == "_" => None,
                PatKind::Literal(Literal::String(s)) if !on_tag => Some(format!("{tested} === {}", names::quote(s))),
                PatKind::Literal(Literal::Int(n)) if !on_tag => Some(format!("{tested} === {n}")),
                PatKind::Literal(Literal::True) if !on_tag => Some(format!("{tested} === true")),
                PatKind::Literal(Literal::False) if !on_tag => Some(format!("{tested} === false")),
                PatKind::Variant(path) | PatKind::TupleVariant(path, _) | PatKind::Struct(path, _) => {
                    let enum_name = enum_name.as_deref().unwrap_or_default();
                    match self.variant_of(path, enum_name) {
                        Some((variant, member)) => {
                            let value = if is_str_enum {
                                self.decls.variant_str(enum_name, variant).unwrap_or_else(|| variant.to_string())
                            } else {
                                binds = self.payload_binds(case.pat().kind(), member, &subject, pat_at);
                                self.decls.enum_tag_value(enum_name, variant)
                            };
                            Some(format!("{tested} === {}", names::quote(&value)))
                        }
                        None => Some(self.refuse(pat_at, "variant pattern", &format!("it does not name a variant of `{enum_name}` as `{enum_name}::Variant`"))),
                    }
                }
                PatKind::Ident(i) => Some(self.refuse(pat_at, format!("pattern `{}`", i.lexeme), "a bare name binds or names a variant; write `Enum::Variant`, a literal or `_`")),
                _ => Some(self.refuse(pat_at, "pattern", "the subset matches `Enum::Variant`, a str, int or bool literal, `null`, `x?` and `_`")),
            };
            let body = [binds, self.effect(case.body())].concat();
            self.pop_scope();
            let head = match (&cond, out.is_empty()) {
                (Some(c), true) => format!("if ({c}) {{"),
                (Some(c), false) => format!("}} else if ({c}) {{"),
                (None, true) => "{".to_string(),
                (None, false) => "} else {".to_string(),
            };
            closed = cond.is_none();
            out.push(head);
            out.extend(indent(body));
        }
        if !out.is_empty() {
            out.push("}".into());
        }
        out
    }

    /// An expression whose value nothing reads, as statements: a match
    /// arm's body, or the last expression of a block in statement place.
    fn effect(&mut self, e: &Expr) -> Vec<String> {
        let at = e.span().start();
        match e.kind() {
            ExprKind::Block(_) => self.stmt_block(e),
            ExprKind::If(i) => self.stmt_if(i, at),
            ExprKind::Match(m) => self.stmt_match(m, at),
            ExprKind::For(f) => self.stmt_for(f, at),
            ExprKind::While(w) => self.stmt_while(w, at),
            ExprKind::Loop(l) => self.stmt_loop(l, at),
            ExprKind::Return(_) => self.tail(e),
            ExprKind::Raise(r) => vec![self.emit_raise(r)],
            ExprKind::Absolve(a) => self.stmt_absolve(a),
            ExprKind::Catch(c) => self.stmt_catch(c),
            ExprKind::Continue(_) if self.loop_depth > 0 => vec!["continue;".into()],
            ExprKind::Break(_) if self.loop_depth > 0 => vec!["break;".into()],
            ExprKind::Literal(Literal::Unit) => Vec::new(),
            ExprKind::Collect(c) if !self.collects.is_empty() => self.collect_push(&c.value),
            ExprKind::Call(c)
                if matches!(
                    c.left.as_ident().map(|i| i.lexeme.as_str()),
                    Some("js_finally")
                ) && c.arguments.len() == 2 =>
            {
                self.stmt_js_finally(&c.arguments[0].value, &c.arguments[1].value)
            }
            ExprKind::Call(c) => match self.dict_effect(c) {
                Some(line) => vec![line],
                None => vec![format!("{};", self.expr(e))],
            },
            ExprKind::Grouping(g) => self.effect(&g.inner),
            other => vec![self.refuse(
                at,
                format!("{} as a statement", kind_name(other)),
                "this arm gives a value that nothing reads",
            )],
        }
    }

    /// `collect v` inside a comprehension: push `v` onto the innermost
    /// comprehension's array, and join its type into the element type.
    fn collect_push(&mut self, v: &Expr) -> Vec<String> {
        if self.collects.is_empty() {
            return vec![self.refuse(
                v.span().start(),
                "collect",
                "it stands outside a comprehension",
            )];
        }
        // Emit first: a nested comprehension records its type as it is
        // emitted, and the outer one's element type reads it.
        let value = self.expr(v);
        let ty = self.prove(v);
        let (out, acc) = self.collects.last_mut().expect("checked above");
        *acc = Some(match acc.take() {
            None => ty,
            Some(prev) => prev.join(ty),
        });
        vec![format!("{out}.push({value});")]
    }

    /// `[e for x in xs if p]` (the parser's `for … collect` loop) as an
    /// IIFE that pushes each value onto one array. Each clause keeps its
    /// own lowering: a range loop counts, an `if` guards, a second `for`
    /// nests. r[impl tsgen.comprehension]
    fn comprehension(&mut self, e: &Expr, f: &parse::For) -> (String, u8) {
        let out = if self.collects.is_empty() {
            "$out".to_string()
        } else {
            format!("$out{}", self.collects.len())
        };
        self.collects.push((out.clone(), None));
        // A `break` inside the IIFE cannot reach a loop outside it.
        let outer_loops = std::mem::replace(&mut self.loop_depth, 0);
        self.push_scope();
        let body = self.stmt_for(f, e.span().start());
        self.pop_scope();
        self.loop_depth = outer_loops;
        let elem = self
            .collects
            .pop()
            .and_then(|(_, t)| t)
            .unwrap_or(Ty::Unknown);
        let elem_ts = match elem.ts().filter(|_| elem != Ty::Unknown) {
            Some(t) => {
                for word in t.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$')) {
                    if !word.is_empty() {
                        self.note_type_use(word);
                    }
                }
                if matches!(elem, Ty::Opt(_) | Ty::Union(_) | Ty::Fn(..)) {
                    format!("({t})[]")
                } else {
                    format!("{t}[]")
                }
            }
            None => "any[]".to_string(),
        };
        self.block_tys
            .insert(e.span().start(), Ty::List(Box::new(elem)));
        let lines = [
            vec![format!("const {out}: {elem_ts} = [];")],
            body,
            vec![format!("return {out};")],
        ]
        .concat();
        if expr_has_await(e) {
            (
                format!(
                    "(await (async () => {{\n{}\n}})())",
                    indent(lines).join("\n")
                ),
                P_PRIMARY,
            )
        } else {
            (
                format!("(() => {{\n{}\n}})()", indent(lines).join("\n")),
                P_POSTFIX,
            )
        }
    }

    /// `a..b` and `a..=b` as a value: the list of ints from `a`, ending
    /// before `b` (or at `b`). A range that runs backward is empty.
    /// r[impl tsgen.range.value]
    fn range_value(&mut self, r: &parse::Range, at: usize) -> (String, u8) {
        let (st, et) = (
            self.prove(&r.start).unwrap_nullish(),
            self.prove(&r.end).unwrap_nullish(),
        );
        let int_like = |t: &Ty| matches!(t, Ty::Int | Ty::Any | Ty::Unknown);
        if !int_like(&st) || !int_like(&et) {
            return (
                self.refuse(at, "range", "both ends must be proven ints"),
                P_PRIMARY,
            );
        }
        let plus_one = if r.inclusive { " + 1" } else { "" };
        let zero = matches!(r.start.kind(), ExprKind::Literal(Literal::Int(0)));
        let start = self.wrap(&r.start, P_ADDITIVE + 1);
        let end = self.wrap(&r.end, P_ADDITIVE);
        let simple = |t: &str| {
            !t.is_empty()
                && t.chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '$')
        };
        if zero {
            return (
                format!("Array.from({{ length: Math.max(0, {end}{plus_one}) }}, (_, i) => i)"),
                P_POSTFIX,
            );
        }
        if simple(start.as_str()) && simple(end.as_str()) {
            return (
                format!(
                    "Array.from({{ length: Math.max(0, {end} - {start}{plus_one}) }}, (_, i) => {start} + i)"
                ),
                P_POSTFIX,
            );
        }
        // Each end is emitted once, above, and passed in.
        (
            format!(
                "((a: number, b: number) => Array.from({{ length: Math.max(0, b - a{plus_one}) }}, (_, i) => a + i))({start}, {end})"
            ),
            P_POSTFIX,
        )
    }

    /// `a < b` on two strs. Lina orders strs by code point (Rust's byte
    /// order); TypeScript's `<` orders UTF-16 code units, and the two
    /// differ when one side holds a char past U+FFFF. Beside a literal with
    /// no char at or past U+D800 they agree, so that case stays `<`.
    /// r[impl tsgen.str.order]
    fn str_order(&mut self, eq: &parse::Equality) -> (String, u8) {
        let plain_literal = |e: &Expr| matches!(e.kind(), ExprKind::Literal(Literal::String(s)) if s.chars().all(|c| (c as u32) < 0xD800));
        if plain_literal(&eq.left) || plain_literal(&eq.right) {
            return (
                format!(
                    "{} {} {}",
                    self.wrap(&eq.left, P_RELATIONAL + 1),
                    eq.op,
                    self.wrap(&eq.right, P_RELATIONAL + 1)
                ),
                P_RELATIONAL,
            );
        }
        let (a, b) = (self.expr(&eq.left), self.expr(&eq.right));
        let cmp = "((a: string, b: string): number => { let i = 0; while (i < a.length && i < b.length && a.charCodeAt(i) === b.charCodeAt(i)) i++; \
                   if (i === a.length || i === b.length) return a.length - b.length; let x = a.charCodeAt(i); let y = b.charCodeAt(i); \
                   if (x >= 0xd800 && y >= 0xd800) { x += x >= 0xe000 ? -0x800 : 0x2000; y += y >= 0xe000 ? -0x800 : 0x2000; } return x - y; })";
        (format!("{cmp}({a}, {b}) {} 0", eq.op), P_RELATIONAL)
    }

    /// `d.insert(k, v)` and `d.remove(k)` on a dict whose value nothing
    /// reads: a plain write or `delete`. r[impl tsgen.dict.effects]
    fn dict_effect(&mut self, c: &Call) -> Option<String> {
        let ExprKind::Access(Access::Dot {
            left,
            right,
            kind: AccessKind::Direct,
        }) = c.left.kind()
        else {
            return None;
        };
        let m = right.as_ident()?;
        if !matches!(self.prove(left), Ty::Dict(_)) {
            return None;
        }
        match (m.lexeme.as_str(), c.arguments.as_slice()) {
            ("insert", [k, v]) => {
                let d = self.wrap(left, P_POSTFIX);
                let (k, v) = (self.expr(&k.value), self.expr(&v.value));
                Some(format!("{d}[{k}] = {v};"))
            }
            ("remove", [k]) => {
                let d = self.wrap(left, P_POSTFIX);
                let k = self.expr(&k.value);
                Some(format!("delete {d}[{k}];"))
            }
            _ => None,
        }
    }

    /// A match on an option: one `null` arm and one `x?` arm.
    fn option_match(&mut self, m: &Match, subject: &str, subject_ty: Ty, at: usize) -> Vec<String> {
        let Ty::Opt(inner) = subject_ty else {
            return vec![self.refuse(at, "match on null", "the value is not declared as an option")];
        };
        let null_arm = m.cases.iter().find(|c| matches!(c.pat().kind(), PatKind::Literal(Literal::Null)));
        let bind_arm = m.cases.iter().find_map(|c| match c.pat().kind() {
            PatKind::NullBind(inner) => inner.as_ident().map(|i| (i, c)),
            _ => None,
        });
        let (Some(null_arm), Some((binder, bind_arm)), 2) = (null_arm, bind_arm, m.cases.len()) else {
            return vec![self.refuse(at, "match on an option", "write exactly two arms: `null => ..` and `name? => ..`")];
        };
        self.push_scope();
        let on_null = self.tail(null_arm.body());
        self.pop_scope();
        let mut out = branch(format!("if ({subject} == null)"), on_null);
        let same_name = m.identity.as_ident().is_some_and(|i| i.lexeme == binder.lexeme);
        if same_name {
            self.scopes.last_mut().unwrap().vars.insert(binder.lexeme.clone(), *inner);
        } else {
            let ts = self.declare(binder, *inner);
            out.push(format!("const {ts} = {subject};"));
        }
        out.extend(self.tail(bind_arm.body()));
        out
    }

    /// Value-position match on a path when every arm yields a simple value.
    fn value_match(&mut self, m: &Match, at: usize) -> Option<String> {
        if m.panic_terminator || !is_path(&m.identity) || m.cases.iter().any(|c| c.guard().is_some()) {
            return None;
        }
        let subject_ty = self.prove(&m.identity);
        let is_null = |p: &PatKind| matches!(p, PatKind::Literal(Literal::Null));
        if m.cases.iter().any(|c| is_null(c.pat().kind()) || matches!(c.pat().kind(), PatKind::NullBind(_))) {
            let Ty::Opt(inner) = subject_ty else { return None };
            let null_arm = m.cases.iter().find(|c| is_null(c.pat().kind()))?;
            let (binder, bind_arm) = m.cases.iter().find_map(|c| match c.pat().kind() {
                PatKind::NullBind(p) => p.as_ident().map(|i| (i, c)),
                _ => None,
            })?;
            if m.cases.len() != 2 {
                return None;
            }
            let same_name = m.identity.as_ident().is_some_and(|i| i.lexeme == binder.lexeme);
            let a = yielded(null_arm.body())?;
            let b = yielded(bind_arm.body())?;
            let subj = self.expr(&m.identity);
            let a_ts = self.wrap(a, P_COALESCE);
            self.push_scope();
            let b_ts = if same_name {
                self.scopes.last_mut().unwrap().vars.insert(binder.lexeme.clone(), *inner);
                self.wrap(b, P_TERNARY)
            } else {
                let ts_b = self.declare(binder, *inner);
                let inner_expr = self.wrap(b, P_TERNARY);
                let body = if inner_expr.starts_with('{') { format!("({inner_expr})") } else { inner_expr };
                format!("(({ts_b}) => {body})({subj})")
            };
            self.pop_scope();
            return Some(format!("{subj} == null ? {a_ts} : {b_ts}"));
        }

        let is_str_enum = matches!(&subject_ty, Ty::Enum(n) if self.decls.string_enums.contains_key(n));
        if !is_str_enum && !matches!(subject_ty, Ty::Str | Ty::Int | Ty::Bool) {
            return None;
        }
        let enum_name = match &subject_ty {
            Ty::Enum(n) => Some(n.clone()),
            _ => None,
        };
        let subj = self.expr(&m.identity);
        let mut pairs: Vec<(Option<String>, String)> = Vec::new();
        for case in &m.cases {
            let body = yielded(case.body())?;
            let cond = match case.pat().kind() {
                PatKind::Ident(i) if i.lexeme == "_" => None,
                PatKind::Literal(Literal::String(s)) if !is_str_enum => Some(format!("{subj} === {}", names::quote(s))),
                PatKind::Literal(Literal::Int(n)) if !is_str_enum => Some(format!("{subj} === {n}")),
                PatKind::Literal(Literal::True) if !is_str_enum => Some(format!("{subj} === true")),
                PatKind::Literal(Literal::False) if !is_str_enum => Some(format!("{subj} === false")),
                PatKind::Variant(path) if is_str_enum => {
                    let en = enum_name.as_deref()?;
                    let (v, _) = self.variant_of(path, en)?;
                    let formatted = self.decls.variant_str(en, v)?;
                    Some(format!("{subj} === {}", names::quote(&formatted)))
                }
                _ => return None,
            };
            pairs.push((cond, self.wrap(body, P_COALESCE)));
        }
        if pairs.is_empty() {
            let _ = at;
            return None;
        }
        let mut iter = pairs.into_iter().rev();
        let (_, mut acc) = iter.next()?;
        for (cond, val) in iter {
            let cond = cond?;
            acc = format!("{cond} ? {val} : {acc}");
        }
        Some(acc)
    }

    fn variant_of(&self, path: &Expr, enum_name: &str) -> Option<(&'a str, &'a Member)> {
        let ExprKind::Access(Access::DoubleColon { left, right }) = path.kind() else { return None };
        if self.decls.path_name(left)? != enum_name {
            return None;
        }
        let (name, member) = self.decls.enums.get(enum_name)?.members.iter().find(|(v, _)| v.lexeme == right.lexeme)?;
        Some((name.lexeme.as_str(), member))
    }

    fn payload_binds(&mut self, pat: &PatKind, member: &Member, subject: &str, at: usize) -> Vec<String> {
        let mut out = Vec::new();
        match (pat, member) {
            (PatKind::Variant(_), _) => {}
            (PatKind::TupleVariant(_, pats), Member::Tuple(payload)) if pats.len() == payload.len() => {
                for (i, (p, a)) in pats.iter().zip(payload).enumerate() {
                    match p.as_ident() {
                        Some(name) if name.lexeme == "_" => {}
                        Some(name) => {
                            let ts = self.declare(name, self.decls.ty(a));
                            out.push(format!("const {ts} = {subject}._{i};"));
                        }
                        None => drop(self.refuse(p.span().start(), "nested pattern", "bind the payload to a name, then match on the name")),
                    }
                }
            }
            (PatKind::Struct(_, pats), Member::Struct(fields)) => {
                for (field, p) in pats {
                    let declared = fields.iter().find(|f| matches!(&f.name, FieldKey::Ident(i) if i.lexeme == *field));
                    match (p.as_ident(), declared) {
                        (Some(name), Some(_)) if name.lexeme == "_" => {}
                        (Some(name), Some(declared)) => {
                            let ts = self.declare(name, self.decls.ty(&declared.annotation));
                            out.push(format!("const {ts} = {subject}.{field};"));
                        }
                        (None, _) => drop(self.refuse(p.span().start(), "nested pattern", "bind the field to a name, then match on the name")),
                        (_, None) => drop(self.refuse(p.span().start(), format!("field `{field}`"), "the variant does not declare it")),
                    }
                }
            }
            _ => drop(self.refuse(at, "variant pattern", "its shape is not the shape the enum declares")),
        }
        out
    }

    pub fn stmt(&mut self, s: &Stmt) -> Vec<String> {
        let at = s.span().start();
        match s.kind() {
            StmtKind::Let(l) => self.emit_let(l, at),
            StmtKind::Assignment(a) => self.stmt_assign(a, at),
            StmtKind::Expr(e) => match e.kind() {
                ExprKind::If(i) => self.stmt_if(i, at),
                ExprKind::Return(_) => self.tail(e),
                ExprKind::Raise(r) => vec![self.emit_raise(r)],
                ExprKind::Absolve(a) => self.stmt_absolve(a),
                ExprKind::Catch(c) => self.stmt_catch(c),
                ExprKind::For(f) => self.stmt_for(f, at),
                ExprKind::While(w) => self.stmt_while(w, at),
                ExprKind::Loop(l) => self.stmt_loop(l, at),
                ExprKind::Match(m) => self.stmt_match(m, at),
                ExprKind::Collect(c) if !self.collects.is_empty() => self.collect_push(&c.value),
                ExprKind::Continue(_) if self.loop_depth > 0 => vec!["continue;".into()],
                ExprKind::Break(_) if self.loop_depth > 0 => vec!["break;".into()],
                ExprKind::Block(_) => {
                    [vec!["{".into()], indent(self.stmt_block(e)), vec!["}".into()]].concat()
                }
                ExprKind::Call(c) if matches!(c.left.as_ident().map(|i| i.lexeme.as_str()), Some("js_finally")) && c.arguments.len() == 2 => {
                    self.stmt_js_finally(&c.arguments[0].value, &c.arguments[1].value)
                }
                ExprKind::Call(c) => match self.dict_effect(c) {
                    Some(line) => vec![line],
                    None => vec![format!("{};", self.expr(e))],
                },
                ExprKind::Grouping(g) => vec![format!("{};", self.expr(&g.inner))],
                other => vec![self.refuse(at, format!("{} as a statement", kind_name(other)), "nothing in the subset has an effect, so its value would be lost")],
            },
            other => vec![self.refuse(at, format!("{} inside a function", stmt_name(other)), "outside the subset")],
        }
    }

    fn emit_let(&mut self, l: &Let, at: usize) -> Vec<String> {
        if l.else_branch.is_some() {
            return vec![self.refuse(at, "let else", "match on the option")];
        }
        let is_rec_closure = matches!(l.right.kind(), ExprKind::Closure(_))
            || matches!(
                l.right.kind(),
                ExprKind::Call(c) if c.left.as_ident().is_some_and(|i| i.lexeme == "js_async")
            );
        // `let thumb = thumb(x)` reads the imported `thumb` in Lina. In
        // TypeScript the right side sees the new `const thumb` before it is
        // set, a ReferenceError. A recursive closure (`let tick = |...| { ... tick ... }`)
        // intentionally captures its own binding after initialization.
        // r[impl tsgen.name.import-shadow]
        if !is_rec_closure
            && let Some(name) = l.left.as_ident()
            && self.lookup(&name.lexeme).is_none()
            && self.imported_value_named(&names::camel(&name.lexeme)) == Some(name.lexeme.as_str())
            && mentions_name(&l.right, &name.lexeme)
        {
            let why = format!(
                "the value reads the imported `{0}`, but in TypeScript it would read the new local `{0}` before it is set; give the local another name",
                name.lexeme
            );
            return vec![self.refuse(name.span().start(), format!("name `{}`", name.lexeme), &why)];
        }
        if is_rec_closure {
            if let Some(name) = l.left.as_ident() {
                if name.lexeme != "_" {
                    let (ty, note) = match (&l.annotation, l.right.kind()) {
                        (Some(a), _) => (self.decls.ty(a), format!(": {}", self.ts_type(a, at))),
                        // `let f = |i: int| -> int { … }` types its calls by the
                        // closure's own signature, so `f(i).to_float()` ejects
                        // like any other int.
                        (None, ExprKind::Closure(c)) if c.return_type.is_some() => {
                            let params = c.parameters.iter().map(|p| p.annotation.as_ref().map_or(Ty::Unknown, |a| self.decls.ty(a))).collect();
                            let ret = c.return_type.as_ref().map_or(Ty::Unknown, |a| if *a == parse::components::Annotation::Unit { Ty::Null } else { self.decls.ty(a) });
                            (Ty::Fn(params, Box::new(ret)), String::new())
                        }
                        (None, _) => (Ty::Any, String::new()),
                    };
                    let kw = if self.mutated.contains(&name.lexeme) { "let" } else { "const" };
                    let ts_name = self.declare(name, ty);
                    let value = self.expr(&l.right);
                    return vec![format!("{kw} {ts_name}{note} = {value};")];
                }
            }
        }
        let value = self.expr(&l.right);
        // Tuple destructuring: `let (a, b) = expr;`
        if let PatKind::Tuple(pats) = l.left.kind() {
            let rhs_ty = l.annotation.as_ref().map_or_else(|| self.prove(&l.right), |a| self.decls.ty(a));
            let elem_tys = match rhs_ty {
                Ty::Tuple(ts) => ts,
                _ => vec![],
            };
            let mut names_out = Vec::new();
            let mut any_mut = false;
            for (i, p) in pats.iter().enumerate() {
                let Some(id) = p.as_ident() else {
                    return vec![self.refuse(p.span().start(), "nested tuple pattern", "bind flat names in tuple destructuring")];
                };
                if id.lexeme == "_" {
                    names_out.push(String::new());
                } else {
                    if self.mutated.contains(&id.lexeme) {
                        any_mut = true;
                    }
                    let ety = elem_tys.get(i).cloned().unwrap_or(Ty::Unknown);
                    names_out.push(self.declare(id, ety));
                }
            }
            let kw = if any_mut { "let" } else { "const" };
            return vec![format!("{kw} [{}] = {value};", names_out.join(", "))];
        }
        // Struct destructuring: `let Foo { a, b = x } = expr;`
        if let PatKind::Struct(path, fields) = l.left.kind() {
            let rhs_ty = l.annotation.as_ref().map_or_else(|| self.prove(&l.right), |a| self.decls.ty(a));
            let struct_name = path
                .as_ident()
                .map(|i| i.lexeme.clone())
                .or_else(|| match rhs_ty {
                    Ty::Struct(s) => Some(s),
                    _ => None,
                });
            let struct_decl = struct_name.as_deref().and_then(|sn| self.decls.structs.get(sn)).cloned();
            let mut entries_out = Vec::new();
            let mut any_mut = false;
            for (fname, pat) in fields {
                let Some(id) = pat.as_ident() else {
                    return vec![self.refuse(pat.span().start(), "nested struct pattern", "bind flat names in struct destructuring")];
                };
                if id.lexeme == "_" {
                    continue;
                }
                if self.mutated.contains(&id.lexeme) {
                    any_mut = true;
                }
                let fty = struct_decl
                    .as_ref()
                    .and_then(|s| s.fields.iter().find(|f| field_name(f) == Some(fname.as_str())))
                    .map(|f| self.decls.ty(&f.annotation))
                    .unwrap_or(Ty::Unknown);
                let ts_field = struct_name
                    .as_deref()
                    .and_then(|sn| self.decls.renamed_fields.get(sn))
                    .and_then(|m| m.get(fname))
                    .map(String::as_str)
                    .unwrap_or(fname.as_str());
                let ts_var = self.declare(id, fty);
                if ts_field == ts_var {
                    entries_out.push(ts_var);
                } else {
                    entries_out.push(format!("{ts_field}: {ts_var}"));
                }
            }
            if entries_out.is_empty() {
                return vec![format!("void ({value});")];
            }
            let kw = if any_mut { "let" } else { "const" };
            return vec![format!("{kw} {{ {} }} = {value};", entries_out.join(", "))];
        }
        let Some(name) = l.left.as_ident() else {
            return vec![self.refuse(at, "destructuring let", "bind one name or a flat tuple per let")];
        };
        if name.lexeme == "_" {
            return vec![format!("void ({value});")];
        }
        let (ty, note) = match &l.annotation {
            Some(a) => (self.decls.ty(a), format!(": {}", self.ts_type(a, at))),
            None => {
                let ty = self.prove(&l.right);
                let skip_annot = matches!(&ty, Ty::Opt(_) | Ty::Union(_))
                    || matches!(&ty, Ty::Struct(s) if s == "Promise" || self.decls.structs.get(s).is_some_and(|st| !st.type_params.is_empty()));
                let note = if skip_annot {
                    String::new()
                } else {
                    let t = ty.ts().filter(|_| ty.names_a_type());
                    // An inferred annotation can name an imported type the
                    // source never spells (`let s = frStats(r)` gives
                    // `const s: FrStats`), so its names count as type uses.
                    if let Some(t) = &t {
                        for word in t.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$')) {
                            if !word.is_empty() {
                                self.note_type_use(word);
                            }
                        }
                    }
                    t.map_or(String::new(), |t| format!(": {t}"))
                };
                (ty, note)
            }
        };
        let is_mut = self.mutated.contains(&name.lexeme);
        let ts = self.declare(name, ty);
        let kw = if is_mut { "let" } else { "const" };
        vec![format!("{kw} {ts}{note} = {value};")]
    }

    #[allow(dead_code)]
    fn is_effect_call(&self, call: &Call) -> bool {
        match call.left.kind() {
            ExprKind::Access(Access::Dot { left, right, kind: AccessKind::Direct }) => {
                let Some(m) = right.as_ident() else { return false };
                let recv = self.prove(left);
                match (m.lexeme.as_str(), &recv) {
                    ("push" | "pop" | "shift" | "unshift" | "splice" | "extend" | "reverse" | "sort_in_place", Ty::List(_)) => return true,
                    ("insert" | "remove", Ty::Dict(_)) => return true,
                    ("set" | "delete" | "clear", Ty::Map(..)) => return true,
                    ("add" | "delete" | "clear", Ty::Set(_)) => return true,
                    ("set", Ty::Bytes | Ty::TypedArray(_)) => return true,
                    _ => {}
                }
                if let Ty::Struct(s) = &recv {
                    if let Some(ann) = self.decls.field(s, &m.lexeme) {
                        return matches!(self.decls.ty(ann), Ty::Fn(_, _));
                    }
                    if let Some(meth) = self.decls.impl_method(s, &m.lexeme) {
                        return matches!(meth.return_type, Some(parse::components::Annotation::Unit) | None);
                    }
                    if self.decls.extern_structs.contains(s) {
                        return true;
                    }
                }
                if matches!(&recv, Ty::Any) {
                    return true;
                }
                if matches!(m.lexeme.as_str(), "for_each" | "fill" | "copy_within") {
                    return true;
                }
                false
            }
            ExprKind::Access(Access::DoubleColon { left, right }) => {
                if let Some(cls) = left.as_ident() {
                    return self.decls.globals.contains_key(&cls.lexeme)
                        || self.decls.imported.contains_key(&cls.lexeme)
                        || self.decls.impl_method(&cls.lexeme, &right.lexeme).is_some();
                }
                false
            }
            ExprKind::Access(Access::Dot { kind: AccessKind::Option, .. }) => true,
            ExprKind::Ident(i) => {
                if matches!(i.lexeme.as_str(), "await_js" | "__await" | "__opt_call" | "js_delete" | "js_opt_call" | "js_finally" | "obj_assign" | "js_method" | "js_method_typed" | "js_call_typed") {
                    return true;
                }
                if self.decls.imported.contains_key(&i.lexeme) || self.decls.globals.contains_key(&i.lexeme) {
                    return true;
                }
                if let Some(f) = self.decls.fns.get(&i.lexeme) {
                    return matches!(f.return_type, Some(parse::components::Annotation::Unit));
                }
                matches!(self.lookup(&i.lexeme), Some(Ty::Fn(_, _) | Ty::Any))
            }
            _ => false,
        }
    }

    fn stmt_assign(&mut self, a: &parse::Assignment, at: usize) -> Vec<String> {
        let lhs = match a.left.kind() {
            ExprKind::Ident(id) => {
                if self.lookup(&id.lexeme).is_none()
                    && !self.decls.mutable_consts.contains(&id.lexeme)
                    && !(self.closure_depth > 0 && self.has_enclosing_let(&id.lexeme))
                {
                    return vec![self.refuse(at, format!("assignment to `{}`", id.lexeme), "only local variables or `@ts(mutable)` consts can be reassigned")];
                }
                names::camel(&id.lexeme)
            }
            ExprKind::Access(Access::Dot { left, right, kind: AccessKind::Direct }) => {
                if let Some(error) = self.invalid_dot_member(right) {
                    return vec![error];
                }
                let Some(field) = right.as_ident() else {
                    return vec![self.refuse(at, "assignment target", "assign to a named field")];
                };
                format!("{}.{}", self.wrap(left, P_POSTFIX), field.lexeme)
            }
            ExprKind::Access(Access::Square { left, key, kind: AccessKind::Direct }) => {
                match self.prove(left) {
                    Ty::List(_) | Ty::Bytes | Ty::TypedArray(_) if matches!(self.prove(key), Ty::List(_) | Ty::TypedArray(_) | Ty::Bytes) => {
                        let op = match a.op {
                            AssignmentOp::Identity => "=",
                            AssignmentOp::PlusEqual => "+=",
                            _ => return vec![self.refuse(at, "scatter", "use = or +=")],
                        };
                        let positions = if matches!(self.prove(key), Ty::List(t) if *t == Ty::Bool) {
                            "if (k.length !== x.length) throw new RangeError(); const p = k.flatMap((b: boolean, i: number) => b ? [i] : []);"
                        } else {
                            "const p = Array.from(k);"
                        };
                        let kt = self.prove(key).ts().unwrap_or_else(|| "number[]".into());
                        let x = self.expr_arg(left);
                        let k = self.expr_arg(key);
                        let v = self.expr_arg(&a.right);
                        return vec![format!("((x: any, k: {kt}, v: ArrayLike<any>) => {{ {positions} if (p.length !== v.length || p.some(i => !Number.isInteger(i) || i < 0 || i >= x.length)) throw new RangeError(); const values = Array.from(v); for (let j = 0; j < p.length; j++) x[p[j]] {op} values[j]; }})({x}, {k}, {v});")];
                    }
                    Ty::Dict(_) | Ty::List(_) | Ty::Bytes | Ty::TypedArray(_) | Ty::Struct(_) | Ty::Any | Ty::Json | Ty::Unknown | Ty::Opt(_) => {
                        format!("{}[{}]", self.wrap(left, P_POSTFIX), self.expr(key))
                    }
                    _ => return vec![self.refuse(at, "index assignment", "target must be a list, dict, Bytes, or typed array")],
                }
            }
            _ => return vec![self.refuse(at, "assignment target", "assign to a local variable, field, or index")],
        };
        if matches!(a.op, AssignmentOp::PlusEqual) && matches!(self.prove(&a.left), Ty::List(_)) {
            // r[impl tsgen.list.concat]
            return vec![self.refuse(
                at,
                "`+=` on a list",
                "TypeScript `+=` joins the two lists' text; write `xs = xs + ys` or `xs.push(y)`",
            )];
        }
        let rhs = self.expr(&a.right);
        let op = match a.op {
            AssignmentOp::Identity => "=",
            AssignmentOp::PlusEqual => "+=",
            AssignmentOp::MinusEqual => "-=",
            AssignmentOp::StarEqual => "*=",
            AssignmentOp::SlashEqual => "/=",
            AssignmentOp::ModEqual => "%=",
            AssignmentOp::AndEqual => "&=",
            AssignmentOp::OrEqual => "|=",
            AssignmentOp::XorEqual => "^=",
            AssignmentOp::NullCoalescenceEqual => "??=",
            _ => return vec![self.refuse(at, format!("assignment `{}`", a.op), "unsupported compound assignment")],
        };
        vec![format!("{lhs} {op} {rhs};")]
    }

    fn stmt_js_finally(&mut self, try_arg: &Expr, fin_arg: &Expr) -> Vec<String> {
        let try_body = match try_arg.kind() {
            ExprKind::Closure(c) => self.stmt_block(&c.body),
            ExprKind::Block(_) => self.stmt_block(try_arg),
            _ => vec![format!("{};", self.expr(try_arg))],
        };
        let fin_body = match fin_arg.kind() {
            ExprKind::Closure(c) => self.stmt_block(&c.body),
            ExprKind::Block(_) => self.stmt_block(fin_arg),
            _ => vec![format!("{};", self.expr(fin_arg))],
        };
        let mut out = vec!["try {".into()];
        out.extend(indent(try_body));
        out.push("} finally {".into());
        out.extend(indent(fin_body));
        out.push("}".into());
        out
    }

    fn stmt_absolve(&mut self, a: &parse::Absolve) -> Vec<String> {
        let left = match a.left.kind() {
            ExprKind::Grouping(g) => &g.inner,
            _ => &a.left,
        };
        let try_body = self.stmt_block(left);
        let (catch_head, catch_body) = self.absolve_handler(a, false);
        let mut out = vec!["try {".into()];
        out.extend(indent(try_body));
        out.push(catch_head);
        out.extend(indent(catch_body));
        out.push("}".into());
        out
    }

    fn stmt_catch(&mut self, c: &parse::Catch) -> Vec<String> {
        let body = match c.body.kind() {
            ExprKind::Grouping(g) => &g.inner,
            _ => &c.body,
        };
        let try_body = self.stmt_block(body);
        let (catch_head, catch_body) = self.catch_handler(c, false);
        let mut out = vec!["try {".into()];
        out.extend(indent(try_body));
        out.push(catch_head);
        out.extend(indent(catch_body));
        out.push("}".into());
        out
    }

    fn catch_handler(&mut self, c: &parse::Catch, value: bool) -> (String, Vec<String>) {
        self.push_scope();
        let bind = c.binding.as_ref().map(|id| self.declare(id, Ty::Json));
        let body = if value {
            self.tail(&c.handler)
        } else if matches!(
            c.handler.kind(),
            ExprKind::Block(_)
                | ExprKind::If(_)
                | ExprKind::Match(_)
                | ExprKind::For(_)
                | ExprKind::While(_)
                | ExprKind::Loop(_)
                | ExprKind::Return(_)
                | ExprKind::Raise(_)
                | ExprKind::Break(_)
                | ExprKind::Continue(_)
                | ExprKind::Catch(_)
        ) {
            self.stmt_block(&c.handler)
        } else {
            vec![format!("void {};", self.expr(&c.handler))]
        };
        self.pop_scope();
        let head = match bind {
            Some(b) if b != "_" => format!("}} catch ({b}) {{"),
            _ => "} catch {".into(),
        };
        (head, body)
    }

    // Both forms execute the handler in the catch block. An expression
    // also needs the handler's result as the value of the enclosing IIFE.
    fn absolve_handler(&mut self, a: &parse::Absolve, value: bool) -> (String, Vec<String>) {
        match a.handler.kind() {
            ExprKind::Closure(c) => {
                self.push_scope();
                let bind = c.parameters.first().and_then(|p| p.left.as_ident()).map(|id| self.declare(id, Ty::Json));
                let body = if value { self.tail(&c.body) } else { self.stmt_block(&c.body) };
                self.pop_scope();
                let head = match bind {
                    Some(b) if b != "_" => format!("}} catch ({b}) {{"),
                    _ => "} catch {".into(),
                };
                (head, body)
            }
            _ if value => ("} catch {".into(), self.tail(&a.handler)),
            ExprKind::Block(_) => ("} catch {".into(), self.stmt_block(&a.handler)),
            _ => ("} catch {".into(), vec![format!("void {};", self.expr(&a.handler))]),
        }
    }

    fn stmt_while(&mut self, w: &parse::While, at: usize) -> Vec<String> {
        if w.binding.is_some() {
            return vec![self.refuse(at, "while let", "bind with `let` inside `loop` and `break` on null")];
        }
        let cond = self.expr(&w.header);
        self.loop_depth += 1;
        let body = self.stmt_block(&w.body);
        self.loop_depth -= 1;
        [vec![format!("while ({cond}) {{")], indent(body), vec!["}".into()]].concat()
    }

    fn stmt_loop(&mut self, l: &parse::Loop, _at: usize) -> Vec<String> {
        self.loop_depth += 1;
        let body = self.stmt_block(&l.body);
        self.loop_depth -= 1;
        [vec!["while (true) {".into()], indent(body), vec!["}".into()]].concat()
    }

    fn stmt_for(&mut self, f: &parse::For, at: usize) -> Vec<String> {
        // Range loop: `for i in a..b` or `for i in a..=b`
        if let ExprKind::Range(r) = f.iterator.kind() {
            let Some(var) = f.binding.as_ident() else {
                return vec![self.refuse(at, "for range pattern", "bind one int name per range loop")];
            };
            let start = self.expr(&r.start);
            let end = self.wrap(&r.end, P_RELATIONAL + 1);
            let op = if r.inclusive { "<=" } else { "<" };
            self.push_scope();
            let var_ts = self.declare(var, Ty::Int);
            let saved = std::mem::take(&mut self.range_reads);
            let mut slow = None;
            let header = format!("for (let {var_ts} = {start}; {var_ts} {op} {end}; {var_ts}++) {{");
            if !r.inclusive && !self.mutated.contains(&var.lexeme)
                && matches!(r.start.kind(), ExprKind::Literal(Literal::Int(n)) if *n >= 0) {
                if let Some(xs) = length_receiver(&r.end) && xs != var.lexeme {
                    range_prefix(&f.body, xs, &var.lexeme, &mut self.range_reads);
                } else if let Some(limit) = r.end.as_ident()
                    && let Some((xs, key)) = stable_read(&f.body, &var.lexeme, &limit.lexeme)
                    && matches!(self.prove(xs), Ty::List(_) | Ty::TypedArray(_) | Ty::Bytes)
                {
                    // Keep the original checked loop on the slow edge. A trap
                    // there must still observe all earlier accumulator writes.
                    let guard = format!("{end} <= {}.length", self.expr(xs));
                    self.loop_depth += 1;
                    slow = Some((guard, self.stmt_block(&f.body)));
                    self.loop_depth -= 1;
                    self.range_reads.insert(key.id().index());
                }
            }
            let outer = self.dependent.take();
            let mut body = vec![];
            let mut preflight = None;
            if let Some((left, key, src, i)) = first_dependent(&f.body)
                && self.range_reads.contains(&i.id().index())
                && self.prove(key) == Ty::Int
                && matches!(self.prove(left), Ty::Bytes | Ty::List(_) | Ty::TypedArray(_))
            {
                let k = self.expr(key);
                let xs = self.expr(left);
                body.push(format!("const $index = {k};"));
                let bad = if matches!(self.prove(src), Ty::TypedArray(ref t) if matches!(t.as_str(), "Int32Array" | "Uint32Array" | "Uint16Array" | "Uint8Array")) {
                    let signed = matches!(self.prove(src), Ty::TypedArray(ref t) if t == "Int32Array");
                    let bound = if signed { format!("Math.min({xs}.length, 2147483648)") } else { format!("{xs}.length") };
                    if matches!(self.prove(left), Ty::TypedArray(_) | Ty::Bytes)
                        && let Some(dest) = stable_scatter(&f.body, key, i)
                        && matches!(self.prove(dest), Ty::TypedArray(_) | Ty::Bytes)
                    {
                        // The destination is disjoint or is the exact same
                        // view: ascending stores then touch only consumed
                        // indices. Offset aliases and shared memory stay slow.
                        let indices = self.expr(src);
                        let output = self.expr(dest);
                        let safe = if output == indices { "true".to_string() } else {
                            format!("{indices}.buffer !== {output}.buffer")
                        };
                        preflight = Some((indices, signed, bound.clone(), safe, key.id().index()));
                    }
                    format!("($index >>> 0) >= {bound}")
                } else {
                    if matches!(self.prove(left),Ty::List(_)) {
                        format!("($index >>> 0) !== $index || $index >= {xs}.length")
                    } else {
                        format!("!Number.isInteger($index) || $index < 0 || $index >= {xs}.length")
                    }
                };
                body.push(format!("if ({bad}) throw new RangeError();"));
                self.dependent = Some(i.id().index());
            }
            self.loop_depth += 1;
            body.extend(self.stmt_block(&f.body));
            let fast = preflight.map(|(indices, signed, bound, safe, key)| {
                self.dependent = None;
                self.range_reads.insert(key);
                (indices, signed, bound, safe, self.stmt_block(&f.body))
            });
            self.dependent = outer;
            self.range_reads = saved;
            self.loop_depth -= 1;
            self.pop_scope();
            let emit_loop = |body| [vec![header.clone()], indent(body), vec!["}".into()]].concat();
            if let Some((indices, signed, bound, safe, direct)) = fast {
                // With a signed key and 0 <= limit <= 2^31, either the
                // key or (limit - 1 - key) has the sign bit set on failure.
                // Preserve the first fault by replaying the original loop.
                let scan = if signed {
                    "let bad = 0; for (let j = begin; j < ids.length; ++j) { const x = ids[j]; bad |= x | (last - x); } return bad >= 0;"
                } else {
                    "for (let j = begin; j < ids.length; ++j) if (ids[j] > last) return false; return true;"
                };
                let lines = [
                    vec![format!("function $fits(ids: ArrayLike<number>, begin: number, last: number) {{ {scan} }}"),
                         format!("if ({indices}.buffer instanceof ArrayBuffer && {safe} && $fits({indices}, {start}, {bound} - 1)) {{")],
                    indent(emit_loop(direct)), vec!["} else {".into()],
                    indent(emit_loop(body)), vec!["}".into()],
                ].concat();
                return [vec!["{".into()], indent(lines), vec!["}".into()]].concat();
            }
            if let Some((guard, fallback)) = slow {
                return [vec![format!("if ({guard}) {{")], indent(emit_loop(body)),
                        vec!["} else {".into()], indent(emit_loop(fallback)), vec!["}".into()]].concat();
            }
            return emit_loop(body);
        }

        let iter_ty = self.prove(&f.iterator).unwrap_nullish();
        let is_dict = matches!(iter_ty, Ty::Dict(_));
        let elem_ty = match iter_ty {
            Ty::List(inner) | Ty::Set(inner) => *inner,
            // `for (k, v) in d` gives each key with its value.
            // r[impl tsgen.dict.for]
            Ty::Dict(v) => Ty::Tuple(vec![Ty::Str, *v]),
            Ty::Str => Ty::Str,
            Ty::Bytes => Ty::Int,
            Ty::TypedArray(ref t) => if t.starts_with("Float") { Ty::Float } else { Ty::Int },
            Ty::Map(k, v) => Ty::Tuple(vec![*k, *v]),
            Ty::Struct(ref s) if self.decls.extern_structs.contains(s) || self.decls.classes.contains(s) => Ty::Any,
            Ty::Any | Ty::Unknown => Ty::Any,
            _ => {
                return vec![self.refuse(f.iterator.span().start(), "for loop", "iterator must be proven to be a list, set, typed array or range")];
            }
        };
        let iter_ts = if is_dict {
            format!("Object.entries({})", self.expr(&f.iterator))
        } else {
            self.expr(&f.iterator)
        };
        self.push_scope();
        let bind_ts = self.declare_for_pat(&f.binding, elem_ty, at);
        self.loop_depth += 1;
        let body = self.stmt_block(&f.body);
        self.loop_depth -= 1;
        self.pop_scope();
        [vec![format!("for (const {bind_ts} of {iter_ts}) {{")], indent(body), vec!["}".into()]].concat()
    }

    fn declare_for_pat(&mut self, pat: &Pat, elem_ty: Ty, at: usize) -> String {
        match pat.kind() {
            PatKind::Ident(id) => self.declare(id, elem_ty),
            PatKind::Tuple(pats) => {
                let elem_tys = match elem_ty {
                    Ty::Tuple(ts) => ts,
                    _ => vec![],
                };
                let mut names_out = Vec::new();
                for (i, p) in pats.iter().enumerate() {
                    if let Some(id) = p.as_ident() {
                        if id.lexeme == "_" {
                            names_out.push(String::new());
                        } else {
                            let ty = elem_tys.get(i).cloned().unwrap_or(Ty::Unknown);
                            names_out.push(self.declare(id, ty));
                        }
                    } else {
                        self.refuse(p.span().start(), "nested for pattern", "use flat tuple names in for loops");
                    }
                }
                format!("[{}]", names_out.join(", "))
            }
            _ => self.refuse(at, "for loop pattern", "bind one name or a flat tuple per for loop"),
        }
    }

    fn stmt_if(&mut self, i: &If, at: usize) -> Vec<String> {
        if i.binding.is_some() {
            return vec![self.refuse(at, "if let", "match on the option: `null => ..`, `x? => ..`")];
        }
        let cond = self.expr(&i.condition);
        let then = self.stmt_block(&i.main_body);
        let Some(else_expr) = &i.else_expr else {
            return branch(format!("if ({cond})"), then);
        };
        let mut out = [vec![format!("if ({cond}) {{")], indent(then)].concat();
        match else_expr.kind() {
            ExprKind::If(nested) => {
                let rest = self.stmt_if(nested, else_expr.span().start());
                out.push(format!("}} else {}", rest[0]));
                out.extend(rest[1..].iter().cloned());
            }
            _ => {
                out.push("} else {".into());
                out.extend(indent(self.stmt_block(else_expr)));
                out.push("}".into());
            }
        }
        out
    }

    pub fn stmt_block(&mut self, e: &Expr) -> Vec<String> {
        let ExprKind::Block(b) = e.kind() else {
            // A comprehension's loop body is a bare `collect`, or an `if`
            // or a `for` around one: the parser's desugar has no braces.
            if !self.collects.is_empty()
                && matches!(
                    e.kind(),
                    ExprKind::Collect(_) | ExprKind::If(_) | ExprKind::For(_)
                )
            {
                self.push_scope();
                let out = self.effect(e);
                self.pop_scope();
                return out;
            }
            return vec![self.refuse(e.span().start(), "branch without braces", "write a block")];
        };
        let mut lets_here = BTreeSet::new();
        for s in &b.body {
            if let StmtKind::Let(l) = s.kind() {
                collect_pat_names(&l.left, &mut lets_here);
            }
        }
        self.enclosing_lets.push(lets_here);
        self.push_scope();
        let mut out: Vec<String> = b.body.iter().flat_map(|s| self.stmt(s)).collect();
        if let Some(y) = &b.yielded_expr {
            let y_at = y.span().start();
            out.extend(match y.kind() {
                ExprKind::Return(_) => self.tail(y),
                ExprKind::Raise(r) => vec![self.emit_raise(r)],
                ExprKind::If(i) => self.stmt_if(i, y_at),
                ExprKind::For(f) => self.stmt_for(f, y_at),
                ExprKind::While(w) => self.stmt_while(w, y_at),
                ExprKind::Loop(l) => self.stmt_loop(l, y_at),
                ExprKind::Match(m) => self.stmt_match(m, y_at),
                ExprKind::Collect(c) if !self.collects.is_empty() => self.collect_push(&c.value),
                ExprKind::Continue(_) if self.loop_depth > 0 => vec!["continue;".into()],
                ExprKind::Break(_) if self.loop_depth > 0 => vec!["break;".into()],
                ExprKind::Absolve(a) => self.stmt_absolve(a),
                ExprKind::Catch(c) => self.stmt_catch(c),
                ExprKind::Block(_) => [vec!["{".into()], indent(self.stmt_block(y)), vec!["}".into()]].concat(),
                ExprKind::Call(c) if matches!(c.left.as_ident().map(|i| i.lexeme.as_str()), Some("js_finally")) && c.arguments.len() == 2 => {
                    self.stmt_js_finally(&c.arguments[0].value, &c.arguments[1].value)
                }
                ExprKind::Call(c) => match self.dict_effect(c) {
                    Some(line) => vec![line],
                    None => vec![format!("{};", self.expr(y))],
                },
                ExprKind::Grouping(g) => vec![format!("{};", self.expr(&g.inner))],
                other => vec![self.refuse(y_at, format!("{} as a statement", kind_name(other)), "this branch gives a value that nothing reads")],
            });
        }
        self.pop_scope();
        self.enclosing_lets.pop();
        out
    }

    // ------------------------------------------------------ expressions

    pub fn expr(&mut self, e: &Expr) -> String {
        self.ex(e).0
    }

    fn expr_arg(&mut self, e: &Expr) -> String {
        if let ExprKind::Call(c) = e.kind() {
            if c.left.as_ident().is_some_and(|i| matches!(i.lexeme.as_str(), "js_spread" | "__spread")) && c.arguments.len() == 1 {
                return format!("...{}", self.expr(&c.arguments[0].value));
            }
        }
        self.expr(e)
    }

    pub fn wrap(&mut self, e: &Expr, level: u8) -> String {
        let (text, own) = self.ex(e);
        if own < level { format!("({text})") } else { text }
    }

    fn ex(&mut self, e: &Expr) -> (String, u8) {
        let at = e.span().start();
        match e.kind() {
            ExprKind::Grouping(g) => self.ex(&g.inner),
            ExprKind::Unwrap(u) => {
                if self.decls.imported.is_empty()
                    && self.decls.globals.is_empty()
                    && self.decls.classes.is_empty()
                    && self.decls.raw_types.is_empty()
                    && self.decls.private_names.is_empty()
                {
                    // the rules subset runs its checks in both languages, so
                    // `x!` throws on a missing value the way the VM raises;
                    // a value already proven present needs nothing
                    // (r[impl lina.union.narrow.path], r[impl lina.eject.twins])
                    match self.prove(&u.expr) {
                        Ty::Opt(_) | Ty::Null | Ty::Unknown | Ty::Any | Ty::Json | Ty::Union(_) => {
                            let what = self.src[u.expr.span().start()..u.expr.span().end()].replace('\\', "\\\\").replace('`', "'");
                            let inner = self.wrap(&u.expr, P_COALESCE + 1);
                            (format!("({inner} ?? (() => {{ throw new Error({}); }})())", names::quote(&format!("unwrapped null: `{what}` was null"))), P_PRIMARY)
                        }
                        _ => self.ex(&u.expr),
                    }
                } else {
                    (format!("{}!", self.wrap(&u.expr, P_POSTFIX)), P_POSTFIX)
                }
            }
            ExprKind::Literal(lit) => self.literal(lit, at),
            ExprKind::Propagate(p) => self.ex(&p.expr),
            ExprKind::Absolve(a) => {
                let left = self.expr(&a.left);
                let (head, body) = self.absolve_handler(a, true);
                let handler = body.join("\n");
                (format!("(() => {{ try {{ return {left}; {head}\n{handler}\n}} }})()"), P_POSTFIX)
            }
            ExprKind::Catch(c) => {
                let inner = if c.is_try {
                    self.tail(&c.body).join("\n")
                } else {
                    format!("return {};", self.expr(&c.body))
                };
                let (head, body) = self.catch_handler(c, true);
                let handler = body.join("\n");
                (format!("(() => {{ try {{ {inner} {head}\n{handler}\n}} }})()"), P_POSTFIX)
            }
            ExprKind::FString(f) => {
                let mut text = String::new();
                let mut has_hole = false;
                for part in &f.parts {
                    match part {
                        FStringPart::Literal(s) => text.push_str(s),
                        FStringPart::Expr(hole) => {
                            has_hole = true;
                            let t = self.prove(hole);
                            let is_str_enum = matches!(&t, Ty::Enum(n) if self.decls.string_enums.contains_key(n));
                            if !matches!(t, Ty::Str | Ty::Int) && !is_str_enum {
                                self.refuse(hole.span().start(), "f-string hole", "only a value proven to be a str or an int prints the same in both languages");
                            }
                        }
                    }
                }
                if !has_hole {
                    return (names::quote(&text), P_PRIMARY);
                }
                let mut out = String::from("`");
                for part in &f.parts {
                    match part {
                        FStringPart::Literal(s) => out.push_str(&names::template_text(s)),
                        FStringPart::Expr(hole) => out.push_str(&format!("${{{}}}", self.expr(hole))),
                    }
                }
                out.push('`');
                (out, P_PRIMARY)
            }
            ExprKind::Ident(i) => {
                if i.lexeme == "undefined" {
                    return ("undefined".into(), P_PRIMARY);
                }
                if i.lexeme == "self" && self.current_class.is_some() {
                    return ("this".into(), P_PRIMARY);
                }
                if i.lexeme == "super_val" && self.current_class.is_some() {
                    return ("super".into(), P_PRIMARY);
                }
                if self.lookup(&i.lexeme).is_some() {
                    return (names::camel(&i.lexeme), P_PRIMARY);
                }
                if let Some(js_name) = self.decls.globals.get(&i.lexeme) {
                    return (js_name.clone(), P_PRIMARY);
                }
                if let Some(imp) = self.decls.imported.get(&i.lexeme) {
                    let local_name = imp.local_name.clone();
                    self.note_value_use(&i.lexeme);
                    return (local_name, P_PRIMARY);
                }
                if self.decls.classes.contains(&i.lexeme) {
                    return (i.lexeme.clone(), P_PRIMARY);
                }
                if self.decls.fns.contains_key(&i.lexeme) || self.decls.consts.contains_key(&i.lexeme) {
                    let ts = names::camel(&i.lexeme);
                    if self.in_check {
                        self.used_fns.insert(ts.clone());
                    }
                    return (ts, P_PRIMARY);
                }
                if self.closure_depth > 0 && self.has_enclosing_let(&i.lexeme) {
                    return (names::camel(&i.lexeme), P_PRIMARY);
                }
                (self.refuse(at, format!("name `{}`", i.lexeme), "it is not a parameter, a local or a function of this file"), P_PRIMARY)
            }
            ExprKind::Unary(u) => match u.op {
                UnaryOp::Not => (format!("!{}", self.wrap(&u.right, P_UNARY)), P_UNARY),
                UnaryOp::Negative if {
                    let rt = self.prove(&u.right).unwrap_nullish();
                    rt.is_number() || matches!(rt, Ty::Any | Ty::Json | Ty::Unknown | Ty::Union(_))
                } => {
                    let inner = self.wrap(&u.right, P_UNARY);
                    (if inner.starts_with('-') { format!("-({inner})") } else { format!("-{inner}") }, P_UNARY)
                }
                UnaryOp::Negative => (self.refuse(at, "unary `-`", "its operand is not proven to be a number"), P_UNARY),
                UnaryOp::Positive => (self.refuse(at, "unary `+`", "outside the subset"), P_UNARY),
                UnaryOp::BitwiseNot if {
                    let rt = self.prove(&u.right).unwrap_nullish();
                    rt.is_number() || matches!(rt, Ty::Any | Ty::Json | Ty::Unknown | Ty::Union(_))
                } => (format!("~{}", self.wrap(&u.right, P_UNARY)), P_UNARY),
                UnaryOp::BitwiseNot => (self.refuse(at, "`~`", "operand must be proven to be a number"), P_UNARY),
            },
            ExprKind::Logical(l) => match l.op {
                LogicalOp::And => (format!("{} && {}", self.wrap(&l.left, P_AND), self.wrap(&l.right, P_AND + 1)), P_AND),
                LogicalOp::Or => (format!("{} || {}", self.wrap(&l.left, P_OR), self.wrap(&l.right, P_OR + 1)), P_OR),
            },
            ExprKind::Coalescence(c) => {
                let left = match self.bare_lookup(&c.left) {
                    Some(bare) => bare,
                    None if matches!(c.left.kind(), ExprKind::Coalescence(_)) => self.expr(&c.left),
                    None => self.wrap(&c.left, P_AND + 1),
                };
                let right = if matches!(c.right.kind(), ExprKind::Coalescence(_)) { self.expr(&c.right) } else { self.wrap(&c.right, P_AND + 1) };
                (format!("{left} ?? {right}"), P_COALESCE)
            }
            ExprKind::Equality(eq) if is_same_test(eq.op) => {
                let (lt, rt) = (self.prove(&eq.left), self.prove(&eq.right));
                let is_ref_eq = |t: &Ty| match t.clone().unwrap_nullish() {
                    Ty::Struct(s) => self.decls.extern_structs.contains(&s) || self.decls.classes.contains(&s),
                    Ty::Any | Ty::Unknown | Ty::Json => true,
                    other => other.is_scalar(self.decls),
                };
                let ok = lt.is_scalar(self.decls)
                    || rt.is_scalar(self.decls)
                    || is_ref_eq(&lt)
                    || is_ref_eq(&rt);
                if !ok {
                    let why = "neither side is proven to be a number, a str, a bool or null, and TypeScript `===` compares objects by identity";
                    return (self.refuse(at, format!("`{}`", eq.op), why), P_EQUALITY);
                }
                // Trap A: a nullish value may be `undefined` (an omitted `@ts(optional)` field,
                // a missing key), and `undefined === null` is false. Against `null`, or between two
                // nullish values, the loose test treats both alike, as Lina's `null` does.
                // r[impl lina.eq.null]
                let nullish = |t: &Ty| matches!(t, Ty::Null | Ty::Opt(_)) || matches!(t, Ty::Union(ps) if ps.contains(&Ty::Null));
                // A test against the JS `undefined` itself asks which absent value it is
                // (a table that maps a key to null, against no key at all): keep it strict.
                let is_undef = |e: &Expr| matches!(e.kind(), ExprKind::Ident(i) if i.lexeme == "undefined");
                let loose = !(is_undef(&eq.left) || is_undef(&eq.right))
                    && (matches!(lt, Ty::Null) || matches!(rt, Ty::Null) || (nullish(&lt) && nullish(&rt)));
                let op = match (eq.op == EqualityOp::Equal, loose) {
                    (true, false) => "===",
                    (false, false) => "!==",
                    (true, true) => "==",
                    (false, true) => "!=",
                };
                let left = self.same_side(&eq.left, &eq.right);
                let right = self.same_side(&eq.right, &eq.left);
                (format!("{left} {op} {right}"), P_EQUALITY)
            }
            ExprKind::Equality(eq)
                if self.prove(&eq.left) == Ty::Str && self.prove(&eq.right) == Ty::Str =>
            {
                self.str_order(eq)
            }
            ExprKind::Equality(eq) => {
                let (lt, rt) = (self.prove(&eq.left).unwrap_nullish(), self.prove(&eq.right).unwrap_nullish());
                let ok = (lt.is_number() || matches!(lt, Ty::Any | Ty::Unknown | Ty::Union(_)))
                    && (rt.is_number() || matches!(rt, Ty::Any | Ty::Unknown | Ty::Union(_)));
                if !ok {
                    return (self.refuse(at, format!("`{}`", eq.op), "both sides must be proven numbers; strings order differently in the two languages"), P_RELATIONAL);
                }
                (format!("{} {} {}", self.wrap(&eq.left, P_RELATIONAL + 1), eq.op, self.wrap(&eq.right, P_RELATIONAL + 1)), P_RELATIONAL)
            }
            // `a + b` on two lists is a new list: `a`'s items, then `b`'s.
            // TypeScript's `+` would join their text. r[impl tsgen.list.concat]
            ExprKind::Evaluation(ev)
                if matches!(ev.op, EvaluationOp::Plus)
                    && matches!(self.prove(&ev.left), Ty::List(_))
                    && matches!(self.prove(&ev.right), Ty::List(_)) =>
            {
                (
                    format!("[...{}, ...{}]", self.expr(&ev.left), self.expr(&ev.right)),
                    P_PRIMARY,
                )
            }
            ExprKind::Evaluation(ev) => {
                let (l, r) = (self.prove(&ev.left).unwrap_nullish(), self.prove(&ev.right).unwrap_nullish());
                let numbers = (l.is_number() || matches!(l, Ty::Any | Ty::Json | Ty::Unknown | Ty::Union(_)))
                    && (r.is_number() || matches!(r, Ty::Any | Ty::Json | Ty::Unknown | Ty::Union(_)));
                let strings = (l.is_str(self.decls) || matches!(l, Ty::Any | Ty::Json | Ty::Unknown | Ty::Union(_)))
                    && (r.is_str(self.decls) || matches!(r, Ty::Any | Ty::Json | Ty::Unknown | Ty::Union(_)))
                    && (l.is_str(self.decls) || r.is_str(self.decls));
                let ints = l == Ty::Int && r == Ty::Int;
                let (op, level, proven) = match ev.op {
                    EvaluationOp::Plus => ("+", P_ADDITIVE, numbers || strings),
                    EvaluationOp::Minus => ("-", P_ADDITIVE, numbers),
                    EvaluationOp::Multiply => ("*", P_MULTIPLICATIVE, numbers),
                    EvaluationOp::Divide => ("/", P_MULTIPLICATIVE, numbers),
                    EvaluationOp::Modulo => ("%", P_MULTIPLICATIVE, numbers),
                    EvaluationOp::Div | EvaluationOp::Obelus => ("/", P_MULTIPLICATIVE, ints),
                    EvaluationOp::Pow => ("**", P_UNARY, numbers),
                    EvaluationOp::And => ("&", P_EQUALITY - 1, numbers),
                    EvaluationOp::Xor => ("^", P_EQUALITY - 2, numbers),
                    EvaluationOp::Or => ("|", P_EQUALITY - 3, numbers),
                    EvaluationOp::BitShiftLeft => ("<<", P_RELATIONAL + 1, numbers),
                    EvaluationOp::BitShiftRight => (">>", P_RELATIONAL + 1, numbers),
                    other => return (self.refuse(at, format!("operator `{other}`"), "outside the subset"), P_PRIMARY),
                };
                if !proven {
                    let why = match ev.op {
                        EvaluationOp::Modulo | EvaluationOp::Div | EvaluationOp::Obelus => "both sides must be proven ints",
                        EvaluationOp::Plus => "both sides must be proven numbers, or both proven strs; `+` on a list means something else in each language",
                        _ => "both sides must be proven numbers",
                    };
                    return (self.refuse(at, format!("operator `{}`", ev.op), why), level);
                }
                let text = format!("{} {op} {}", self.wrap(&ev.left, level), self.wrap(&ev.right, level + 1));
                if matches!(ev.op, EvaluationOp::Div | EvaluationOp::Obelus) { (format!("Math.trunc({text})"), P_POSTFIX) } else { (text, level) }
            }
            ExprKind::If(i) => {
                if i.binding.is_some() {
                    return (self.refuse(at, "if let", "match on the option: `null => ..`, `x? => ..`"), P_TERNARY);
                }
                if let (Some(a), Some(b)) = (yielded(&i.main_body), i.else_expr.as_ref().and_then(yielded)) {
                    let cond = self.wrap(&i.condition, P_OR);
                    return (format!("{cond} ? {} : {}", self.wrap(a, P_COALESCE), self.wrap(b, P_TERNARY)), P_TERNARY);
                }
                let body = self.tail(e);
                if expr_has_await(e) {
                    (format!("(await (async () => {{\n{}\n}})())", indent(body).join("\n")), P_PRIMARY)
                } else {
                    (format!("(() => {{\n{}\n}})()", indent(body).join("\n")), P_POSTFIX)
                }
            }
            ExprKind::Block(b) if b.body.is_empty() && b.yielded_expr.is_some() => self.ex(b.yielded_expr.as_ref().unwrap()),
            ExprKind::Block(_) => {
                // The IIFE body is a JavaScript scope of its own: its lets
                // may reuse names a sibling block used.
                self.push_scope();
                let body = self.tail(e);
                if let ExprKind::Block(b) = e.kind() {
                    if let Some(y) = &b.yielded_expr {
                        let ty = self.prove(y);
                        self.block_tys.insert(e.span().start(), ty);
                    }
                }
                self.pop_scope();
                if expr_has_await(e) {
                    (format!("(await (async () => {{\n{}\n}})())", indent(body).join("\n")), P_PRIMARY)
                } else {
                    (format!("(() => {{\n{}\n}})()", indent(body).join("\n")), P_POSTFIX)
                }
            }
            ExprKind::Match(m) => match self.value_match(m, at) {
                Some(ts) => (ts, P_TERNARY),
                None => (self.refuse(at, "match where a value is needed", "make it the last expression of a fn"), P_PRIMARY),
            },
            ExprKind::Closure(c) => (self.closure(c, None), P_TERNARY),
            ExprKind::Call(call) => self.call(call, at),
            ExprKind::Access(access) => self.access(access, at),
            ExprKind::Range(r) => self.range_value(r, at),
            ExprKind::For(f) if is_comprehension(&f.body) => self.comprehension(e, f),
            other => (self.refuse(at, kind_name(other), "outside the subset"), P_PRIMARY),
        }
    }

    fn same_side(&mut self, side: &Expr, other: &Expr) -> String {
        match self.bare_lookup(side).filter(|_| is_value_literal(other)) {
            Some(bare) => bare,
            None => self.wrap(side, P_RELATIONAL),
        }
    }

    fn bare_lookup(&mut self, e: &Expr) -> Option<String> {
        match e.kind() {
            ExprKind::Access(Access::Square { left, key, kind: AccessKind::Direct }) if matches!(self.prove(left), Ty::Dict(_)) => {
                Some(self.dict_get(left, key))
            }
            ExprKind::Access(Access::Dot { left, right, kind: AccessKind::Direct }) => {
                let field = right.as_ident()?;
                if let Ty::Struct(s) = self.prove(left) {
                    if self.decls.optional_fields.get(&s).is_some_and(|set| set.contains(&field.lexeme)) {
                        if let Some(error) = self.invalid_dot_member(right) {
                            return Some(error);
                        }
                        return Some(format!("{}.{}", self.wrap(left, P_POSTFIX), field.lexeme));
                    }
                }
                None
            }
            ExprKind::Call(c) => {
                let ExprKind::Access(Access::Dot { left, right, kind: AccessKind::Direct }) = c.left.kind() else {
                    return None;
                };
                if right.as_ident().is_some_and(|i| i.lexeme == "get")
                    && matches!(self.prove(left), Ty::List(_) | Ty::Bytes)
                    && c.arguments.len() == 1
                {
                    let r = self.wrap(left, P_POSTFIX);
                    let idx = self.expr(&c.arguments[0].value);
                    return Some(format!("{r}[{idx}]"));
                }
                None
            }
            _ => None,
        }
    }

    /// `x?.m(..)` where `m` is a Lina method with another TypeScript
    /// spelling. `xs?.len()` is `(xs?.length ?? null)`: TypeScript's `?.`
    /// gives `undefined` for a missing receiver, and Lina gives `null`. A
    /// form with no optional chain in TypeScript (`d?.len()` on a dict,
    /// `xs?.is_empty()`) tests for null in a small function. A Lina-only
    /// name on a Lina value that has no lowering is refused. `None` leaves
    /// the call as written.
    /// r[impl tsgen.opt.method]
    fn opt_lina_method(
        &mut self,
        left: &Expr,
        m: &str,
        args: &[Argument],
        at: usize,
    ) -> Option<(String, u8)> {
        let inner = match self.prove(left) {
            Ty::Opt(t) => *t,
            t => t,
        };
        let is_list = matches!(inner, Ty::List(_) | Ty::Bytes | Ty::TypedArray(_));
        let is_str = matches!(inner, Ty::Str);
        let is_dict = matches!(inner, Ty::Dict(_));
        let is_sized = matches!(inner, Ty::Set(_) | Ty::Map(..));
        let lina_value = is_list || is_str || is_dict || is_sized;
        let lina_only = matches!(m, "len" | "is_empty") || (lina_value && m.contains('_'));
        let lina_spelled = match (m, args.len()) {
            ("contains", 1) => is_list || is_str,
            ("any" | "all", 1) => is_list,
            _ => false,
        };
        if !lina_only && !lina_spelled {
            return None;
        }
        let recv = self.wrap(left, P_POSTFIX);
        let ts_args: Vec<String> = args.iter().map(|a| self.expr_arg(&a.value)).collect();
        let guarded = |body: &str| format!("((__o) => __o == null ? null : {body})({recv})");
        let out = match (m, ts_args.len()) {
            ("len", 0) if is_list => format!("({recv}?.length ?? null)"),
            ("len", 0) if is_sized => format!("({recv}?.size ?? null)"),
            ("len", 0) if is_dict => guarded("Object.keys(__o).length"),
            ("is_empty", 0) if is_list || is_str => guarded("__o.length === 0"),
            ("is_empty", 0) if is_sized => guarded("__o.size === 0"),
            ("is_empty", 0) if is_dict => guarded("Object.keys(__o).length === 0"),
            ("contains", 1) if is_list || is_str => {
                format!("({recv}?.includes({}) ?? null)", ts_args[0])
            }
            ("any", 1) if is_list => format!("({recv}?.some({}) ?? null)", ts_args[0]),
            ("all", 1) if is_list => format!("({recv}?.every({}) ?? null)", ts_args[0]),
            ("flat_map", 1) if is_list => format!("({recv}?.flatMap({}) ?? null)", ts_args[0]),
            ("starts_with", _) if is_str => {
                format!("({recv}?.startsWith({}) ?? null)", ts_args.join(", "))
            }
            ("ends_with", _) if is_str => {
                format!("({recv}?.endsWith({}) ?? null)", ts_args.join(", "))
            }
            ("slice_from", _) if is_str || is_list => {
                format!("({recv}?.slice({}) ?? null)", ts_args.join(", "))
            }
            ("to_lower", 0) if is_str => format!("({recv}?.toLowerCase() ?? null)"),
            ("to_upper", 0) if is_str => format!("({recv}?.toUpperCase() ?? null)"),
            ("trim_start", 0) if is_str => format!("({recv}?.trimStart() ?? null)"),
            ("trim_end", 0) if is_str => format!("({recv}?.trimEnd() ?? null)"),
            ("len", 0) if is_str => {
                return Some((self.refuse(at, "`?.len()` on a string", "a string's length counts differently in the two languages; match on the option"), P_POSTFIX));
            }
            _ => {
                let why = format!(
                    "`{m}` is a Lina method, and tsgen has no TypeScript form of it for this receiver; match on the option and call it on the value"
                );
                return Some((self.refuse(at, format!("`?.{m}()`"), &why), P_POSTFIX));
            }
        };
        Some((out, P_PRIMARY))
    }

    fn dict_get(&mut self, left: &Expr, key: &Expr) -> String {
        const EVERY_OBJECT_HAS: &[&str] = &[
            "__defineGetter__", "__defineSetter__", "__lookupGetter__", "__lookupSetter__", "__proto__", "constructor",
            "hasOwnProperty", "isPrototypeOf", "propertyIsEnumerable", "toLocaleString", "toString", "valueOf",
        ];
        let dict = self.wrap(left, P_POSTFIX);
        match key.kind() {
            ExprKind::Literal(Literal::String(k)) if EVERY_OBJECT_HAS.contains(&k.as_str()) => {
                self.refuse(key.span().start(), format!("dict key `{k}`"), "every TypeScript object has a member of that name, so a missing key would not read as missing")
            }
            ExprKind::Literal(Literal::String(k)) if names::is_ident(k) => format!("{dict}.{k}"),
            ExprKind::Literal(Literal::String(k)) => format!("{dict}[{}]", names::quote(k)),
            _ => self.refuse(key.span().start(), "computed dict key", "it could name a member every TypeScript object has (`constructor`); look up a string literal or use `.get(key)`"),
        }
    }

    fn literal(&mut self, lit: &Literal, at: usize) -> (String, u8) {
        let text = match lit {
            Literal::True => "true".into(),
            Literal::False => "false".into(),
            Literal::Null => "null".into(),
            Literal::String(s) => names::quote(s),
            Literal::Int(n) if n.unsigned_abs() <= (1 << 53) => n.to_string(),
            Literal::Int(_) => self.refuse(at, "int literal past 2^53", "a TypeScript number cannot hold it exactly"),
            Literal::Float(f) if f.is_finite() => f.to_string(),
            Literal::Float(_) => self.refuse(at, "float literal that is not finite", "outside the subset"),
            Literal::Array(items) => {
                let rendered: Vec<String> = items.iter().map(|i| self.expr_arg(i)).collect();
                let one_line = format!("[{}]", rendered.join(", "));
                if rendered.len() > 6 && one_line.len() > 140 && !self.in_check {
                    format!("[\n    {},\n]", rendered.join(",\n    "))
                } else {
                    one_line
                }
            }
            Literal::Tuple(items) => format!("[{}]", items.iter().map(|i| self.expr(i)).collect::<Vec<_>>().join(", ")),
            Literal::Record(fields) => {
                let fields: Vec<String> = fields
                    .iter()
                    .map(|(k, v)| {
                        if let ExprKind::Call(c) = v.kind()
                            && c.left.as_ident().is_some_and(|i| matches!(i.lexeme.as_str(), "__spread" | "js_spread"))
                            && c.arguments.len() == 1
                        {
                            format!("...{}", self.expr(&c.arguments[0].value))
                        } else {
                            self.field(&k.lexeme, v)
                        }
                    })
                    .collect();
                braces(fields)
            }
            Literal::Struct(s) => {
                let mut fields = Vec::new();
                if let Some(base) = &s.base {
                    fields.push(format!("...{}", self.expr(base)));
                }
                let mut is_class_ctor: Option<String> = None;
                let struct_name = self.path_name(&s.name).filter(|n| self.decls.structs.contains_key(n));
                let declared: Vec<String> = match s.name.kind() {
                    _ if struct_name.is_some() => {
                        let n = struct_name.clone().unwrap_or_default();
                        if self.decls.classes.contains(&n) && s.base.is_none() {
                            self.note_type_use(&n);
                            self.note_value_use(&n);
                            is_class_ctor = Some(n.clone());
                        }
                        self.decls.structs[&n].fields.iter().filter_map(field_name).map(str::to_string).collect()
                    }
                    ExprKind::Access(Access::DoubleColon { left, right }) => {
                        let enum_path = self.path_name(left);
                        let member = enum_path.as_deref().and_then(|e| self.decls.member(e, &right.lexeme));
                        let Some(Member::Struct(members)) = member else {
                            return (self.refuse(at, "struct literal", "its name is not a record variant of an enum in this file"), P_PRIMARY);
                        };
                        let (tag_field, tag_val) = if let Some(e) = enum_path.as_deref() {
                            (self.decls.enum_tag_field(e).to_string(), self.decls.enum_tag_value(e, &right.lexeme))
                        } else {
                            ("tag".to_string(), right.lexeme.clone())
                        };
                        fields.push(format!("{tag_field}: {}", names::quote(&tag_val)));
                        members.iter().filter_map(field_name).map(str::to_string).collect()
                    }
                    _ => return (self.refuse(at, "struct literal", "its name is not a struct of this file"), P_PRIMARY),
                };
                let struct_name_opt = struct_name.as_deref();
                for (key, value) in &s.fields {
                    match key {
                        FieldKey::Ident(k) if declared.iter().any(|d| d == &k.lexeme) => {
                            let omit = struct_name_opt
                                .and_then(|sn| self.decls.optional_fields.get(sn))
                                .is_some_and(|set| set.contains(&k.lexeme))
                                && matches!(value.kind(), ExprKind::Literal(Literal::Null));
                            if !omit {
                                let ts_k = struct_name_opt
                                    .and_then(|sn| self.decls.renamed_fields.get(sn))
                                    .and_then(|m| m.get(&k.lexeme))
                                    .map(String::as_str)
                                    .unwrap_or(&k.lexeme);
                                fields.push(self.field(ts_k, value));
                            }
                        }
                        FieldKey::Ident(k) => drop(self.refuse(k.span().start(), format!("field `{}`", k.lexeme), "the type does not declare it")),
                        FieldKey::Int(_) => drop(self.refuse(value.span().start(), "numbered field", "name the fields")),
                    }
                }
                let obj = braces(fields);
                if let Some(cls) = is_class_ctor {
                    if self.in_check {
                        self.used_fns.insert(cls.clone());
                    }
                    format!("new {}({obj})", crate::ty::ts_path(&cls, false))
                } else {
                    obj
                }
            }
            Literal::Hex(h) => format!("0x{h}"),
            Literal::Unit => "undefined".into(),
        };
        (text, P_PRIMARY)
    }

    fn field(&mut self, key: &str, value: &Expr) -> String {
        if key == "__proto__" {
            return self.refuse(value.span().start(), "key `__proto__`", "in a TypeScript object literal it sets the prototype and makes no key");
        }
        if let ExprKind::Call(c) = value.kind() {
            if let Some(id) = c.left.as_ident() {
                if id.lexeme == "js_computed" && c.arguments.len() == 2 {
                    return format!("[{}]: {}", self.expr(&c.arguments[0].value), self.expr(&c.arguments[1].value));
                }
                if id.lexeme == "js_getter" && c.arguments.len() == 1 {
                    if let ExprKind::Closure(cl) = c.arguments[0].value.kind() {
                        let body = self.tail(&cl.body);
                        return format!("get {}() {{\n{}\n}}", names::key(key), indent(body).join("\n"));
                    }
                }
                if id.lexeme == "js_setter" && c.arguments.len() == 1 {
                    if let ExprKind::Closure(cl) = c.arguments[0].value.kind() {
                        self.push_scope();
                        let p_ts = cl.parameters.first().and_then(|p| p.left.as_ident()).map(|id| {
                            let ty = cl.parameters[0].annotation.as_ref().map_or(Ty::Any, |a| self.decls.ty(a));
                            let note = cl.parameters[0].annotation.as_ref().map(|a| format!(": {}", self.ts_type(a, id.span().start()))).unwrap_or_default();
                            format!("{}{note}", self.declare(id, ty))
                        }).unwrap_or_else(|| "v".into());
                        let body = self.stmt_block(&cl.body);
                        self.pop_scope();
                        return format!("set {}({p_ts}) {{\n{}\n}}", names::key(key), indent(body).join("\n"));
                    }
                }
            }
        }
        let text = self.expr(value);
        let bare = matches!(value.kind(), ExprKind::Ident(_)) && text == key;
        if bare { text } else { format!("{}: {text}", names::key(key)) }
    }

    fn closure(&mut self, c: &Closure, first: Option<Ty>) -> String {
        self.closure_with_ret(c, first, None)
    }

    fn closure_with_ret(&mut self, c: &Closure, first: Option<Ty>, ret_override: Option<&str>) -> String {
        let prev_mut = std::mem::take(&mut self.mutated);
        collect_mutated(&c.body, &mut self.mutated);
        self.push_scope();
        self.closure_depth += 1;
        let mut params = Vec::new();
        for (i, p) in c.parameters.iter().enumerate() {
            let p_at = p.left.span().start();
            let Some(name) = p.left.as_ident() else {
                self.refuse(p_at, "closure parameter pattern", "bind one name per parameter");
                continue;
            };
            let (ty, note) = match &p.annotation {
                Some(a) => (self.decls.ty(a), format!(": {}", self.ts_type(a, p_at))),
                None => (first.clone().filter(|_| i == 0).unwrap_or(Ty::Unknown), String::new()),
            };
            let (is_rest_name, is_opt_name, stripped) = if let Some(s) = name.lexeme.strip_prefix("__rest_") {
                (true, false, Some(s.to_string()))
            } else if let Some(s) = name.lexeme.strip_prefix("__opt_") {
                (false, true, Some(s.to_string()))
            } else {
                (false, false, None)
            };
            let is_rest = p.rest || is_rest_name || p.right.as_ref().is_some_and(|d| {
                matches!(d.kind(), ExprKind::Call(c) if c.left.as_ident().is_some_and(|i| i.lexeme == "js_rest") && c.arguments.is_empty())
            });
            let is_opt_undef = !is_rest && (p.optional || is_opt_name || p.right.as_ref().is_some_and(|d| {
                matches!(d.kind(), ExprKind::Ident(i) if i.lexeme == "undefined")
                    || matches!(d.kind(), ExprKind::Call(c) if c.left.as_ident().is_some_and(|i| i.lexeme == "js_undef") && c.arguments.is_empty())
            }));
            let ts = if let Some(s) = stripped {
                if let Some(scope) = self.scopes.last_mut() {
                    scope.vars.insert(s.clone(), ty.clone());
                }
                self.declare(name, ty);
                names::camel(&s)
            } else {
                self.declare(name, ty)
            };
            if is_rest {
                params.push(format!("...{ts}{note}"));
            } else if is_opt_undef {
                params.push(format!("{ts}?{note}"));
            } else {
                let def = p.right.as_ref().map(|d| format!(" = {}", self.expr(d))).unwrap_or_default();
                params.push(format!("{ts}{note}{def}"));
            }
        }
        let ret = if let Some(ro) = ret_override {
            for tok in ro.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_') {
                if !tok.is_empty() {
                    self.note_type_use(tok);
                }
            }
            format!(": {ro}")
        } else {
            c.return_type.as_ref().map_or(String::new(), |a| format!(": {}", self.ts_type(a, c.body.span().start())))
        };
        let head = format!("({}){ret} =>", params.join(", "));
        let out = match yielded(&c.body) {
            Some(value)
                if !matches!(
                    value.kind(),
                    ExprKind::Match(_)
                        | ExprKind::For(_)
                        | ExprKind::While(_)
                        | ExprKind::Loop(_)
                        | ExprKind::If(_)
                        | ExprKind::Absolve(_)
                        | ExprKind::Catch(_)
                        | ExprKind::Raise(_)
                        | ExprKind::Return(_)
                ) =>
            {
                if let ExprKind::Call(call) = value.kind() {
                    if let ExprKind::Ident(i) = call.left.kind() {
                        if self.decls.local_names.contains(&i.lexeme)
                            && !self.decls.async_fns.contains(&i.lexeme)
                            && self.decls.fns.get(&i.lexeme).is_some_and(|f| matches!(f.return_type, Some(parse::components::Annotation::Unit)))
                        {
                            let text = self.expr(value);
                            self.closure_depth -= 1;
                            self.pop_scope();
                            self.mutated = prev_mut;
                            return format!("{head} void {text}");
                        }
                    }
                }
                let text = self.wrap(value, P_TERNARY);
                if text.starts_with('{') { format!("{head} ({text})") } else { format!("{head} {text}") }
            }
            _ => match c.body.kind() {
                ExprKind::Block(b) if b.yielded_expr.is_none() => {
                    [vec![format!("{head} {{")], indent(self.stmt_block(&c.body)), vec!["}".into()]].concat().join("\n")
                }
                _ => [vec![format!("{head} {{")], indent(self.tail(&c.body)), vec!["}".into()]].concat().join("\n"),
            },
        };
        self.closure_depth -= 1;
        self.pop_scope();
        self.mutated = prev_mut;
        out
    }

    /// `f"{v:spec}"`, lowered by the parser to `__fmt_spec(v, "spec")`, as one JS expression
    /// that writes what Lina's `fmt::spec` writes. The spec grammar is
    /// `[[fill]align][+][0][width][,][.precision][type]`; a float without a precision (or `e`,
    /// `f`, `%`) prints differently in the two languages and is refused.
    // r[impl lina.fstring.spec]
    fn fmt_spec(&mut self, at: usize, v: &Expr, spec: &str) -> (String, u8) {
        let Some(sp) = FmtSpec::parse(spec) else {
            return (self.refuse(at, format!("format spec `{spec}`"), "it does not read as `[[fill]align][+][0][width][,][.precision][type]`"), P_PRIMARY);
        };
        let ty = self.prove(v);
        let vw = self.wrap(v, P_POSTFIX);
        let numeric = ty.is_number();
        let text = match (&ty, sp.kind, sp.precision) {
            (Ty::Str, None, None) => self.expr(v),
            (Ty::Str, None, Some(p)) => format!("{vw}.slice(0, {p})"),
            (Ty::Int, Some(k @ ('x' | 'X' | 'b' | 'o')), None) => {
                let radix = match k {
                    'b' => 2,
                    'o' => 8,
                    _ => 16,
                };
                if k == 'X' { format!("{vw}.toString(16).toUpperCase()") } else { format!("{vw}.toString({radix})") }
            }
            (_, Some('%'), p) if numeric => format!("({} * 100).toFixed({}) + '%'", self.wrap(v, P_MULTIPLICATIVE), p.unwrap_or(0)),
            (_, Some('e'), p) if numeric => format!("{vw}.toExponential({}).replace('e+', 'e')", p.unwrap_or(6)),
            (_, Some('f'), p) if numeric => format!("{vw}.toFixed({})", p.unwrap_or(6)),
            (_, None, Some(p)) if numeric => format!("{vw}.toFixed({p})"),
            (Ty::Int, None, None) => format!("String({})", self.expr(v)),
            _ => {
                let why = "only a str, an int, or a number with a precision prints the same in both languages";
                return (self.refuse(v.span().start(), format!("format spec `{spec}`"), why), P_PRIMARY);
            }
        };
        let text = if sp.group && numeric { format!("{text}.replace(/^(-?)(\\d+)/, (_, s, d) => s + d.replace(/\\B(?=(\\d{{3}})+$)/g, ','))") } else { text };
        let text = if sp.plus && numeric { format!("((__t) => __t.startsWith('-') ? __t : '+' + __t)({text})") } else { text };
        if sp.width == 0 {
            return (text, P_POSTFIX);
        }
        let w = sp.width;
        let fill = names::quote(&sp.fill.unwrap_or(' ').to_string());
        let out = if sp.zero && numeric && sp.align.is_none() {
            format!("{text}.replace(/^([+-]?)(.*)$/, (_, s, d) => s + d.padStart({w} - s.length, '0'))")
        } else {
            match sp.align.unwrap_or(if numeric { '>' } else { '<' }) {
                '<' => format!("{text}.padEnd({w}, {fill})"),
                '^' => format!("((__t, __g = Math.max(0, {w} - __t.length)) => {fill}.repeat(__g >> 1) + __t + {fill}.repeat(__g - (__g >> 1)))({text})"),
                _ => format!("{text}.padStart({w}, {fill})"),
            }
        };
        (out, P_POSTFIX)
    }

    // r[impl lina.array.lane-tree]
    // Only parameter arithmetic can cross a pass boundary. Hoist shape
    // joins before writing any lane. A length of zero beats a singleton.
    fn lane_tree(&mut self, root: &Call) -> Option<String> {
        if !root.arguments.iter().any(|a| matches!(a.value.kind(), ExprKind::Call(_) | ExprKind::Access(Access::Square { .. }))) {
            return None;
        }
        struct Input { text: String, rank: usize, gather: Option<String> }
        fn scalar(g: &mut Gen<'_>, c: &Call, inputs: &mut Vec<Input>) -> Option<String> {
            let name = &c.left.as_ident()?.lexeme;
            let f = g.decls.fns.get(name)?;
            if g.lookup(name).is_some() || !f.lane_arithmetic() || f.parameters.len() != c.arguments.len()
                || !f.parameters.iter().all(|p| p.annotation.as_ref().is_some_and(|a| g.decls.ty(a).is_number()))
                || !g.decls.ty(f.return_type.as_ref()?).is_number() { return None }
            let mut args = vec![];
            for arg in &c.arguments {
                if arg.name.is_some() { return None }
                let (e, gather) = match arg.value.kind() {
                    ExprKind::Call(nested) => {
                        args.push(scalar(g, nested, inputs)?);
                        continue;
                    }
                    ExprKind::Ident(_) | ExprKind::Literal(Literal::Int(_) | Literal::Float(_)) => (&arg.value, None),
                    ExprKind::Access(Access::Square { left, key, kind: AccessKind::Direct })
                        if inputs.is_empty() && left.as_ident().is_some() && key.as_ident().is_some()
                        && matches!(g.prove(left), Ty::List(t) if t.is_number())
                        && matches!(g.prove(key), Ty::List(t) if *t == Ty::Int)
                        => (key, Some(g.expr(left))),
                    _ => return None,
                };
                let mut ty = g.prove(e);
                let mut rank = 0;
                while let Ty::List(inner) = ty { rank += 1; ty = *inner; }
                if matches!(ty, Ty::Bytes | Ty::TypedArray(_)) { rank += 1 }
                else if !ty.is_number() { return None }
                let text = g.expr(e);
                if rank == 0 { args.push(text); continue }
                let j = inputs.iter().position(|a| a.text == text && a.gather == gather)
                    .unwrap_or_else(|| { inputs.push(Input { text, rank, gather }); inputs.len()-1 });
                let value = format!("$a{j}_1[$a{j}_1.length === 1 ? 0 : $i1]");
                args.push(if inputs[j].gather.is_some() { format!("$src[{value}]") } else { value });
            }
            g.note_value_use(name);
            Some(format!("{}({})", names::camel(name), args.join(", ")))
        }
        let mut inputs = vec![];
        let body = scalar(self, root, &mut inputs)?;
        let rank = inputs.iter().map(|x| x.rank).max()?;
        let mut code = String::new();
        let mut params = vec![];
        let mut args = vec![];
        for (j,x) in inputs.iter().enumerate() {
            let mut ty = "number".to_string();
            for _ in 0..x.rank { ty = format!("ArrayLike<{ty}>"); }
            params.push(format!("$a{j}_{}: {ty}",x.rank));
            args.push(x.text.clone());
            if let Some(src) = &x.gather {
                params.push("$src: ArrayLike<number>".into());
                args.push(src.clone());
                code.push_str("for (let $k = 0; $k < $a0_1.length; ++$k) { const $id = $a0_1[$k]; if (!Number.isInteger($id) || $id < 0 || $id >= $src.length) throw new RangeError(); } ");
            }
        }
        for d in (1..=rank).rev() {
            let axis = inputs.iter().enumerate().filter(|(_,x)| x.rank >= d).map(|(j,_)| format!("$a{j}_{d}")).collect::<Vec<_>>();
            code.push_str(&format!("let $n{d} = {}.length; ",axis[0]));
            for x in &axis[1..] {
                code.push_str(&format!("if ($n{d} === 1) $n{d} = {x}.length; else if ({x}.length !== 1 && {x}.length !== $n{d}) throw new RangeError(); "));
            }
            code.push_str(&format!("const $out{d} = new Array<number{}>($n{d}); for (let $i{d} = 0; $i{d} < $n{d}; ++$i{d}) {{ ","[]".repeat(d-1)));
            if d > 1 {
                for (j,x) in inputs.iter().enumerate() {
                    if x.rank >= d {
                        code.push_str(&format!("const $a{j}_{} = $a{j}_{d}[$a{j}_{d}.length === 1 ? 0 : $i{d}]; ",d-1));
                    }
                }
            }
        }
        code.push_str(&format!("$out1[$i1] = {body}; }} "));
        for d in 2..=rank { code.push_str(&format!("$out{d}[$i{d}] = $out{}; }} ",d-1)); }
        Some(format!("(({}) => {{ {code}return $out{rank}; }})({})", params.join(", "),args.join(", ")))
    }

    fn call(&mut self, call: &Call, at: usize) -> (String, u8) {
        if let Some(ident) = call.left.as_ident()
            && ident.lexeme == "__cinch_with_fields"
            && call.arguments.len() >= 3
            && (call.arguments.len() - 1) % 2 == 0
        {
            let base = self.expr(&call.arguments[0].value);
            let mut parts = vec![format!("...{base}")];
            for pair in call.arguments[1..].chunks_exact(2) {
                if let ExprKind::Literal(Literal::String(key)) = pair[0].value.kind() {
                    let val = self.expr(&pair[1].value);
                    parts.push(format!("{key}: {val}"));
                }
            }
            return (format!("({{ {} }})", parts.join(", ")), P_PRIMARY);
        }
        if let ExprKind::Access(Access::Dot { right, .. }) = call.left.kind()
            && let Some(error) = self.invalid_dot_member(right)
        {
            return (error, P_POSTFIX);
        }
        if let Some(tree) = self.lane_tree(call) { return (tree, P_POSTFIX) }
        if let Some((rank, _)) = self.broadcast_pair(call) {
            let name = &call.left.as_ident().unwrap().lexeme;
            self.note_value_use(name);
            let f = names::camel(name);
            let axes = rank[0].max(rank[1]);
            let mut value = format!("{f}(a1[a1.length === 1 ? 0 : i1], b1[b1.length === 1 ? 0 : i1])");
            for d in 1..=axes {
                let [a, b] = [0, 1].map(|i| {
                    let x = if d == axes {
                        let arg = &call.arguments[i].value;
                        self.expr_arg(arg)
                    } else {
                        let outer = d + 1;
                        let v = if i == 0 { "a" } else { "b" };
                        format!("{v}{outer}[{v}{outer}.length === 1 ? 0 : i{outer}]")
                    };
                    if rank[i] < d { format!("[{x}]") } else { x }
                });
                let [ta, tb] = [0, 1].map(|i| {
                    format!(
                        "ArrayLike<Parameters<typeof {f}>[{i}]{}>",
                        "[]".repeat(rank[i].min(d - 1))
                    )
                });
                value = format!(
                    "((a{d}: {ta}, b{d}: {tb}) => {{ if (a{d}.length !== b{d}.length && a{d}.length !== 1 && b{d}.length !== 1) throw new RangeError(); const n = a{d}.length === 1 ? b{d}.length : a{d}.length; return Array.from({{length:n}}, (_,i{d}) => {value}); }})({a}, {b})"
                );
            }
            return (value, P_POSTFIX);
        }
        if let Some((base, names, _, rank)) = self.lifted(call) {
            let mut body = format!("__lane{rank}");
            for name in names.iter().rev() {
                self.note_value_use(name);
                body = format!("{}({body})", names::camel(name));
            }
            for depth in (1..=rank).rev() {
                let parent = if depth == 1 {
                    self.wrap(base, P_POSTFIX)
                } else {
                    format!("__lane{}", depth - 1)
                };
                body = if depth == 1 && matches!(self.prove(base), Ty::Bytes | Ty::TypedArray(_)) {
                    format!("Array.from({parent}, __lane{depth} => {body})")
                } else {
                    format!("{parent}.map(__lane{depth} => {body})")
                };
            }
            return (body, P_POSTFIX);
        }
        if let Some(named) = call.arguments.iter().find_map(|a| a.name.as_ref()) {
            return (self.refuse(named.span().start(), "named argument", "pass arguments in order"), P_POSTFIX);
        }
        match call.left.kind() {
            ExprKind::Access(Access::Dot { left, right, kind: AccessKind::Direct }) if right.as_ident().is_some() => {
                self.method(left, right.as_ident().unwrap(), &call.arguments)
            }
            ExprKind::Access(Access::Dot { left, right, kind: AccessKind::Option }) if right.as_ident().is_some() => {
                if matches!(self.prove(left), Ty::Opt(ref inner) if matches!(**inner, Ty::Int | Ty::Float | Ty::Bool)) {
                    return (self.refuse(at, "option chain `?.`", "a missing value is undefined in TypeScript and null in Nina; match on the option"), P_POSTFIX);
                }
                let m = right.as_ident().unwrap();
                if let Some(done) =
                    self.opt_lina_method(left, m.lexeme.as_str(), &call.arguments, at)
                {
                    return done;
                }
                let recv = self.wrap(left, P_POSTFIX);
                let args: Vec<String> = call.arguments.iter().map(|a| self.expr_arg(&a.value)).collect();
                let ts_m = match m.lexeme.as_str() {
                    "starts_with" => "startsWith",
                    "ends_with" => "endsWith",
                    "slice_from" => "slice",
                    "to_lower" => "toLowerCase",
                    "to_upper" => "toUpperCase",
                    other => other,
                };
                (format!("{recv}?.{ts_m}({})", args.join(", ")), P_POSTFIX)
            }
            ExprKind::Access(Access::DoubleColon { left, right }) => {
                if left.as_ident().is_some_and(|i| i.lexeme == "dict") && right.lexeme == "new" && call.arguments.is_empty() {
                    return ("{}".into(), P_PRIMARY);
                }
                // `k::f(x)` from `use "kit" as k;` (r[impl lina.use.page.as])
                if let Some(q) = self.path_name(&call.left).filter(|q| q.contains("::") && self.decls.fns.contains_key(q)) {
                    self.note_value_use(&q);
                    let args: Vec<String> = call.arguments.iter().map(|a| self.expr_arg(&a.value)).collect();
                    let callee = crate::ty::ts_path(&q, true);
                    return (format!("{callee}({})", args.join(", ")), P_POSTFIX);
                }
                if let Some(cls) = left.as_ident() {
                    if right.lexeme == "new" {
                        let args: Vec<String> = call.arguments.iter().map(|a| self.expr_arg(&a.value)).collect();
                        if self.decls.classes.contains(&cls.lexeme) {
                            self.note_value_use(&cls.lexeme);
                            if self.in_check {
                                self.used_fns.insert(cls.lexeme.clone());
                            }
                            return (format!("new {}({})", cls.lexeme, args.join(", ")), P_POSTFIX);
                        }
                        if let Some(js_cls) = self.decls.globals.get(&cls.lexeme) {
                            return (format!("new {js_cls}({})", args.join(", ")), P_POSTFIX);
                        }
                        if is_builtin_js_class(&cls.lexeme) {
                            return (format!("new {}({})", cls.lexeme, args.join(", ")), P_POSTFIX);
                        }
                        if let Some(imp) = self.decls.imported.get(&cls.lexeme) {
                            let local_name = imp.local_name.clone();
                            self.note_value_use(&cls.lexeme);
                            return (format!("new {local_name}({})", args.join(", ")), P_POSTFIX);
                        }
                        if self.lookup(&cls.lexeme).is_some() || self.decls.consts.contains_key(&cls.lexeme) || self.decls.fns.contains_key(&cls.lexeme) {
                            return (format!("new {}({})", names::camel(&cls.lexeme), args.join(", ")), P_POSTFIX);
                        }
                    } else if self.decls.classes.contains(&cls.lexeme)
                        || self.decls.globals.contains_key(&cls.lexeme)
                        || self.decls.imported.contains_key(&cls.lexeme)
                    {
                        let receiver = if let Some(js_cls) = self.decls.globals.get(&cls.lexeme) {
                            js_cls.clone()
                        } else if let Some(imp) = self.decls.imported.get(&cls.lexeme) {
                            let n = imp.ts_name.clone();
                            self.note_value_use(&cls.lexeme);
                            n
                        } else {
                            cls.lexeme.clone()
                        };
                        let args: Vec<String> = call.arguments.iter().map(|a| self.expr_arg(&a.value)).collect();
                        let meth = if self.decls.globals.contains_key(&cls.lexeme) {
                            right.lexeme.clone()
                        } else {
                            names::camel(&right.lexeme)
                        };
                        return (format!("{receiver}.{meth}({})", args.join(", ")), P_POSTFIX);
                    }
                }
                // `E::parse(s)` on a data-free enum (r[impl lina.enum.text], r[impl lina.eject.twins])
                if right.lexeme == "parse" && call.arguments.len() == 1 {
                    if let Some(en) = self.path_name(left) {
                        if let Some(out) = self.enum_parse(&en, &call.arguments[0].value) {
                            return (out, P_POSTFIX);
                        }
                    }
                }
                let enum_path = self.path_name(left);
                let member = enum_path.as_deref().and_then(|e| self.decls.member(e, &right.lexeme));
                let keys: Vec<String> = match member {
                    Some(Member::Tuple(payload)) => (0..payload.len()).map(|i| format!("_{i}")).collect(),
                    Some(Member::Struct(fields)) => fields.iter().filter_map(field_name).map(str::to_string).collect(),
                    None => return (self.refuse(at, "call through `::`", "it does not name a variant of an enum in this file"), P_POSTFIX),
                };
                let (tag_field, tag_val) = if let Some(e) = enum_path.as_deref() {
                    (self.decls.enum_tag_field(e).to_string(), self.decls.enum_tag_value(e, &right.lexeme))
                } else {
                    ("tag".to_string(), right.lexeme.clone())
                };
                let tag = format!("{tag_field}: {}", names::quote(&tag_val));
                (self.positional(Some(tag), &keys, &call.arguments, at), P_PRIMARY)
            }
            ExprKind::Ident(i)
                if self.lookup(&i.lexeme).is_none()
                    && self.decls.structs.contains_key(&i.lexeme)
                    && !self.decls.extern_structs.contains(&i.lexeme) =>
            {
                let keys: Vec<String> = self.decls.structs[&i.lexeme].fields.iter().filter_map(field_name).map(str::to_string).collect();
                let obj = self.positional(None, &keys, &call.arguments, at);
                if self.decls.classes.contains(&i.lexeme) {
                    self.note_type_use(&i.lexeme);
                    self.note_value_use(&i.lexeme);
                    if self.in_check {
                        self.used_fns.insert(i.lexeme.clone());
                    }
                    (format!("new {}({obj})", i.lexeme), P_PRIMARY)
                } else {
                    (obj, P_PRIMARY)
                }
            }
            ExprKind::Ident(i) => {
                // Builtin bridge helpers
                match i.lexeme.as_str() {
                    "await_js" | "__await" if call.arguments.len() == 1 => {
                        return (format!("(await {})", self.wrap(&call.arguments[0].value, P_UNARY)), P_PRIMARY);
                    }
                    "__opt_call" if !call.arguments.is_empty() => {
                        let callee = self.wrap(&call.arguments[0].value, P_POSTFIX);
                        let rest: Vec<String> = call.arguments[1..].iter().map(|a| self.expr_arg(&a.value)).collect();
                        return (format!("{callee}?.({})", rest.join(", ")), P_POSTFIX);
                    }
                    "__op_quot_rem" | "quot_rem" if call.arguments.len() == 2 => {
                        let a = self.wrap(&call.arguments[0].value, P_MULTIPLICATIVE);
                        let b = self.wrap(&call.arguments[1].value, P_MULTIPLICATIVE + 1);
                        return (format!("[Math.trunc({a} / {b}), {a} % {b}]"), P_PRIMARY);
                    }
                    "__lit_re" if call.arguments.len() == 1 => {
                        if let ExprKind::Literal(Literal::String(raw)) = call.arguments[0].value.kind() {
                            if let Some(rest) = raw.strip_prefix('/')
                                && let Some(slash) = rest.rfind('/')
                            {
                                let pat = &rest[..slash];
                                let flags = &rest[slash + 1..];
                                if flags.chars().all(|c| matches!(c, 'g' | 'i' | 'm' | 's' | 'u' | 'y' | 'd' | 'v')) {
                                    if flags.is_empty() {
                                        return (format!("new RegExp({})", names::quote(pat)), P_POSTFIX);
                                    }
                                    return (format!("new RegExp({}, {})", names::quote(pat), names::quote(flags)), P_POSTFIX);
                                }
                            }
                            return (format!("new RegExp({})", names::quote(raw)), P_POSTFIX);
                        }
                        return (format!("new RegExp({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "__fmt_spec" if call.arguments.len() == 2 => {
                        let ExprKind::Literal(Literal::String(spec)) = call.arguments[1].value.kind() else {
                            return (self.refuse(at, "`fmt::spec`", "the spec must be written in the f-string"), P_PRIMARY);
                        };
                        let spec = spec.clone();
                        return self.fmt_spec(at, &call.arguments[0].value, &spec);
                    }
                    "json_parse" if call.arguments.len() == 1 => {
                        return (format!("JSON.parse({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "json_stringify" if call.arguments.len() == 1 => {
                        return (format!("JSON.stringify({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "json_is_arr" if call.arguments.len() == 1 => {
                        return (format!("Array.isArray({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "json_is_obj" if call.arguments.len() == 1 => {
                        let v = self.expr(&call.arguments[0].value);
                        return (format!("(typeof {v} === 'object' && {v} !== null && !Array.isArray({v}))"), P_PRIMARY);
                    }
                    "json_is_str" if call.arguments.len() == 1 => {
                        return (format!("(typeof {} === 'string')", self.expr(&call.arguments[0].value)), P_PRIMARY);
                    }
                    "json_is_num" if call.arguments.len() == 1 => {
                        return (format!("(typeof {} === 'number')", self.expr(&call.arguments[0].value)), P_PRIMARY);
                    }
                    "json_is_bool" if call.arguments.len() == 1 => {
                        return (format!("(typeof {} === 'boolean')", self.expr(&call.arguments[0].value)), P_PRIMARY);
                    }
                    "json_as_str" if call.arguments.len() == 1 => {
                        let v = self.expr(&call.arguments[0].value);
                        return (format!("(typeof {v} === 'string' ? {v} : null)"), P_PRIMARY);
                    }
                    "json_as_num" if call.arguments.len() == 1 => {
                        let v = self.expr(&call.arguments[0].value);
                        return (format!("(typeof {v} === 'number' ? {v} : null)"), P_PRIMARY);
                    }
                    "json_as_bool" if call.arguments.len() == 1 => {
                        let v = self.expr(&call.arguments[0].value);
                        return (format!("(typeof {v} === 'boolean' ? {v} : null)"), P_PRIMARY);
                    }
                    "json_as_arr" if call.arguments.len() == 1 => {
                        let v = self.expr(&call.arguments[0].value);
                        return (format!("(Array.isArray({v}) ? {v} : null)"), P_PRIMARY);
                    }
                    "json_as_obj" if call.arguments.len() == 1 => {
                        let v = self.expr(&call.arguments[0].value);
                        return (format!("(typeof {v} === 'object' && {v} !== null && !Array.isArray({v}) ? ({v} as Record<string, unknown>) : null)"), P_PRIMARY);
                    }
                    "json_field" if call.arguments.len() == 2 => {
                        let v = self.expr(&call.arguments[0].value);
                        let k = self.expr(&call.arguments[1].value);
                        return (format!("(typeof {v} === 'object' && {v} !== null && Object.hasOwn({v}, {k}) ? ({v} as Record<string, unknown>)[{k}] : null)"), P_PRIMARY);
                    }
                    "re_new" if (1..=2).contains(&call.arguments.len()) => {
                        let pat = self.expr(&call.arguments[0].value);
                        if let Some(flags) = call.arguments.get(1) {
                            return (format!("new RegExp({pat}, {})", self.expr(&flags.value)), P_POSTFIX);
                        }
                        return (format!("new RegExp({pat})"), P_POSTFIX);
                    }
                    "re_test" if call.arguments.len() == 2 => {
                        let pat = self.expr(&call.arguments[0].value);
                        let s = self.expr(&call.arguments[1].value);
                        return (format!("new RegExp({pat}).test({s})"), P_POSTFIX);
                    }
                    "re_exec" if call.arguments.len() == 2 => {
                        let pat = self.expr(&call.arguments[0].value);
                        let s = self.expr(&call.arguments[1].value);
                        return (format!("((__m) => __m ? Array.from(__m, (x) => x ?? '') : null)(new RegExp({pat}).exec({s}))"), P_POSTFIX);
                    }
                    "re_replace" if call.arguments.len() == 3 => {
                        let s = self.wrap(&call.arguments[0].value, P_POSTFIX);
                        let pat = self.expr(&call.arguments[1].value);
                        let repl = self.expr(&call.arguments[2].value);
                        return (format!("{s}.replace(new RegExp({pat}, 'g'), {repl})"), P_POSTFIX);
                    }
                    "encode_uri_component" if call.arguments.len() == 1 => {
                        return (format!("encodeURIComponent({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "decode_uri_component" if call.arguments.len() == 1 => {
                        return (format!("decodeURIComponent({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "date_now" if call.arguments.is_empty() => {
                        return ("Date.now()".into(), P_POSTFIX);
                    }
                    "map_new" if call.arguments.is_empty() => {
                        return ("new Map()".into(), P_POSTFIX);
                    }
                    "map_of" if call.arguments.len() == 1 => {
                        return (format!("new Map({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "error_new" if call.arguments.len() == 1 => {
                        return (format!("new Error({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "ushr" if call.arguments.len() == 2 => {
                        return (format!("({} >>> {})", self.wrap(&call.arguments[0].value, P_RELATIONAL + 1), self.wrap(&call.arguments[1].value, P_RELATIONAL + 1)), P_PRIMARY);
                    }
                    "js_typeof" if call.arguments.len() == 1 => {
                        return (format!("typeof {}", self.wrap(&call.arguments[0].value, P_UNARY)), P_UNARY);
                    }
                    "is_error" if call.arguments.len() == 1 => {
                        return (format!("({} instanceof Error)", self.wrap(&call.arguments[0].value, P_RELATIONAL)), P_PRIMARY);
                    }
                    "str_of" if call.arguments.len() == 1 => {
                        return (format!("String({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "num_of" if call.arguments.len() == 1 => {
                        return (format!("Number({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "bool_of" if call.arguments.len() == 1 => {
                        return (format!("Boolean({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "arr_from" if call.arguments.len() == 1 => {
                        return (format!("Array.from({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "obj_merge" if call.arguments.len() == 2 => {
                        return (format!("({{ ...{}, ...{} }})", self.expr(&call.arguments[0].value), self.expr(&call.arguments[1].value)), P_PRIMARY);
                    }
                    "data_view" if call.arguments.len() == 1 => {
                        return (format!("new DataView({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "import_meta_url" if call.arguments.is_empty() => {
                        return ("import.meta.url".into(), P_POSTFIX);
                    }
                    "import_meta" if call.arguments.is_empty() => {
                        return ("import.meta".into(), P_POSTFIX);
                    }
                    "import_meta_env" if call.arguments.is_empty() => {
                        return ("import.meta.env".into(), P_POSTFIX);
                    }
                    "js_in" if call.arguments.len() == 2 => {
                        return (format!("({} in {})", self.wrap(&call.arguments[0].value, P_RELATIONAL), self.wrap(&call.arguments[1].value, P_RELATIONAL)), P_PRIMARY);
                    }
                    "js_instanceof" if call.arguments.len() == 2 => {
                        return (format!("({} instanceof {})", self.wrap(&call.arguments[0].value, P_RELATIONAL), self.wrap(&call.arguments[1].value, P_RELATIONAL)), P_PRIMARY);
                    }
                    "js_delete" if call.arguments.len() == 2 => {
                        return (format!("delete {}[{}]", self.wrap(&call.arguments[0].value, P_POSTFIX), self.expr(&call.arguments[1].value)), P_UNARY);
                    }
                    "js_import" if call.arguments.len() == 1 => {
                        return (format!("import({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "js_spread" | "__spread" if call.arguments.len() == 1 => {
                        return (format!("...{}", self.expr(&call.arguments[0].value)), P_PRIMARY);
                    }
                    "js_new" if !call.arguments.is_empty() => {
                        let ctor = self.wrap(&call.arguments[0].value, P_POSTFIX);
                        let rest: Vec<String> = call.arguments[1..].iter().map(|a| self.expr_arg(&a.value)).collect();
                        return (format!("new {ctor}({})", rest.join(", ")), P_POSTFIX);
                    }
                    "js_new_typed" if call.arguments.len() >= 2 => {
                        let ctor = match call.arguments[0].value.kind() {
                            ExprKind::Literal(Literal::String(s)) => {
                                self.note_value_use(s);
                                s.clone()
                            }
                            _ => self.wrap(&call.arguments[0].value, P_POSTFIX),
                        };
                        let targs = match call.arguments[1].value.kind() {
                            ExprKind::Literal(Literal::String(s)) => {
                                for tok in s.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                                    if !tok.is_empty() {
                                        self.note_type_use(tok);
                                    }
                                }
                                s.clone()
                            }
                            _ => String::new(),
                        };
                        let rest: Vec<String> = call.arguments[2..].iter().map(|a| self.expr_arg(&a.value)).collect();
                        return (format!("new {ctor}<{targs}>({})", rest.join(", ")), P_POSTFIX);
                    }
                    "js_bigint" if call.arguments.len() == 1 => {
                        if let ExprKind::Literal(Literal::String(s)) = call.arguments[0].value.kind() {
                            return (format!("{s}n"), P_PRIMARY);
                        }
                        return (format!("BigInt({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "js_omit" if call.arguments.len() == 2 => {
                        let obj = self.expr(&call.arguments[0].value);
                        let mut drops = Vec::new();
                        if let ExprKind::Literal(Literal::Array(items)) = call.arguments[1].value.kind() {
                            for (i, item) in items.iter().enumerate() {
                                if let ExprKind::Literal(Literal::String(k)) = item.kind() {
                                    drops.push(format!("{}: _o{i}", names::key(k)));
                                }
                            }
                        }
                        let pat = if drops.is_empty() { "...__r".into() } else { format!("{}, ...__r", drops.join(", ")) };
                        return (format!("((__o) => {{ const {{ {pat} }} = __o; return __r; }})({obj})"), P_POSTFIX);
                    }
                    "js_opt_field" if call.arguments.len() == 2 => {
                        if let ExprKind::Literal(Literal::String(prop)) = call.arguments[1].value.kind() {
                            return (format!("{}{}", self.wrap(&call.arguments[0].value, P_POSTFIX), names::member(prop, true)), P_POSTFIX);
                        }
                        return (format!("{}?.[{}]", self.wrap(&call.arguments[0].value, P_POSTFIX), self.expr(&call.arguments[1].value)), P_POSTFIX);
                    }
                    "js_opt_index" if call.arguments.len() == 2 => {
                        return (format!("{}?.[{}]", self.wrap(&call.arguments[0].value, P_POSTFIX), self.expr(&call.arguments[1].value)), P_POSTFIX);
                    }
                    "js_opt_call" if call.arguments.len() >= 2 => {
                        let obj = self.wrap(&call.arguments[0].value, P_POSTFIX);
                        let rest: Vec<String> = call.arguments[2..].iter().map(|a| self.expr_arg(&a.value)).collect();
                        if let ExprKind::Literal(Literal::String(meth)) = call.arguments[1].value.kind() {
                            if meth.is_empty() {
                                return (format!("{obj}?.({})", rest.join(", ")), P_POSTFIX);
                            }
                            return (
                                format!("{obj}{}({})", names::member(meth, true), rest.join(", ")),
                                P_POSTFIX,
                            );
                        }
                        return (format!("{obj}?.[{}]?.({})", self.expr(&call.arguments[1].value), rest.join(", ")), P_POSTFIX);
                    }
                    "str_from_char_code" => {
                        let args: Vec<String> = call.arguments.iter().map(|a| self.expr_arg(&a.value)).collect();
                        return (format!("String.fromCharCode({})", args.join(", ")), P_POSTFIX);
                    }
                    "str_from_code_point" => {
                        let args: Vec<String> = call.arguments.iter().map(|a| self.expr_arg(&a.value)).collect();
                        return (format!("String.fromCodePoint({})", args.join(", ")), P_POSTFIX);
                    }
                    "obj_keys" if call.arguments.len() == 1 => {
                        return (format!("Object.keys({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "obj_values" if call.arguments.len() == 1 => {
                        return (format!("Object.values({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "obj_entries" if call.arguments.len() == 1 => {
                        return (format!("Object.entries({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "obj_from_entries" if call.arguments.len() == 1 => {
                        return (format!("Object.fromEntries({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "obj_assign" => {
                        let args: Vec<String> = call.arguments.iter().map(|a| self.expr_arg(&a.value)).collect();
                        return (format!("Object.assign({})", args.join(", ")), P_POSTFIX);
                    }
                    "obj_has_own" if call.arguments.len() == 2 => {
                        return (format!("Object.hasOwn({}, {})", self.expr(&call.arguments[0].value), self.expr(&call.arguments[1].value)), P_POSTFIX);
                    }
                    "js_prop" if call.arguments.len() == 2 => {
                        if let ExprKind::Literal(Literal::String(prop)) = call.arguments[1].value.kind() {
                            return (format!("{}{}", self.wrap(&call.arguments[0].value, P_POSTFIX), names::member(prop, false)), P_POSTFIX);
                        }
                        return (format!("{}[{}]", self.wrap(&call.arguments[0].value, P_POSTFIX), self.expr(&call.arguments[1].value)), P_POSTFIX);
                    }
                    "js_set_prop" if call.arguments.len() == 3 => {
                        let obj = self.wrap(&call.arguments[0].value, P_POSTFIX);
                        let val = self.expr(&call.arguments[2].value);
                        if let ExprKind::Literal(Literal::String(prop)) = call.arguments[1].value.kind() {
                            return (format!("({obj}{} = {val})", names::member(prop, false)), P_PRIMARY);
                        }
                        return (format!("({obj}[{}] = {val})", self.expr(&call.arguments[1].value)), P_PRIMARY);
                    }
                    "js_undef" if call.arguments.is_empty() => {
                        return ("undefined".into(), P_PRIMARY);
                    }
                    "js_uninit" if call.arguments.is_empty() => {
                        return ("undefined".into(), P_PRIMARY);
                    }
                    "js_void" if call.arguments.len() == 1 => {
                        return (format!("void ({})", self.expr(&call.arguments[0].value)), P_UNARY);
                    }
                    "js_is_nullish" if call.arguments.len() == 1 => {
                        return (format!("({} == null)", self.wrap(&call.arguments[0].value, P_EQUALITY)), P_PRIMARY);
                    }
                    "js_not_nullish" if call.arguments.len() == 1 => {
                        return (format!("({} != null)", self.wrap(&call.arguments[0].value, P_EQUALITY)), P_PRIMARY);
                    }
                    "js_pred" if call.arguments.len() == 2 => {
                        if let (ExprKind::Closure(c), ExprKind::Literal(Literal::String(pred))) =
                            (call.arguments[0].value.kind(), call.arguments[1].value.kind())
                        {
                            return (self.closure_with_ret(c, None, Some(pred)), P_TERNARY);
                        }
                        return self.ex(&call.arguments[0].value);
                    }
                    "js_non_null" if call.arguments.len() == 1 => {
                        return (format!("{}!", self.wrap(&call.arguments[0].value, P_POSTFIX)), P_POSTFIX);
                    }
                    "js_at" if call.arguments.len() == 2 => {
                        return (format!("{}[{}]", self.wrap(&call.arguments[0].value, P_POSTFIX), self.expr(&call.arguments[1].value)), P_POSTFIX);
                    }
                    "js_get" if call.arguments.len() == 2 => {
                        return (format!("{}.get({})", self.wrap(&call.arguments[0].value, P_POSTFIX), self.expr(&call.arguments[1].value)), P_POSTFIX);
                    }
                    "js_find" if call.arguments.len() == 2 => {
                        return (format!("{}.find({})", self.wrap(&call.arguments[0].value, P_POSTFIX), self.expr(&call.arguments[1].value)), P_POSTFIX);
                    }
                    "js_pop" if call.arguments.len() == 1 => {
                        return (format!("{}.pop()", self.wrap(&call.arguments[0].value, P_POSTFIX)), P_POSTFIX);
                    }
                    "js_shift" if call.arguments.len() == 1 => {
                        return (format!("{}.shift()", self.wrap(&call.arguments[0].value, P_POSTFIX)), P_POSTFIX);
                    }
                    "js_exec" if call.arguments.len() == 2 => {
                        return (format!("{}.exec({})", self.wrap(&call.arguments[0].value, P_POSTFIX), self.expr(&call.arguments[1].value)), P_POSTFIX);
                    }
                    "js_match" if call.arguments.len() == 2 => {
                        return (format!("{}.match({})", self.wrap(&call.arguments[0].value, P_POSTFIX), self.expr(&call.arguments[1].value)), P_POSTFIX);
                    }
                    "js_match_all" if call.arguments.len() == 2 => {
                        return (format!("{}.matchAll({})", self.wrap(&call.arguments[0].value, P_POSTFIX), self.expr(&call.arguments[1].value)), P_POSTFIX);
                    }
                    "js_coalesce_assign" if call.arguments.len() == 2 => {
                        return (format!("({} ??= {})", self.expr(&call.arguments[0].value), self.expr(&call.arguments[1].value)), P_PRIMARY);
                    }
                    "js_tagged" if call.arguments.len() >= 2 => {
                        let tag = self.wrap(&call.arguments[0].value, P_POSTFIX);
                        if let ExprKind::Literal(Literal::Array(parts)) = call.arguments[1].value.kind() {
                            let mut out = format!("{tag}`");
                            for (i, part) in parts.iter().enumerate() {
                                if let ExprKind::Literal(Literal::String(raw)) = part.kind() {
                                    out.push_str(raw);
                                }
                                if let Some(val) = call.arguments.get(2 + i) {
                                    out.push_str(&format!("${{{}}}", self.expr(&val.value)));
                                }
                            }
                            out.push('`');
                            return (out, P_POSTFIX);
                        }
                        let rest: Vec<String> = call.arguments[1..].iter().map(|a| self.expr_arg(&a.value)).collect();
                        return (format!("{tag}({})", rest.join(", ")), P_POSTFIX);
                    }
                    "js_as" if call.arguments.len() == 2 => {
                        if let ExprKind::Literal(Literal::String(ty_str)) = call.arguments[1].value.kind() {
                            for tok in ty_str.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                                if !tok.is_empty() {
                                    self.note_type_use(tok);
                                }
                            }
                            return (format!("({} as {ty_str})", self.wrap(&call.arguments[0].value, P_PRIMARY)), P_PRIMARY);
                        }
                        return self.ex(&call.arguments[0].value);
                    }
                    "js_async" | "__async" if call.arguments.len() == 1 => {
                        if let ExprKind::Closure(c) = call.arguments[0].value.kind() {
                            return (format!("async {}", self.closure(c, None)), P_TERNARY);
                        }
                        return (format!("async {}", self.expr(&call.arguments[0].value)), P_TERNARY);
                    }
                    "sv_state" if call.arguments.len() == 1 => {
                        let is_undef = matches!(call.arguments[0].value.kind(), ExprKind::Ident(i) if i.lexeme == "undefined")
                            || matches!(call.arguments[0].value.kind(), ExprKind::Call(c) if c.left.as_ident().is_some_and(|i| i.lexeme == "js_undef") && c.arguments.is_empty());
                        if is_undef {
                            return ("$state()".into(), P_POSTFIX);
                        }
                        return (format!("$state({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "sv_state" if call.arguments.len() == 2 => {
                        if let ExprKind::Literal(Literal::String(targs)) = call.arguments[0].value.kind() {
                            for tok in targs.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                                if !tok.is_empty() {
                                    self.note_type_use(tok);
                                }
                            }
                            let is_undef = matches!(call.arguments[1].value.kind(), ExprKind::Ident(i) if i.lexeme == "undefined")
                                || matches!(call.arguments[1].value.kind(), ExprKind::Call(c) if c.left.as_ident().is_some_and(|i| i.lexeme == "js_undef") && c.arguments.is_empty());
                            if is_undef {
                                return (format!("$state<{targs}>()"), P_POSTFIX);
                            }
                            return (format!("$state<{targs}>({})", self.expr(&call.arguments[1].value)), P_POSTFIX);
                        }
                        return (format!("$state({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "sv_state_raw" if call.arguments.len() == 1 => {
                        let is_undef = matches!(call.arguments[0].value.kind(), ExprKind::Ident(i) if i.lexeme == "undefined")
                            || matches!(call.arguments[0].value.kind(), ExprKind::Call(c) if c.left.as_ident().is_some_and(|i| i.lexeme == "js_undef") && c.arguments.is_empty());
                        if is_undef {
                            return ("$state.raw()".into(), P_POSTFIX);
                        }
                        return (format!("$state.raw({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "sv_state_raw" if call.arguments.len() == 2 => {
                        if let ExprKind::Literal(Literal::String(targs)) = call.arguments[0].value.kind() {
                            for tok in targs.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                                if !tok.is_empty() {
                                    self.note_type_use(tok);
                                }
                            }
                            let is_undef = matches!(call.arguments[1].value.kind(), ExprKind::Call(c) if c.left.as_ident().is_some_and(|i| i.lexeme == "js_undef") && c.arguments.is_empty());
                            if is_undef {
                                return (format!("$state.raw<{targs}>()"), P_POSTFIX);
                            }
                            return (format!("$state.raw<{targs}>({})", self.expr(&call.arguments[1].value)), P_POSTFIX);
                        }
                        return (format!("$state.raw({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "sv_derived" if call.arguments.len() == 1 => {
                        return (format!("$derived({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "sv_derived_by" if call.arguments.len() == 1 => {
                        return (format!("$derived.by({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "sv_effect" if call.arguments.len() == 1 => {
                        return (format!("$effect({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "sv_effect_root" if call.arguments.len() == 1 => {
                        return (format!("$effect.root({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "js_method" if call.arguments.len() >= 2 => {
                        let obj = self.wrap(&call.arguments[0].value, P_POSTFIX);
                        let rest: Vec<String> = call.arguments[2..].iter().map(|a| self.expr_arg(&a.value)).collect();
                        if let ExprKind::Literal(Literal::String(meth)) = call.arguments[1].value.kind() {
                            return (format!("{obj}{}({})", names::member(meth, false), rest.join(", ")), P_POSTFIX);
                        }
                        return (format!("{obj}[{}]({})", self.expr(&call.arguments[1].value), rest.join(", ")), P_POSTFIX);
                    }
                    "js_method_typed" if call.arguments.len() >= 3 => {
                        let obj = self.wrap(&call.arguments[0].value, P_POSTFIX);
                        let rest: Vec<String> = call.arguments[3..].iter().map(|a| self.expr_arg(&a.value)).collect();
                        if let (ExprKind::Literal(Literal::String(meth)), ExprKind::Literal(Literal::String(targs))) =
                            (call.arguments[1].value.kind(), call.arguments[2].value.kind())
                        {
                            for tok in targs.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                                if !tok.is_empty() {
                                    self.note_type_use(tok);
                                }
                            }
                            return (
                                format!(
                                    "{obj}{}<{targs}>({})",
                                    names::member(meth, false),
                                    rest.join(", ")
                                ),
                                P_POSTFIX,
                            );
                        }
                        return (format!("{obj}[{}]({})", self.expr(&call.arguments[1].value), rest.join(", ")), P_POSTFIX);
                    }
                    "js_call_typed" if call.arguments.len() >= 2 => {
                        let callee = self.wrap(&call.arguments[0].value, P_POSTFIX);
                        let rest: Vec<String> = call.arguments[2..].iter().map(|a| self.expr_arg(&a.value)).collect();
                        if let ExprKind::Literal(Literal::String(targs)) = call.arguments[1].value.kind() {
                            for tok in targs.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
                                if !tok.is_empty() {
                                    self.note_type_use(tok);
                                }
                            }
                            return (format!("{callee}<{targs}>({})", rest.join(", ")), P_POSTFIX);
                        }
                        return (format!("{callee}({})", rest.join(", ")), P_POSTFIX);
                    }
                    "set_new" if call.arguments.is_empty() => {
                        return ("new Set()".into(), P_POSTFIX);
                    }
                    "set_of" if call.arguments.len() == 1 => {
                        return (format!("new Set({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "bytes_new" if call.arguments.len() == 1 => {
                        return (format!("new Uint8Array({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "f32_array" if call.arguments.len() == 1 => {
                        return (format!("new Float32Array({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "f64_array" if call.arguments.len() == 1 => {
                        return (format!("new Float64Array({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "i32_array" if call.arguments.len() == 1 => {
                        return (format!("new Int32Array({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "u32_array" if call.arguments.len() == 1 => {
                        return (format!("new Uint32Array({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "u8_array" if call.arguments.len() == 1 => {
                        return (format!("new Uint8Array({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "u16_array" if call.arguments.len() == 1 => {
                        return (format!("new Uint16Array({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "utf8_encode" if call.arguments.len() == 1 => {
                        return (format!("new TextEncoder().encode({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    "utf8_decode" if call.arguments.len() == 1 => {
                        return (format!("new TextDecoder().decode({})", self.expr(&call.arguments[0].value)), P_POSTFIX);
                    }
                    _ => {}
                }
                let callee = self.expr(&call.left);
                let args: Vec<String> = call.arguments.iter().map(|a| self.expr_arg(&a.value)).collect();
                (format!("{callee}({})", args.join(", ")), P_POSTFIX)
            }
            ExprKind::Access(access @ Access::Dot { .. }) => self.access(access, at),
            _ => {
                let callee = self.wrap(&call.left, P_POSTFIX);
                let args: Vec<String> = call.arguments.iter().map(|a| self.expr_arg(&a.value)).collect();
                (format!("{callee}({})", args.join(", ")), P_POSTFIX)
            }
        }
    }

    fn positional(&mut self, tag: Option<String>, keys: &[String], args: &[Argument], at: usize) -> String {
        if keys.len() != args.len() {
            return self.refuse(at, "positional construction", "the number of arguments is not the number of declared fields");
        }
        let fields: Vec<String> = keys.iter().zip(args).map(|(k, a)| self.field(k, &a.value)).collect();
        braces(tag.into_iter().chain(fields).collect())
    }

    fn method(&mut self, recv: &Expr, name: &Ident, args: &[Argument]) -> (String, u8) {
        let at = name.span().start();
        let recv_ty = self.prove(recv).unwrap_nullish();
        let m = name.lexeme.as_str();

        // `e.name()` on a data-free enum (r[impl lina.enum.text])
        if m == "name" && args.is_empty() {
            if let Ty::Enum(en) = &recv_ty {
                if let Some(out) = self.enum_name(en, recv) {
                    return out;
                }
            }
        }
        // `x.wrap(n)`: the floored remainder, in `0..n` for `n > 0` (r[impl lina.op.wrap], r[impl lina.eject.twins])
        if m == "wrap" && args.len() == 1 && recv_ty.is_number() && self.prove(&args[0].value).unwrap_nullish().is_number() {
            let x = self.wrap(recv, P_MULTIPLICATIVE);
            let n = self.wrap(&args[0].value, P_MULTIPLICATIVE);
            let simple = |t: &str| t.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.');
            if simple(&x) && simple(&n) {
                return (format!("((({x} % {n}) + {n}) % {n})"), P_PRIMARY);
            }
            return (format!("((x: number, n: number) => ((x % n) + n) % n)({}, {})", self.expr_arg(recv), self.expr_arg(&args[0].value)), P_POSTFIX);
        }

        // Closure held in a struct field (`ctx.blocked(a.from)`, `a.label(id)`) or class impl method.
        if let Ty::Struct(s) = &recv_ty {
            if let Some(ann) = self.decls.field(s, m) {
                let ft = self.decls.ty(ann).unwrap_nullish();
                let callable_field = matches!(ft, Ty::Fn(_, _) | Ty::Any | Ty::Unknown | Ty::Json)
                    || matches!(&ft, Ty::Struct(fn_s) if self.decls.raw_types.contains_key(fn_s));
                if callable_field {
                    let recv_ts = self.wrap(recv, P_POSTFIX);
                    let args_ts: Vec<String> = args.iter().map(|a| self.expr_arg(&a.value)).collect();
                    return (format!("{recv_ts}.{m}({})", args_ts.join(", ")), P_POSTFIX);
                }
            }
            if self.decls.impl_method(s, m).is_some() {
                let recv_ts = self.wrap(recv, P_POSTFIX);
                let ts_m = names::camel(m);
                let args_ts: Vec<String> = args.iter().map(|a| self.expr_arg(&a.value)).collect();
                return (format!("{recv_ts}.{ts_m}({})", args_ts.join(", ")), P_POSTFIX);
            }
            if self.decls.extern_structs.contains(s)
                || self.decls.class_extends.contains_key(s)
                || self.decls.raw_types.contains_key(s)
            {
                let recv_ts = self.wrap(recv, P_POSTFIX);
                let args_ts: Vec<String> = args.iter().map(|a| self.expr_arg(&a.value)).collect();
                return (format!("{recv_ts}.{m}({})", args_ts.join(", ")), P_POSTFIX);
            }
        }
        if matches!(&recv_ty, Ty::Any | Ty::Json | Ty::Unknown | Ty::Union(_)) {
            let recv_ts = self.wrap(recv, P_POSTFIX);
            let args_ts: Vec<String> = args.iter().map(|a| self.expr_arg(&a.value)).collect();
            return match m {
                "utf16_len" if args.is_empty() => (format!("{recv_ts}.length"), P_POSTFIX),
                "len" if args.is_empty() => (format!("{recv_ts}.length"), P_POSTFIX),
                "is_finite" if args.is_empty() => (format!("Number.isFinite({recv_ts})"), P_POSTFIX),
                "is_nan" if args.is_empty() => (format!("Number.isNaN({recv_ts})"), P_POSTFIX),
                "is_integer" if args.is_empty() => (format!("Number.isInteger({recv_ts})"), P_POSTFIX),
                "to_fixed" if args.len() == 1 => (format!("{recv_ts}.toFixed({})", args_ts[0]), P_POSTFIX),
                "to_radix" if args.len() == 1 => (format!("{recv_ts}.toString({})", args_ts[0]), P_POSTFIX),
                "to_str" if args.is_empty() => (format!("String({recv_ts})"), P_POSTFIX),
                "to_int" if args.is_empty() => (format!("Math.trunc({recv_ts})"), P_POSTFIX),
                // A number is already a float in TypeScript; `.to_float()`
                // was emitted as a call that does not exist.
                "to_float" if args.is_empty() => (recv_ts, P_POSTFIX),
                "floor" | "ceil" | "round" | "abs" | "sqrt" | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "sinh" | "cosh" | "tanh" | "trunc" | "exp" | "log2" | "log10" | "cbrt" | "fround" | "clz32" if args.is_empty() => {
                    (format!("Math.{m}({recv_ts})"), P_POSTFIX)
                }
                "ln" if args.is_empty() => (format!("Math.log({recv_ts})"), P_POSTFIX),
                "signum" if args.is_empty() => (format!("Math.sign({recv_ts})"), P_POSTFIX),
                "min" if args.is_empty() => (format!("Math.min(...{recv_ts})"), P_POSTFIX),
                "max" if args.is_empty() => (format!("Math.max(...{recv_ts})"), P_POSTFIX),
                "min" | "max" | "pow" | "hypot" | "atan2" | "imul" if args.len() == 1 && recv_ts != "Math" => {
                    (format!("Math.{m}({recv_ts}, {})", args_ts[0]), P_POSTFIX)
                }
                "contains" if args.len() == 1 => (format!("{recv_ts}.includes({})", args_ts[0]), P_POSTFIX),
                "to_lower" if args.is_empty() => (format!("{recv_ts}.toLowerCase()"), P_POSTFIX),
                "to_upper" if args.is_empty() => (format!("{recv_ts}.toUpperCase()"), P_POSTFIX),
                "trim_start" if args.is_empty() => (format!("{recv_ts}.trimStart()"), P_POSTFIX),
                "trim_end" if args.is_empty() => (format!("{recv_ts}.trimEnd()"), P_POSTFIX),
                "starts_with" if (1..=2).contains(&args.len()) => (format!("{recv_ts}.startsWith({})", args_ts.join(", ")), P_POSTFIX),
                "ends_with" if (1..=2).contains(&args.len()) => (format!("{recv_ts}.endsWith({})", args_ts.join(", ")), P_POSTFIX),
                "pad_start" => (format!("{recv_ts}.padStart({})", args_ts.join(", ")), P_POSTFIX),
                "pad_end" => (format!("{recv_ts}.padEnd({})", args_ts.join(", ")), P_POSTFIX),
                "index_of" => (format!("{recv_ts}.indexOf({})", args_ts.join(", ")), P_POSTFIX),
                "last_index_of" => (format!("{recv_ts}.lastIndexOf({})", args_ts.join(", ")), P_POSTFIX),
                "char_code_at" if args.len() == 1 => (format!("{recv_ts}.charCodeAt({})", args_ts[0]), P_POSTFIX),
                "code_point_at" if args.len() == 1 => (format!("({recv_ts}.codePointAt({}) ?? 0)", args_ts[0]), P_PRIMARY),
                "char_at" if args.len() == 1 => (format!("{recv_ts}.charAt({})", args_ts[0]), P_POSTFIX),
                "locale_compare" if args.len() == 1 => (format!("{recv_ts}.localeCompare({})", args_ts[0]), P_POSTFIX),
                "match_all" if args.len() == 1 => (format!("Array.from({recv_ts}.matchAll({}), (__m) => Array.from(__m, (x) => x ?? ''))", args_ts[0]), P_POSTFIX),
                "slice_from" if args.len() == 1 => (format!("{recv_ts}.slice({})", args_ts[0]), P_POSTFIX),
                "for_each" if args.len() == 1 => (format!("{recv_ts}.forEach({})", args_ts[0]), P_POSTFIX),
                "find_index" if args.len() == 1 => (format!("{recv_ts}.findIndex({})", args_ts[0]), P_POSTFIX),
                "flat_map" if args.len() == 1 => (format!("{recv_ts}.flatMap({})", args_ts[0]), P_POSTFIX),
                "flatten" if args.is_empty() => (format!("{recv_ts}.flat()"), P_POSTFIX),
                "any" if args.len() == 1 && !matches!(recv_ts.as_str(), "Promise" | "AbortSignal") => (format!("{recv_ts}.some({})", args_ts[0]), P_POSTFIX),
                "all" if args.len() == 1 && recv_ts != "Promise" => (format!("{recv_ts}.every({})", args_ts[0]), P_POSTFIX),
                "sort_in_place" if args.len() == 1 => (format!("{recv_ts}.sort({})", args_ts[0]), P_POSTFIX),
                "sorted" if args.is_empty() => (format!("{recv_ts}.toSorted()"), P_POSTFIX),
                "extend" if args.len() == 1 => (format!("{recv_ts}.push(...{})", args_ts[0]), P_POSTFIX),
                "replace_once" if args.len() == 2 => (format!("{recv_ts}.replace({}, {})", args_ts[0], args_ts[1]), P_POSTFIX),
                "replace" if args.len() == 2 => {
                    let is_re = self.prove(&args[0].value) == Ty::Regex;
                    let meth = if is_re { "replace" } else { "replaceAll" };
                    (format!("{recv_ts}.{meth}({}, {})", args_ts[0], args_ts[1]), P_POSTFIX)
                }
                _ => (format!("{recv_ts}.{m}({})", args_ts.join(", ")), P_POSTFIX),
            };
        }

        // Number methods (`int` / `float`)
        if recv_ty.is_number() {
            let r = self.expr(recv);
            let r_wrap = self.wrap(recv, P_POSTFIX);
            let mut a0 = || args.first().map(|a| self.expr(&a.value));
            match (m, args.len()) {
                ("abs", 0) => return (format!("Math.abs({r})"), P_POSTFIX),
                ("floor", 0) => return (format!("Math.floor({r})"), P_POSTFIX),
                ("ceil", 0) => return (format!("Math.ceil({r})"), P_POSTFIX),
                ("round", 0) => return (format!("Math.round({r})"), P_POSTFIX),
                ("sqrt", 0) => return (format!("Math.sqrt({r})"), P_POSTFIX),
                ("sin", 0) => return (format!("Math.sin({r})"), P_POSTFIX),
                ("cos", 0) => return (format!("Math.cos({r})"), P_POSTFIX),
                ("tan", 0) => return (format!("Math.tan({r})"), P_POSTFIX),
                ("asin", 0) => return (format!("Math.asin({r})"), P_POSTFIX),
                ("acos", 0) => return (format!("Math.acos({r})"), P_POSTFIX),
                ("atan", 0) => return (format!("Math.atan({r})"), P_POSTFIX),
                ("sinh", 0) => return (format!("Math.sinh({r})"), P_POSTFIX),
                ("cosh", 0) => return (format!("Math.cosh({r})"), P_POSTFIX),
                ("tanh", 0) => return (format!("Math.tanh({r})"), P_POSTFIX),
                ("exp", 0) => return (format!("Math.exp({r})"), P_POSTFIX),
                ("ln", 0) => return (format!("Math.log({r})"), P_POSTFIX),
                ("signum", 0) => return (format!("Math.sign({r})"), P_POSTFIX),
                ("is_nan", 0) => return (format!("Number.isNaN({r})"), P_POSTFIX),
                ("is_finite", 0) => return (format!("Number.isFinite({r})"), P_POSTFIX),
                ("is_integer", 0) => return (format!("Number.isInteger({r})"), P_POSTFIX),
                ("is_infinite", 0) => return (format!("(!Number.isFinite({r}) && !Number.isNaN({r}))"), P_PRIMARY),
                ("to_int", 0) => return (format!("Math.trunc({r})"), P_POSTFIX),
                ("trunc", 0) => return (format!("Math.trunc({r})"), P_POSTFIX),
                ("log2", 0) => return (format!("Math.log2({r})"), P_POSTFIX),
                ("log10", 0) => return (format!("Math.log10({r})"), P_POSTFIX),
                ("cbrt", 0) => return (format!("Math.cbrt({r})"), P_POSTFIX),
                ("fround", 0) => return (format!("Math.fround({r})"), P_POSTFIX),
                ("clz32", 0) => return (format!("Math.clz32({r})"), P_POSTFIX),
                ("imul", 1) => return (format!("Math.imul({r}, {})", a0().unwrap()), P_POSTFIX),
                // The number itself, kept whole: `(a ?? 0).to_float() - b`
                // must not eject as `a ?? 0 - b`.
                ("to_float", 0) => return (r_wrap, P_POSTFIX),
                ("to_str", 0) => return (format!("String({r})"), P_POSTFIX),
                ("to_fixed", 1) => return (format!("{r_wrap}.toFixed({})", a0().unwrap()), P_POSTFIX),
                ("to_radix", 1) => return (format!("{r_wrap}.toString({})", a0().unwrap()), P_POSTFIX),
                ("toPrecision", 1) => return (format!("{r_wrap}.toPrecision({})", a0().unwrap()), P_POSTFIX),
                ("toExponential", 0) => return (format!("{r_wrap}.toExponential()"), P_POSTFIX),
                ("toExponential", 1) => return (format!("{r_wrap}.toExponential({})", a0().unwrap()), P_POSTFIX),
                ("toLocaleString" | "to_locale_string", 0) => return (format!("{r_wrap}.toLocaleString()"), P_POSTFIX),
                ("toLocaleString" | "to_locale_string", 1) => return (format!("{r_wrap}.toLocaleString({})", a0().unwrap()), P_POSTFIX),
                ("toLocaleString" | "to_locale_string", 2) => return (format!("{r_wrap}.toLocaleString({}, {})", self.expr(&args[0].value), self.expr(&args[1].value)), P_POSTFIX),
                ("format", 1) => return (format!("{r_wrap}.toFixed({})", a0().unwrap()), P_POSTFIX),
                ("min", 1) => return (format!("Math.min({r}, {})", a0().unwrap()), P_POSTFIX),
                ("max", 1) => return (format!("Math.max({r}, {})", a0().unwrap()), P_POSTFIX),
                ("pow", 1) => return (format!("Math.pow({r}, {})", a0().unwrap()), P_POSTFIX),
                ("hypot", 1) => return (format!("Math.hypot({r}, {})", a0().unwrap()), P_POSTFIX),
                ("atan2", 1) => return (format!("Math.atan2({r}, {})", a0().unwrap()), P_POSTFIX),
                ("clamp", 2) => {
                    let lo = self.expr(&args[0].value);
                    let hi = self.expr(&args[1].value);
                    return (format!("Math.min(Math.max({r}, {lo}), {hi})"), P_POSTFIX);
                }
                _ => {}
            }
        }

        // Dict methods
        if matches!(recv_ty, Ty::Dict(_)) {
            let r = self.expr(recv);
            let rw = self.wrap(recv, P_POSTFIX);
            match (m, args.len()) {
                ("len", 0) => return (format!("Object.keys({r}).length"), P_POSTFIX),
                ("is_empty", 0) => return (format!("(Object.keys({r}).length === 0)"), P_PRIMARY),
                ("keys", 0) => return (format!("Object.keys({r})"), P_POSTFIX),
                ("values", 0) => return (format!("Object.values({r})"), P_POSTFIX),
                ("pairs", 0) => return (format!("Object.entries({r})"), P_POSTFIX),
                ("contains_key", 1) => {
                    let k = self.expr(&args[0].value);
                    return (format!("Object.hasOwn({r}, {k})"), P_POSTFIX);
                }
                ("get", 1) => {
                    let k = self.expr(&args[0].value);
                    return (format!("(Object.hasOwn({r}, {k}) ? {rw}[{k}] : null)"), P_PRIMARY);
                }
                // As values, `insert` and `remove` give the value the key
                // held before, or null. A statement is a plain write
                // (`dict_effect`). r[impl tsgen.dict.effects]
                ("insert", 2) => {
                    let k = self.expr(&args[0].value);
                    let v = self.expr(&args[1].value);
                    return (
                        format!(
                            "(<V,>(d: Record<string, V>, k: string, v: V): V | null => {{ const prev = Object.hasOwn(d, k) ? d[k] : null; d[k] = v; return prev; }})({r}, {k}, {v})"
                        ),
                        P_POSTFIX,
                    );
                }
                ("remove", 1) => {
                    let k = self.expr(&args[0].value);
                    return (
                        format!(
                            "(<V,>(d: Record<string, V>, k: string): V | null => {{ if (!Object.hasOwn(d, k)) return null; const prev = d[k]; delete d[k]; return prev; }})({r}, {k})"
                        ),
                        P_POSTFIX,
                    );
                }
                _ => {
                    let args_ts: Vec<String> = args.iter().map(|a| self.expr_arg(&a.value)).collect();
                    return (format!("{rw}.{m}({})", args_ts.join(", ")), P_POSTFIX);
                }
            }
        }

        // Map<K, V> methods
        if matches!(recv_ty, Ty::Map(..)) {
            let rw = self.wrap(recv, P_POSTFIX);
            match (m, args.len()) {
                ("len" | "size", 0) => return (format!("{rw}.size"), P_POSTFIX),
                ("get", 1) => return (format!("({rw}.get({}) ?? null)", self.expr(&args[0].value)), P_PRIMARY),
                ("has", 1) => return (format!("{rw}.has({})", self.expr(&args[0].value)), P_POSTFIX),
                ("set", 2) => return (format!("{rw}.set({}, {})", self.expr(&args[0].value), self.expr(&args[1].value)), P_POSTFIX),
                ("delete", 1) => return (format!("{rw}.delete({})", self.expr(&args[0].value)), P_POSTFIX),
                ("clear", 0) => return (format!("{rw}.clear()"), P_POSTFIX),
                ("keys", 0) => return (format!("Array.from({rw}.keys())"), P_POSTFIX),
                ("values", 0) => return (format!("Array.from({rw}.values())"), P_POSTFIX),
                ("entries", 0) => return (format!("Array.from({rw}.entries())"), P_POSTFIX),
                ("forEach" | "for_each", 1) => return (format!("{rw}.forEach({})", self.expr(&args[0].value)), P_POSTFIX),
                _ => {}
            }
        }

        // Set<T> methods
        if matches!(recv_ty, Ty::Set(_)) {
            let rw = self.wrap(recv, P_POSTFIX);
            match (m, args.len()) {
                ("len" | "size", 0) => return (format!("{rw}.size"), P_POSTFIX),
                ("has", 1) => return (format!("{rw}.has({})", self.expr(&args[0].value)), P_POSTFIX),
                ("add", 1) => return (format!("{rw}.add({})", self.expr(&args[0].value)), P_POSTFIX),
                ("delete", 1) => return (format!("{rw}.delete({})", self.expr(&args[0].value)), P_POSTFIX),
                ("clear", 0) => return (format!("{rw}.clear()"), P_POSTFIX),
                ("values", 0) => return (format!("Array.from({rw}.values())"), P_POSTFIX),
                ("keys", 0) => return (format!("Array.from({rw}.keys())"), P_POSTFIX),
                ("entries", 0) => return (format!("Array.from({rw}.entries())"), P_POSTFIX),
                ("forEach" | "for_each", 1) => return (format!("{rw}.forEach({})", self.expr(&args[0].value)), P_POSTFIX),
                _ => {}
            }
        }

        // Regex methods
        if recv_ty == Ty::Regex {
            let rw = self.wrap(recv, P_POSTFIX);
            match (m, args.len()) {
                ("test", 1) => return (format!("{rw}.test({})", self.expr(&args[0].value)), P_POSTFIX),
                ("exec", 1) => {
                    let s = self.expr(&args[0].value);
                    return (format!("((__m) => __m ? Array.from(__m, (x) => x ?? '') : null)({rw}.exec({s}))"), P_POSTFIX);
                }
                // r[impl lina.str.re]
                // Lina's `Regex` methods. A `g` flag makes a JS RegExp keep `lastIndex` between
                // calls, so each one-match method copies the pattern without it and each
                // all-matches method copies it with it: no call depends on an earlier one.
                _ => {
                    let (one, all) = match lit_re(recv) {
                        Some((pat, flags)) => {
                            let flags: String = flags.chars().filter(|&c| c != 'g').collect();
                            let one = if flags.is_empty() { format!("new RegExp({})", names::quote(&pat)) } else { format!("new RegExp({}, {})", names::quote(&pat), names::quote(&flags)) };
                            (one, format!("new RegExp({}, {})", names::quote(&pat), names::quote(&format!("{flags}g"))))
                        }
                        None => (
                            format!("new RegExp({rw}.source, {rw}.flags.replace('g', ''))"),
                            format!("new RegExp({rw}.source, {rw}.flags.replace('g', '') + 'g')"),
                        ),
                    };
                    let rw = if lit_re(recv).is_some() { one.clone() } else { rw };
                    let arg = |me: &mut Self, i: usize| me.wrap(&args[i].value, P_POSTFIX);
                    match (m, args.len()) {
                        ("is_match", 1) => return (format!("({}.search({rw}) >= 0)", arg(self, 0)), P_PRIMARY),
                        ("find", 1) => return (format!("({}.match({one})?.[0] ?? null)", arg(self, 0)), P_PRIMARY),
                        ("find_all", 1) => return (format!("Array.from({}.matchAll({all}), (__m) => __m[0])", arg(self, 0)), P_POSTFIX),
                        ("captures", 1) => {
                            return (format!("((__m) => __m ? Array.from(__m, (x) => x ?? '') : [])({}.match({one}))", arg(self, 0)), P_POSTFIX);
                        }
                        ("captures_all", 1) => {
                            return (format!("Array.from({}.matchAll({all}), (__m) => Array.from(__m, (x) => x ?? ''))", arg(self, 0)), P_POSTFIX);
                        }
                        ("replace", 2) => {
                            let (s, r) = (arg(self, 0), self.expr(&args[1].value));
                            return (format!("{s}.replace({one}, {r})"), P_POSTFIX);
                        }
                        ("replace_all", 2) => {
                            let (s, r) = (arg(self, 0), self.expr(&args[1].value));
                            return (format!("{s}.replace({all}, {r})"), P_POSTFIX);
                        }
                        ("split", 1) => return (format!("{}.split({rw})", arg(self, 0)), P_POSTFIX),
                        ("source", 0) => return (format!("{rw}.source"), P_POSTFIX),
                        _ => {}
                    }
                }
            }
        }

        // Bytes (`Uint8Array`) & TypedArray methods
        if recv_ty == Ty::Bytes || matches!(recv_ty, Ty::TypedArray(_)) {
            let rw = self.wrap(recv, P_POSTFIX);
            match (m, args.len()) {
                ("len", 0) => return (format!("{rw}.length"), P_POSTFIX),
                ("get", 1) => {
                    let i = self.expr(&args[0].value);
                    return (format!("({rw}[{i}] ?? null)"), P_PRIMARY);
                }
                ("set", 1) => {
                    return (format!("{rw}.set({})", self.expr(&args[0].value)), P_POSTFIX);
                }
                ("set", 2) => {
                    let a = self.expr(&args[0].value);
                    let b = self.expr(&args[1].value);
                    return (format!("{rw}.set({a}, {b})"), P_POSTFIX);
                }
                ("slice", 0) => return (format!("{rw}.slice()"), P_POSTFIX),
                ("slice", 1) => return (format!("{rw}.slice({})", self.expr(&args[0].value)), P_POSTFIX),
                ("slice", 2) => {
                    let a = self.expr(&args[0].value);
                    let b = self.expr(&args[1].value);
                    return (format!("{rw}.subarray({a}, {b})"), P_POSTFIX);
                }
                ("subarray", 0) => return (format!("{rw}.subarray()"), P_POSTFIX),
                ("subarray", 1) => return (format!("{rw}.subarray({})", self.expr(&args[0].value)), P_POSTFIX),
                ("subarray", 2) => return (format!("{rw}.subarray({}, {})", self.expr(&args[0].value), self.expr(&args[1].value)), P_POSTFIX),
                ("slice_from", 1) => {
                    let a = self.expr(&args[0].value);
                    return (format!("{rw}.subarray(Math.max(0, {a}))"), P_POSTFIX);
                }
                ("fill", 1) => return (format!("{rw}.fill({})", self.expr(&args[0].value)), P_POSTFIX),
                ("fill", 2) => return (format!("{rw}.fill({}, {})", self.expr(&args[0].value), self.expr(&args[1].value)), P_POSTFIX),
                ("fill", 3) => return (format!("{rw}.fill({}, {}, {})", self.expr(&args[0].value), self.expr(&args[1].value), self.expr(&args[2].value)), P_POSTFIX),
                ("copy_within", 2) => return (format!("{rw}.copyWithin({}, {})", self.expr(&args[0].value), self.expr(&args[1].value)), P_POSTFIX),
                ("copy_within", 3) => return (format!("{rw}.copyWithin({}, {}, {})", self.expr(&args[0].value), self.expr(&args[1].value), self.expr(&args[2].value)), P_POSTFIX),
                ("reduce" | "every" | "some" | "map" | "filter" | "forEach" | "find" | "findIndex" | "includes" | "indexOf" | "join" | "sort" | "reverse" | "at", _) => {
                    let a_ts: Vec<String> = args.iter().map(|a| self.expr_arg(&a.value)).collect();
                    return (format!("{rw}.{m}({})", a_ts.join(", ")), P_POSTFIX);
                }
                ("for_each", 1) => return (format!("{rw}.forEach({})", self.expr(&args[0].value)), P_POSTFIX),
                ("all", 1) => return (format!("{rw}.every({})", self.expr(&args[0].value)), P_POSTFIX),
                ("any", 1) => return (format!("{rw}.some({})", self.expr(&args[0].value)), P_POSTFIX),
                ("contains", 1) => return (format!("{rw}.includes({})", self.expr(&args[0].value)), P_POSTFIX),
                _ if matches!(&recv_ty, Ty::TypedArray(t) if t == "DataView") => {
                    let args_ts: Vec<String> = args.iter().map(|a| self.expr_arg(&a.value)).collect();
                    return (format!("{rw}.{m}({})", args_ts.join(", ")), P_POSTFIX);
                }
                _ => {}
            }
        }

        // Promise combinators (`then`, `catch`, `finally`) on any value
        if matches!(m, "then" | "catch" | "finally") {
            let rw = self.wrap(recv, P_POSTFIX);
            let args_ts: Vec<String> = args.iter().map(|a| self.expr_arg(&a.value)).collect();
            return (format!("{rw}.{m}({})", args_ts.join(", ")), P_POSTFIX);
        }

        let is_list = matches!(recv_ty, Ty::List(_))
            || matches!(&recv_ty, Ty::Union(ps) if ps.iter().any(|p| matches!(p, Ty::List(_))));
        let is_str = recv_ty.is_str(self.decls)
            || matches!(&recv_ty, Ty::Union(ps) if ps.iter().any(|p| p.is_str(self.decls)));

        // Special-cased multi-expression lowerings for Str & List
        if is_str {
            let r = self.wrap(recv, P_POSTFIX);
            let r_bare = self.expr(recv);
            match (m, args.len()) {
                ("strip_prefix", 1) => {
                    let p = self.expr(&args[0].value);
                    return (format!("({r}.startsWith({p}) ? {r}.slice(({p}).length) : null)"), P_PRIMARY);
                }
                ("strip_suffix", 1) => {
                    let p = self.expr(&args[0].value);
                    return (format!("({r}.endsWith({p}) ? {r}.slice(0, {r}.length - ({p}).length) : null)"), P_PRIMARY);
                }
                ("chars", 0) => return (format!("Array.from({r_bare})"), P_POSTFIX),
                ("reversed", 0) => return (format!("Array.from({r_bare}).reverse().join('')"), P_POSTFIX),
                ("capitalize", 0) => {
                    return (format!("({r}.length === 0 ? '' : {r}.slice(0, 1).toUpperCase() + {r}.slice(1))"), P_PRIMARY);
                }
                ("lines", 0) => {
                    return (format!("({r}.length === 0 ? [] : {r}.replace(/\\r\\n/g, '\\n').replace(/\\n$/, '').split('\\n'))"), P_PRIMARY);
                }
                ("ord", 0) => {
                    return (format!("({r}.length === 0 ? null : ({r}.codePointAt(0) ?? null))"), P_PRIMARY);
                }
                ("to_int", 0) => {
                    return (format!("(/^[+-]?\\d+$/.test({r}.trim()) ? Number.parseInt({r}.trim(), 10) : null)"), P_PRIMARY);
                }
                ("to_float", 0) => {
                    return (format!("({r}.trim() !== '' && Number.isFinite(Number({r}.trim())) ? Number({r}.trim()) : null)"), P_PRIMARY);
                }
                ("split_once", 1) => {
                    let d = self.expr(&args[0].value);
                    return (format!("((__s, __d) => {{ const __i = __s.indexOf(__d); return __i < 0 ? null : [__s.slice(0, __i), __s.slice(__i + __d.length)] as [string, string]; }})({r_bare}, {d})"), P_POSTFIX);
                }
                ("rsplit_once", 1) => {
                    let d = self.expr(&args[0].value);
                    return (format!("((__s, __d) => {{ const __i = __s.lastIndexOf(__d); return __i < 0 ? null : [__s.slice(0, __i), __s.slice(__i + __d.length)] as [string, string]; }})({r_bare}, {d})"), P_POSTFIX);
                }
                ("find", 1) => {
                    let pat = self.expr(&args[0].value);
                    return (format!("((__m) => __m ? Array.from(__m, (x) => x ?? '') : null)({r}.match(new RegExp({pat})))"), P_POSTFIX);
                }
                ("find_all", 1) => {
                    let pat = self.expr(&args[0].value);
                    return (format!("((__ms) => __ms.length ? __ms : null)(Array.from({r}.matchAll(new RegExp({pat}, 'g')), (__m) => Array.from(__m, (x) => x ?? '')))"), P_POSTFIX);
                }
                ("index_of", 1) => return (format!("{r}.indexOf({})", self.expr(&args[0].value)), P_POSTFIX),
                ("index_of", 2) => return (format!("{r}.indexOf({}, {})", self.expr(&args[0].value), self.expr(&args[1].value)), P_POSTFIX),
                ("last_index_of", 1) => return (format!("{r}.lastIndexOf({})", self.expr(&args[0].value)), P_POSTFIX),
                ("last_index_of", 2) => return (format!("{r}.lastIndexOf({}, {})", self.expr(&args[0].value), self.expr(&args[1].value)), P_POSTFIX),
                ("char_code_at", 1) => return (format!("{r}.charCodeAt({})", self.expr(&args[0].value)), P_POSTFIX),
                ("code_point_at", 1) => return (format!("({r}.codePointAt({}) ?? 0)", self.expr(&args[0].value)), P_PRIMARY),
                ("locale_compare", 1) => return (format!("{r}.localeCompare({})", self.expr(&args[0].value)), P_POSTFIX),
                ("trim_start", 0) => return (format!("{r}.trimStart()"), P_POSTFIX),
                ("trim_end", 0) => return (format!("{r}.trimEnd()"), P_POSTFIX),
                ("utf16_len", 0) => return (format!("{r}.length"), P_POSTFIX),
                ("pad_start", 1) => return (format!("{r}.padStart({})", self.expr(&args[0].value)), P_POSTFIX),
                ("pad_start", 2) => return (format!("{r}.padStart({}, {})", self.expr(&args[0].value), self.expr(&args[1].value)), P_POSTFIX),
                ("pad_end", 1) => return (format!("{r}.padEnd({})", self.expr(&args[0].value)), P_POSTFIX),
                ("pad_end", 2) => return (format!("{r}.padEnd({}, {})", self.expr(&args[0].value), self.expr(&args[1].value)), P_POSTFIX),
                ("starts_with", 2) => return (format!("{r}.startsWith({}, {})", self.expr(&args[0].value), self.expr(&args[1].value)), P_POSTFIX),
                ("ends_with", 2) => return (format!("{r}.endsWith({}, {})", self.expr(&args[0].value), self.expr(&args[1].value)), P_POSTFIX),
                ("split", 2) => return (format!("{r}.split({}, {})", self.expr(&args[0].value), self.expr(&args[1].value)), P_POSTFIX),
                ("normalize", 0) => return (format!("{r}.normalize()"), P_POSTFIX),
                ("normalize", 1) => return (format!("{r}.normalize({})", self.expr(&args[0].value)), P_POSTFIX),
                ("replace_once", 2) => return (format!("{r}.replace({}, {})", self.expr(&args[0].value), self.expr(&args[1].value)), P_POSTFIX),
                ("replace", 2) if self.prove(&args[0].value) == Ty::Regex => {
                    return (format!("{r}.replace({}, {})", self.expr(&args[0].value), self.expr(&args[1].value)), P_POSTFIX);
                }
                ("char_at", 1) => return (format!("{r}.charAt({})", self.expr(&args[0].value)), P_POSTFIX),
                ("match_all", 1) => {
                    let pat = self.expr(&args[0].value);
                    return (format!("Array.from({r}.matchAll({pat}), (__m) => Array.from(__m, (x) => x ?? ''))"), P_POSTFIX);
                }
                _ => {}
            }
        }

        if (is_list || is_str) && m == "is_empty" && args.is_empty() {
            let r = self.wrap(recv, P_POSTFIX);
            return (format!("({r}.length === 0)"), P_PRIMARY);
        }
        if is_list {
            let r = self.wrap(recv, P_POSTFIX);
            let elem = match &recv_ty {
                Ty::List(inner) => Some((**inner).clone()),
                _ => None,
            };
            match (m, args.len()) {
                ("get", 1) => {
                    let idx = self.expr(&args[0].value);
                    return (format!("({r}[{idx}] ?? null)"), P_PRIMARY);
                }
                // r[impl lina.array.prefix]
                ("integrate" | "sum_before", 0) if elem == Some(Ty::Int) => {
                    let first = if m == "sum_before" { "0" } else { "" };
                    return (format!("((xs: number[]) => {{ const result: number[] = [{first}]; let n = 0; for (const x of xs) {{ n += x; result.push(n); }} return result; }})({r})"), P_POSTFIX);
                }
                ("slice", 3) => {
                    let [a,b,d] = [0,1,2].map(|i| self.expr_arg(&args[i].value));
                    return (format!("(<T,>(xs: T[], a: number, b: number, step: number) => {{ if (step < 1) throw new RangeError(); const l = xs.length; const start = Math.max(0,a); const end = Math.min(b,l); const out: T[] = []; for (let i=start; i<end; i+=step) out.push(xs[i]); return out; }})({r}, {a}, {b}, {d})"), P_POSTFIX);
                }
                // r[impl lina.array.search]
                ("unique", 0) => return (format!("Array.from(new Set({r}))"), P_POSTFIX),
                ("key", 0) => return (format!("(<T,>(xs: T[]) => {{ const ids = new Map<T, number>(); return xs.map(x => {{ if (!ids.has(x)) ids.set(x, ids.size); return ids.get(x)!; }}); }})({r})"), P_POSTFIX),
                ("membership", 1) | ("index_of", 1) if matches!(self.prove(&args[0].value), Ty::List(_)) => {
                    let probes = self.expr_arg(&args[0].value);
                    let lookup = if m == "membership" { "idx.has(x)" } else { "idx.get(x) ?? xs.length" };
                    return (format!("(<T,>(xs: T[], ys: T[]) => {{ const idx = new Map<T, number>(); xs.forEach((x,i) => {{ if (!idx.has(x)) idx.set(x,i); }}); return ys.map(x => {lookup}); }})({r}, {probes})"), P_POSTFIX);
                }
                ("searchsorted", 1) => {
                    let probe = self.expr_arg(&args[0].value);
                    return (format!("(<T,>(xs: T[], x: T) => {{ let l = 0, h = xs.length; while (l < h) {{ const i = l + Math.floor((h-l)/2); if (xs[i] < x) l = i+1; else h = i; }} return l; }})({r}, {probe})"), P_POSTFIX);
                }
                // r[impl lina.array.segments]
                ("segmented_scan" | "segmented_reduce", 2) => {
                    let flags = self.expr_arg(&args[0].value);
                    let f = self.expr_arg(&args[1].value);
                    let emit = if m == "segmented_reduce" { "if (i+1 === xs.length || heads[i+1]) " } else { "" };
                    return (format!("(<T,>(xs: T[], heads: boolean[], f: (a:T,b:T)=>T) => {{ if (heads.length !== xs.length) throw new RangeError(); const out: T[] = []; let acc = xs[0]; for (let i=0; i<xs.length; ++i) {{ acc = i===0 || heads[i] ? xs[i] : f(acc,xs[i]); {emit}out.push(acc); }} return out; }})({r}, {flags}, {f})"), P_POSTFIX);
                }
                ("where", 0) if elem == Some(Ty::Bool) => return (format!("{r}.flatMap((b, i) => b ? [i] : [])"), P_POSTFIX),
                ("replicate", 1) => {
                    let counts = self.expr_arg(&args[0].value);
                    return (format!("(<T,>(x: T[], c: number[]) => {{ if (x.length !== c.length) throw new RangeError(); return x.flatMap((v,i) => Array<T>(c[i]).fill(v)); }})({r}, {counts})"), P_POSTFIX);
                }
                ("pop", 0) => return (format!("({r}.pop() ?? null)"), P_PRIMARY),
                ("shift", 0) => return (format!("({r}.shift() ?? null)"), P_PRIMARY),
                ("unshift", 1) => return (format!("{r}.unshift({})", self.expr(&args[0].value)), P_POSTFIX),
                ("index_of", 1) => return (format!("{r}.indexOf({})", self.expr(&args[0].value)), P_POSTFIX),
                ("sort_by", 1) => return (format!("{r}.slice().sort({})", self.expr(&args[0].value)), P_POSTFIX),
                ("sort_in_place", 1) => return (format!("{r}.sort({})", self.expr(&args[0].value)), P_POSTFIX),
                ("splice", _) => {
                    let a_ts: Vec<String> = args.iter().map(|a| self.expr(&a.value)).collect();
                    return (format!("{r}.splice({})", a_ts.join(", ")), P_POSTFIX);
                }
                ("extend", 1) => {
                    let ys = self.expr(&args[0].value);
                    return (format!("{r}.push(...{ys})"), P_POSTFIX);
                }
                ("reversed", 0) => return (format!("{r}.slice().reverse()"), P_POSTFIX),
                ("reverse", 0) => return (format!("{r}.reverse()"), P_POSTFIX),
                ("sorted", 0) => {
                    let cmp = if elem.as_ref().is_some_and(Ty::is_number) {
                        "(a, b) => a - b"
                    } else {
                        ""
                    };
                    return (format!("{r}.slice().sort({cmp})"), P_POSTFIX);
                }
                ("enumerate", 0) => {
                    return (format!("{r}.map((__v, __i) => [__i, __v] as [number, typeof __v])"), P_POSTFIX);
                }
                ("entries", 0) => return (format!("{r}.entries()"), P_POSTFIX),
                ("sum", 0) => return (format!("{r}.reduce((a, b) => a + b, 0)"), P_POSTFIX),
                ("min", 0) => return (format!("({r}.length === 0 ? null : Math.min(...{r}))"), P_PRIMARY),
                ("max", 0) => return (format!("({r}.length === 0 ? null : Math.max(...{r}))"), P_PRIMARY),
                ("find", 1) => {
                    let f = match args[0].value.kind() {
                        ExprKind::Closure(c) => self.closure(c, elem),
                        _ => self.expr(&args[0].value),
                    };
                    return (format!("({r}.find({f}) ?? null)"), P_PRIMARY);
                }
                ("find_index", 1) => {
                    let f = match args[0].value.kind() {
                        ExprKind::Closure(c) => self.closure(c, elem),
                        _ => self.expr(&args[0].value),
                    };
                    return (format!("{r}.findIndex({f})"), P_POSTFIX);
                }
                ("for_each", 1) => {
                    let f = match args[0].value.kind() {
                        ExprKind::Closure(c) => self.closure(c, elem),
                        _ => self.expr(&args[0].value),
                    };
                    return (format!("{r}.forEach({f})"), P_POSTFIX);
                }
                ("at", 1) => return (format!("({r}.at({}) ?? null)", self.expr(&args[0].value)), P_PRIMARY),
                ("fill", 1) => return (format!("{r}.fill({})", self.expr(&args[0].value)), P_POSTFIX),
                ("fill", 2) => return (format!("{r}.fill({}, {})", self.expr(&args[0].value), self.expr(&args[1].value)), P_POSTFIX),
                ("fill", 3) => return (format!("{r}.fill({}, {}, {})", self.expr(&args[0].value), self.expr(&args[1].value), self.expr(&args[2].value)), P_POSTFIX),
                ("push", n) if n >= 2 => {
                    let a_ts: Vec<String> = args.iter().map(|a| self.expr_arg(&a.value)).collect();
                    return (format!("{r}.push({})", a_ts.join(", ")), P_POSTFIX);
                }
                ("unshift", n) if n >= 1 => {
                    let a_ts: Vec<String> = args.iter().map(|a| self.expr_arg(&a.value)).collect();
                    return (format!("{r}.unshift({})", a_ts.join(", ")), P_POSTFIX);
                }
                ("concat", n) if n != 1 => {
                    let a_ts: Vec<String> = args.iter().map(|a| self.expr_arg(&a.value)).collect();
                    return (format!("{r}.concat({})", a_ts.join(", ")), P_POSTFIX);
                }
                ("fold", 2) => {
                    let init = self.expr(&args[0].value);
                    let f = self.expr(&args[1].value);
                    return (format!("{r}.reduce({f}, {init})"), P_POSTFIX);
                }
                ("reduce", 1) => {
                    let f = match args[0].value.kind() {
                        ExprKind::Closure(c) => self.closure(c, None),
                        _ => self.expr(&args[0].value),
                    };
                    return (format!("{r}.reduce({f})"), P_POSTFIX);
                }
                ("reduce", 2) => {
                    let f = match args[0].value.kind() {
                        ExprKind::Closure(c) => self.closure(c, None),
                        _ => self.expr(&args[0].value),
                    };
                    let init = self.expr(&args[1].value);
                    return (format!("{r}.reduce({f}, {init})"), P_POSTFIX);
                }
                ("includes", 1) => return (format!("{r}.includes({})", self.expr(&args[0].value)), P_POSTFIX),
                ("every", 1) => {
                    let f = match args[0].value.kind() {
                        ExprKind::Closure(c) => self.closure(c, elem),
                        _ => self.expr(&args[0].value),
                    };
                    return (format!("{r}.every({f})"), P_POSTFIX);
                }
                ("some", 1) => {
                    let f = match args[0].value.kind() {
                        ExprKind::Closure(c) => self.closure(c, elem),
                        _ => self.expr(&args[0].value),
                    };
                    return (format!("{r}.some({f})"), P_POSTFIX);
                }
                ("forEach", 1) => {
                    let f = match args[0].value.kind() {
                        ExprKind::Closure(c) => self.closure(c, elem),
                        _ => self.expr(&args[0].value),
                    };
                    return (format!("{r}.forEach({f})"), P_POSTFIX);
                }
                _ => {}
            }
        }
        if (is_list || is_str) && m == "slice_from" {
            if args.len() != 1 {
                return (self.refuse(at, "method `slice_from`", "expects 1 start argument"), P_POSTFIX);
            }
            let r = self.wrap(recv, P_POSTFIX);
            let a = self.expr(&args[0].value);
            return (format!("{r}.slice(Math.max(0, {a}))"), P_POSTFIX);
        }
        if (is_list || is_str) && m == "slice" {
            if args.len() > 2 {
                return (self.refuse(at, "method `slice`", "expects 0, 1 or 2 arguments"), P_POSTFIX);
            }
            let r = self.wrap(recv, P_POSTFIX);
            let a_ts: Vec<String> = args.iter().map(|a| self.expr(&a.value)).collect();
            return (format!("{r}.slice({})", a_ts.join(", ")), P_POSTFIX);
        }

        let (ts, arity, proven, why) = match m {
            "len" => ("length", 0, is_list, "the receiver is not proven to be a list; a string's length counts differently in the two languages"),
            "map" => ("map", 1, is_list, "the receiver is not proven to be a list"),
            "flat_map" => ("flatMap", 1, is_list, "the receiver is not proven to be a list"),
            "filter" => ("filter", 1, is_list, "the receiver is not proven to be a list"),
            "any" => ("some", 1, is_list, "the receiver is not proven to be a list"),
            "all" => ("every", 1, is_list, "the receiver is not proven to be a list"),
            "join" => ("join", 1, is_list, "the receiver is not proven to be a list"),
            "push" => ("push", 1, is_list, "the receiver is not proven to be a list"),
            "concat" => ("concat", 1, is_list, "the receiver is not proven to be a list"),
            "flatten" => ("flat", 0, matches!(&recv_ty, Ty::List(inner) if matches!(**inner, Ty::List(_))), "the receiver is not proven to be a list of lists"),
            "starts_with" => ("startsWith", 1, is_str, "the receiver is not proven to be a str"),
            "ends_with" => ("endsWith", 1, is_str, "the receiver is not proven to be a str"),
            "trim" => ("trim", 0, is_str, "the receiver is not proven to be a str"),
            "to_upper" => ("toUpperCase", 0, is_str, "the receiver is not proven to be a str"),
            "to_lower" => ("toLowerCase", 0, is_str, "the receiver is not proven to be a str"),
            "split" => ("split", 1, is_str, "the receiver is not proven to be a str"),
            "replace" => ("replaceAll", 2, is_str, "the receiver is not proven to be a str"),
            "search" => ("search", 1, is_str, "the receiver is not proven to be a str"),
            "repeat" => ("repeat", 1, is_str, "the receiver is not proven to be a str"),
            "contains" => {
                let scalar = args.first().is_some_and(|a| {
                    let aty = self.prove(&a.value).unwrap_nullish();
                    aty.is_scalar(self.decls) || matches!(aty, Ty::Any | Ty::Unknown)
                });
                let why = "the receiver must be proven a str or a list, and the argument a scalar: `includes` compares objects by identity";
                ("includes", 1, (is_list || is_str) && scalar, why)
            }
            other => return (self.refuse(at, format!("method `{other}`"), "it is not in the method table"), P_POSTFIX),
        };
        if !proven {
            return (self.refuse(at, format!("method `{m}`"), why), P_POSTFIX);
        }
        if args.len() != arity {
            return (self.refuse(at, format!("method `{m}`"), "the table gives it another number of arguments"), P_POSTFIX);
        }
        let recv_ts = self.wrap(recv, P_POSTFIX);
        if m == "len" {
            return (format!("{recv_ts}.length"), P_POSTFIX);
        }
        let element = match recv_ty {
            Ty::List(inner) => Some(*inner),
            _ => None,
        };
        let args: Vec<String> = args
            .iter()
            .map(|a| match a.value.kind() {
                ExprKind::Closure(c) => self.closure(c, element.clone()),
                _ => self.expr(&a.value),
            })
            .collect();
        (format!("{recv_ts}.{ts}({})", args.join(", ")), P_POSTFIX)
    }

    /// The variants of a data-free enum this file knows, unless it defines
    /// its own `fn` named `method` (`E::parse`, `e.name()` stay the user's).
    /// The declared name a path expression spells: `S` for `S`, and
    /// `k::Op` for `k::Op` when `k` is a `use "kit" as k;` alias.
    pub fn path_name(&self, e: &Expr) -> Option<String> {
        self.decls.path_name(e)
    }

    fn unit_variants(&self, en: &str, method: &str) -> Option<Vec<String>> {
        if self.decls.impl_method(en, method).is_some() {
            return None;
        }
        let e = self.decls.enums.get(en)?;
        let mut out = Vec::new();
        for (name, member) in &e.members {
            let empty = match member {
                Member::Struct(fs) => fs.is_empty(),
                Member::Tuple(ps) => ps.is_empty(),
            };
            if !empty {
                return None;
            }
            out.push(name.lexeme.clone());
        }
        (!out.is_empty()).then_some(out)
    }

    /// `E::parse(s)`: the variant whose text is `s`, else `null`. A
    /// string-union enum's text is its value (`@ts(string_union, style)`);
    /// a tagged enum's is the variant's name as written, as in the VM.
    fn enum_parse(&mut self, en: &str, arg: &Expr) -> Option<String> {
        let variants = self.unit_variants(en, "parse")?;
        self.note_type_use(en);
        let s = self.expr_arg(arg);
        if let Some(style) = self.decls.string_enums.get(en).copied() {
            let lits: Vec<String> = variants.iter().map(|v| names::quote(&names::format_variant(v, style))).collect();
            let t = crate::ty::ts_path(en, false);
            return Some(format!("((s: string): {t} | null => ([{}] as string[]).includes(s) ? (s as {t}) : null)({s})", lits.join(", ")));
        }
        let tf = self.decls.enum_tag_field(en).to_string();
        let cases: Vec<String> = variants
            .iter()
            .map(|v| format!("case {}: return {{ {tf}: {} }};", names::quote(v), names::quote(&self.decls.enum_tag_value(en, v))))
            .collect();
        let t = crate::ty::ts_path(en, false);
        Some(format!("((s: string): {t} | null => {{ switch (s) {{ {} default: return null; }} }})({s})", cases.join(" ")))
    }

    /// `e.name()`: the variant's text, the one `E::parse` reads back.
    fn enum_name(&mut self, en: &str, recv: &Expr) -> Option<(String, u8)> {
        let variants = self.unit_variants(en, "name")?;
        if self.decls.string_enums.contains_key(en) {
            return Some(self.ex(recv));
        }
        let tf = self.decls.enum_tag_field(en).to_string();
        let r = self.wrap(recv, P_POSTFIX);
        if variants.iter().all(|v| self.decls.enum_tag_value(en, v) == *v) {
            return Some((format!("{r}.{tf}"), P_POSTFIX));
        }
        let cases: Vec<String> = variants
            .iter()
            .map(|v| format!("case {}: return {};", names::quote(&self.decls.enum_tag_value(en, v)), names::quote(v)))
            .collect();
        Some((format!("((t: string): string => {{ switch (t) {{ {} default: return t; }} }})({r}.{tf})", cases.join(" ")), P_POSTFIX))
    }

    // r[impl lina.eject.dot-member]
    // A raw hyphen would turn a postfix expression into subtraction in JS.
    // Calls, writes and optional field defaults can bypass access().
    fn invalid_dot_member(&mut self, right: &Expr) -> Option<String> {
        let field = right.as_ident()?;
        let name = &field.lexeme;
        if names::is_ident(name) {
            return None;
        }
        let why = if name.contains('-') {
            format!(
                "Lina reads an unspaced `-` in `a.x-b` as part of a kebab-case member. \
                 Add spaces around `-` for subtraction (`a.x - b`). For a key, use `a[\"{name}\"]` \
                 or `js_get(a, \"{name}\")` for a Map."
            )
        } else {
            format!("use a JavaScript identifier or index the object with `a[\"{name}\"]`")
        };
        Some(self.refuse(field.span().start(), format!("dot member `{name}`"), &why))
    }

    fn access(&mut self, access: &Access, at: usize) -> (String, u8) {
        if let Access::Dot { right, .. } = access
            && let Some(error) = self.invalid_dot_member(right)
        {
            return (error, P_POSTFIX);
        }
        match access {
            Access::Dot { left, right, kind: AccessKind::Direct } => {
                let unwrapped_left = self.prove(left).unwrap_nullish();
                if let ExprKind::Literal(Literal::Int(idx)) = right.kind() {
                    if matches!(unwrapped_left, Ty::Tuple(_) | Ty::Any | Ty::Unknown) {
                        return (format!("{}[{idx}]", self.wrap(left, P_POSTFIX)), P_POSTFIX);
                    }
                    return (self.refuse(at, "numbered field", "only tuples support `.0`, `.1` indexing"), P_POSTFIX);
                }
                let Some(field) = right.as_ident() else {
                    return (self.refuse(at, "numbered field", "only tuples support `.0`, `.1` indexing"), P_POSTFIX);
                };
                match unwrapped_left {
                    Ty::Struct(ref s)
                        if self.decls.extern_structs.contains(s)
                            || self.decls.class_extends.contains_key(s)
                            || self.decls.raw_types.contains_key(s)
                            || self.decls.impl_method(s, &field.lexeme).is_some() =>
                    {
                        (format!("{}.{}", self.wrap(left, P_POSTFIX), field.lexeme), P_POSTFIX)
                    }
                    Ty::Struct(s)
                        if self.decls.field(&s, &field.lexeme).is_none()
                            && !self.decls.renamed_fields.get(&s).is_some_and(|m| m.values().any(|v| v == &field.lexeme)) =>
                    {
                        (self.refuse(field.span().start(), format!("field `{}`", field.lexeme), &format!("struct `{s}` does not declare it")), P_POSTFIX)
                    }
                    Ty::Struct(ref s) => {
                        let ts_f = self
                            .decls
                            .renamed_fields
                            .get(s)
                            .and_then(|m| m.get(&field.lexeme))
                            .map(String::as_str)
                            .unwrap_or(&field.lexeme);
                        (format!("{}.{ts_f}", self.wrap(left, P_POSTFIX)), P_POSTFIX)
                    }
                    Ty::Bytes | Ty::TypedArray(_) if matches!(field.lexeme.as_str(), "byteLength" | "byteOffset" | "buffer" | "length") => {
                        (format!("{}.{}", self.wrap(left, P_POSTFIX), field.lexeme), P_POSTFIX)
                    }
                    Ty::Regex if matches!(field.lexeme.as_str(), "lastIndex" | "source" | "flags") => {
                        (format!("{}.{}", self.wrap(left, P_POSTFIX), field.lexeme), P_POSTFIX)
                    }
                    Ty::List(_) if matches!(field.lexeme.as_str(), "length" | "index" | "input" | "groups") => {
                        (format!("{}.{}", self.wrap(left, P_POSTFIX), field.lexeme), P_POSTFIX)
                    }
                    Ty::Map(..) | Ty::Set(_) if field.lexeme == "size" => {
                        (format!("{}.size", self.wrap(left, P_POSTFIX)), P_POSTFIX)
                    }
                    Ty::Dict(_) | Ty::Union(_) | Ty::Any | Ty::Json | Ty::Unknown => (format!("{}.{}", self.wrap(left, P_POSTFIX), field.lexeme), P_POSTFIX),
                    _ => (self.refuse(field.span().start(), format!("field `{}`", field.lexeme), "the value is not a struct"), P_POSTFIX),
                }
            }
            Access::Square { left, key, kind: AccessKind::Direct } => match self.prove(left) {
                Ty::Dict(_) => (format!("({} ?? null)", self.dict_get(left, key)), P_PRIMARY),
                Ty::Any => (format!("{}[{}]", self.wrap(left, P_POSTFIX), self.expr(key)), P_POSTFIX),
                Ty::List(_) if matches!((left.kind(), key.kind()),
                    (ExprKind::Literal(Literal::Array(items)), ExprKind::Literal(Literal::Int(i)))
                        if *i >= 0 && (*i as usize) < items.len()) => {
                    (format!("{}[{}]", self.wrap(left, P_POSTFIX), self.expr(key)), P_POSTFIX)
                }
                Ty::List(_) | Ty::TypedArray(_) | Ty::Bytes if self.range_reads.contains(&key.id().index()) => {
                    (format!("{}[{}]", self.wrap(left, P_POSTFIX), self.expr(key)), P_POSTFIX)
                }
                // r[impl lina.array.indices]
                t @ (Ty::List(_) | Ty::TypedArray(_) | Ty::Bytes) => {
                    let xs = self.expr_arg(left);
                    let k = self.expr_arg(key);
                    let ty = t.ts().unwrap_or_else(|| "any[]".into());
                    if let ExprKind::Access(Access::Square { key: i, .. }) = key.kind()
                        && self.dependent == Some(i.id().index())
                    {
                        return (format!("{xs}[$index]"), P_POSTFIX);
                    }
                    match self.prove(key) {
                        Ty::Int if matches!(&t, Ty::TypedArray(_) | Ty::Bytes)
                            || matches!(&t, Ty::List(v) if matches!(**v, Ty::Int | Ty::Float | Ty::Bool | Ty::Str)) => {
                            // No valid lane here is null or undefined. The common
                            // path is one native load, with a cold bounds trap.
                            (format!("(({xs})[{k}] ?? (() => {{ throw new RangeError(); }})())"), P_PRIMARY)
                        }
                        Ty::Int => (format!("((x: {ty}, i: number) => {{ if (!Number.isInteger(i) || i < 0 || i >= x.length) throw new RangeError(); return x[i]; }})({xs}, {k})"), P_POSTFIX),
                        Ty::List(inner) if *inner == Ty::Bool => (format!("((x: {ty}, k: boolean[]) => {{ if (x.length !== k.length) throw new RangeError(); return x.filter((_, i) => k[i]); }})({xs}, {k})"), P_POSTFIX),
                        Ty::List(_) | Ty::Bytes | Ty::TypedArray(_) => {
                            let alloc = match t {
                                Ty::TypedArray(name) => format!("new {name}(k.length)"),
                                Ty::Bytes => "new Uint8Array(k.length)".into(),
                                _ => "new Array<typeof x[number]>(k.length)".into(),
                            };
                            (format!("((x: {ty}, k: ArrayLike<number>) => {{ const y = {alloc}; for (let j = 0; j < k.length; j++) {{ const i = k[j]; if (!Number.isInteger(i) || i < 0 || i >= x.length) throw new RangeError(); y[j] = x[i]; }} return y; }})({xs}, {k})"), P_POSTFIX)
                        }
                        _ => (self.refuse(at, "list index", "use an integer, indices or a mask"), P_POSTFIX),
                    }
                }
                _ => (self.refuse(at, "index", "the declared types do not prove whether this is a list or a dict"), P_POSTFIX),
            },
            Access::DoubleColon { left, right } => {
                // `k::NAME`, a kit const or fn value (r[impl lina.use.page.as])
                let kit_item = left
                    .as_ident()
                    .filter(|k| self.decls.namespaces.contains_key(&k.lexeme))
                    .map(|k| format!("{}::{}", k.lexeme, right.lexeme))
                    .filter(|q| self.decls.consts.contains_key(q) || self.decls.fns.contains_key(q));
                if let Some(q) = kit_item {
                    self.note_value_use(&q);
                    return (crate::ty::ts_path(&q, true), P_POSTFIX);
                }
                let Some(enum_name) = self.path_name(left) else {
                    return (self.refuse(at, "`::` path", "it does not name a variant of an enum in this file"), P_PRIMARY);
                };
                let enum_ident = Ident::new(enum_name, left.location());
                match self.decls.member(&enum_ident.lexeme, &right.lexeme) {
                    Some(Member::Struct(fields)) if fields.is_empty() => {
                        if let Some(formatted) = self.decls.variant_str(&enum_ident.lexeme, &right.lexeme) {
                            (names::quote(&formatted), P_PRIMARY)
                        } else {
                            let tf = self.decls.enum_tag_field(&enum_ident.lexeme);
                            let tv = self.decls.enum_tag_value(&enum_ident.lexeme, &right.lexeme);
                            (format!("{{ {tf}: {} }}", names::quote(&tv)), P_PRIMARY)
                        }
                    }
                    Some(Member::Tuple(ps)) if ps.is_empty() => {
                        if let Some(formatted) = self.decls.variant_str(&enum_ident.lexeme, &right.lexeme) {
                            (names::quote(&formatted), P_PRIMARY)
                        } else {
                            let tf = self.decls.enum_tag_field(&enum_ident.lexeme);
                            let tv = self.decls.enum_tag_value(&enum_ident.lexeme, &right.lexeme);
                            (format!("{{ {tf}: {} }}", names::quote(&tv)), P_PRIMARY)
                        }
                    }
                    Some(_) => (self.refuse(at, "variant without its payload", "give the payload"), P_PRIMARY),
                    None => (self.refuse(at, "`::` path", "it does not name a variant of an enum in this file"), P_PRIMARY),
                }
            }
            Access::Dot { left, right, kind: AccessKind::Option } => {
                if matches!(self.prove(left), Ty::Opt(ref inner) if matches!(**inner, Ty::Int | Ty::Float | Ty::Bool)) {
                    return (self.refuse(at, "option chain `?.`", "a missing value is undefined in TypeScript and null in Nina; match on the option"), P_POSTFIX);
                }
                if let ExprKind::Literal(Literal::Int(idx)) = right.kind() {
                    return (format!("{}?.[{idx}]", self.wrap(left, P_POSTFIX)), P_POSTFIX);
                }
                let Some(field) = right.as_ident() else {
                    return (self.refuse(at, "option chain `?.`", "expected a field name after `?.`"), P_POSTFIX);
                };
                (format!("{}?.{}", self.wrap(left, P_POSTFIX), field.lexeme), P_POSTFIX)
            }
            Access::Square { left, key, kind: AccessKind::Option } => {
                (format!("{}?.[{}]", self.wrap(left, P_POSTFIX), self.expr(key)), P_POSTFIX)
            }
            Access::Dot { .. } | Access::Square { .. } => {
                (self.refuse(at, "option chain `?.`", "a missing value is undefined in TypeScript and null in Nina; match on the option"), P_POSTFIX)
            }
            Access::Identity { .. } => {
                if self.current_class.is_some() {
                    ("this".into(), P_PRIMARY)
                } else {
                    (self.refuse(at, "self", "methods require a `@ts(class)` or `@svelte(store)` struct"), P_PRIMARY)
                }
            }
        }
    }
}

// A single store back to the indexed numeric buffer cannot detach or
// resize it. Reject calls, extra statements and computed destinations.
fn stable_scatter<'a>(body: &'a Expr, key: &Expr, i: &Expr) -> Option<&'a Expr> {
    let ExprKind::Block(b) = body.kind() else { return None };
    if b.body.len() != 1 || b.yielded_expr.is_some() { return None }
    let StmtKind::Assignment(a) = b.body[0].kind() else { return None };
    let ExprKind::Access(Access::Square { left, key: idx, kind: AccessKind::Direct }) = a.left.kind() else { return None };
    if left.as_ident().is_none() || idx.as_ident()?.lexeme != i.as_ident()?.lexeme { return None }
    let mut e = &a.right;
    while let ExprKind::Evaluation(v) = e.kind() {
        if !matches!(v.right.kind(), ExprKind::Literal(Literal::Int(_) | Literal::Float(_))) { return None }
        e = &v.left;
    }
    matches!(e.kind(), ExprKind::Access(Access::Square { key: k, .. }) if k.id() == key.id()).then_some(left)
}

// A scalar fold cannot resize a source or change the loop limit.
fn stable_read<'a>(body: &'a Expr, index: &str, limit: &str) -> Option<(&'a Expr, &'a Expr)> {
    let ExprKind::Block(b) = body.kind() else { return None };
    if b.body.len() != 1 || b.yielded_expr.is_some() || limit == index { return None }
    let StmtKind::Assignment(a) = b.body[0].kind() else { return None };
    let dest = &a.left.as_ident()?.lexeme;
    let ExprKind::Access(Access::Square { left, key, kind: AccessKind::Direct }) = a.right.kind() else { return None };
    let xs = &left.as_ident()?.lexeme;
    (xs != dest && xs != index && dest != limit && dest != index && key.as_ident()?.lexeme == index)
        .then_some((left, key))
}

// Only lift a guard from the first unconditionally evaluated operand.
fn first_dependent(body: &Expr) -> Option<(&Expr, &Expr, &Expr, &Expr)> {
    let ExprKind::Block(b) = body.kind() else { return None };
    let mut e = match b.body.first().map(|s| s.kind()) {
        Some(StmtKind::Assignment(a)) if a.left.as_ident().is_some() || matches!(a.left.kind(),
            ExprKind::Access(Access::Square { left, key, .. }) if left.as_ident().is_some() && key.as_ident().is_some()) => &a.right,
        Some(StmtKind::Let(l)) => &l.right,
        Some(StmtKind::Expr(e)) => e,
        None => b.yielded_expr.as_ref()?,
        _ => return None,
    };
    if let ExprKind::Call(c) = e.kind() {
        if !matches!(c.left.kind(), ExprKind::Access(Access::Dot { left, right, kind: AccessKind::Direct })
            if left.as_ident().is_some() && right.as_ident()?.lexeme == "push") { return None }
        e = &c.arguments.first()?.value;
    }
    while let ExprKind::Evaluation(v) = e.kind() { e = &v.left; }
    let ExprKind::Access(Access::Square { left, key, kind: AccessKind::Direct }) = e.kind() else { return None };
    let ExprKind::Access(Access::Square { left: src, key: i, kind: AccessKind::Direct }) = key.kind() else { return None };
    left.as_ident()?;
    src.as_ident()?;
    i.as_ident()?;
    Some((left, key, src, i))
}

fn length_receiver(e: &Expr) -> Option<&str> {
    let (path, field) = match e.kind() {
        ExprKind::Call(c) if c.arguments.is_empty() => (&c.left, "len"),
        _ => (e, "length"),
    };
    let ExprKind::Access(Access::Dot { left, right, kind: AccessKind::Direct }) = path.kind() else { return None };
    (right.as_ident()?.lexeme == field).then_some(left.as_ident()?.lexeme.as_str())
}

// r[impl lina.array.range-read]
// The loop condition rechecks length each trip. Follow evaluation order
// up to the first possible effect, including calls through another alias.
// Never carry a fact into a closure, a new binding or a nested loop.
fn range_prefix(body: &Expr, xs: &str, index: &str, reads: &mut BTreeSet<u64>) {
    let ExprKind::Block(b) = body.kind() else { return };
    let mut visit = |e: &Expr| prefix_expr(e, xs, index, reads);
    for stmt in &b.body {
        match stmt.kind() {
            StmtKind::Expr(e) => if !visit(e) { return },
            StmtKind::Let(l) => { visit(&l.right); return }
            StmtKind::Assignment(a) => {
                if visit(&a.left) { visit(&a.right); }
                return
            }
            _ => return,
        }
    }
    if let Some(e) = &b.yielded_expr { visit(e); }
}

fn prefix_expr(e: &Expr, xs: &str, index: &str, reads: &mut BTreeSet<u64>) -> bool {
    match e.kind() {
        ExprKind::Ident(_) | ExprKind::Literal(Literal::Int(_)) => true,
        ExprKind::Evaluation(v) => prefix_expr(&v.left, xs, index, reads) && prefix_expr(&v.right, xs, index, reads),
        ExprKind::Grouping(g) => prefix_expr(&g.inner, xs, index, reads),
        ExprKind::Access(Access::Square { left, key, kind: AccessKind::Direct }) if left.as_ident().is_some() => {
            if left.as_ident().unwrap().lexeme == xs && key.as_ident().is_some_and(|i| i.lexeme == index) {
                reads.insert(key.id().index());
            }
            prefix_expr(key, xs, index, reads)
        }
        ExprKind::Call(c) => {
            if c.left.as_ident().is_some() || matches!(c.left.kind(),
                ExprKind::Access(Access::Dot { left, right, .. }) if left.as_ident().is_some() && right.as_ident().is_some_and(|i| i.lexeme == "push"))
            {
                for a in &c.arguments {
                    if !prefix_expr(&a.value, xs, index, reads) { break }
                }
            }
            false
        }
        _ => false,
    }
}

/// Whether a `for` body is the parser's comprehension desugar: a
/// `collect`, under any `if` guards and nested `for` clauses.
pub(crate) fn is_comprehension(body: &Expr) -> bool {
    match body.kind() {
        ExprKind::Collect(_) => true,
        ExprKind::If(i) if i.else_expr.is_none() => is_comprehension(&i.main_body),
        ExprKind::For(f) => is_comprehension(&f.body),
        _ => false,
    }
}

/// Whether `e` reads the bare name `name` (not a field `x.name`).
fn mentions_name(e: &Expr, name: &str) -> bool {
    struct Finder<'n> {
        name: &'n str,
        fields: BTreeSet<u64>,
        found: bool,
    }
    impl parse::Visitor for Finder<'_> {
        fn expr(&mut self, e: &Expr) {
            match e.kind() {
                ExprKind::Access(Access::Dot { right, .. }) => {
                    self.fields.insert(right.id().index());
                }
                ExprKind::Ident(i)
                    if i.lexeme == self.name && !self.fields.contains(&e.id().index()) =>
                {
                    self.found = true
                }
                _ => {}
            }
        }
    }
    let mut finder = Finder {
        name,
        fields: BTreeSet::new(),
        found: false,
    };
    parse::walk_expr(e, &mut finder);
    finder.found
}

/// Collect local variable names that are assigned to anywhere inside `e`.
pub(crate) fn collect_mutated(e: &Expr, out: &mut BTreeSet<String>) {
    match e.kind() {
        ExprKind::Block(b) => {
            for s in &b.body {
                collect_mutated_stmt(s, out);
            }
            if let Some(y) = &b.yielded_expr {
                collect_mutated(y, out);
            }
        }
        ExprKind::If(i) => {
            collect_mutated(&i.condition, out);
            collect_mutated(&i.main_body, out);
            if let Some(el) = &i.else_expr {
                collect_mutated(el, out);
            }
        }
        ExprKind::Match(m) => {
            collect_mutated(&m.identity, out);
            for c in &m.cases {
                collect_mutated(c.body(), out);
            }
        }
        ExprKind::For(f) => {
            collect_mutated(&f.iterator, out);
            collect_mutated(&f.body, out);
        }
        ExprKind::While(w) => {
            collect_mutated(&w.header, out);
            collect_mutated(&w.body, out);
        }
        ExprKind::Loop(l) => collect_mutated(&l.body, out),
        ExprKind::Return(r) => {
            if let Some(v) = &r.value {
                collect_mutated(v, out);
            }
        }
        ExprKind::Grouping(g) => collect_mutated(&g.inner, out),
        ExprKind::Absolve(a) => {
            collect_mutated(&a.left, out);
            collect_mutated(&a.handler, out);
        }
        ExprKind::Catch(c) => {
            collect_mutated(&c.body, out);
            collect_mutated(&c.handler, out);
        }
        ExprKind::Closure(c) => collect_mutated(&c.body, out),
        ExprKind::Call(c) => {
            if c.left.as_ident().is_some_and(|i| i.lexeme == "js_coalesce_assign") {
                if let Some(id) = c.arguments.first().and_then(|a| a.value.as_ident()) {
                    out.insert(id.lexeme.clone());
                }
            }
            collect_mutated(&c.left, out);
            for a in &c.arguments {
                collect_mutated(&a.value, out);
            }
        }
        ExprKind::Evaluation(ev) => {
            collect_mutated(&ev.left, out);
            collect_mutated(&ev.right, out);
        }
        ExprKind::Equality(eq) => {
            collect_mutated(&eq.left, out);
            collect_mutated(&eq.right, out);
        }
        ExprKind::Logical(l) => {
            collect_mutated(&l.left, out);
            collect_mutated(&l.right, out);
        }
        ExprKind::Coalescence(c) => {
            collect_mutated(&c.left, out);
            collect_mutated(&c.right, out);
        }
        ExprKind::Unary(u) => collect_mutated(&u.right, out),
        ExprKind::Literal(Literal::Array(xs) | Literal::Tuple(xs)) => {
            for x in xs {
                collect_mutated(x, out);
            }
        }
        ExprKind::Literal(Literal::Record(fs)) => {
            for (_, v) in fs {
                collect_mutated(v, out);
            }
        }
        ExprKind::Literal(Literal::Struct(s)) => {
            if let Some(b) = &s.base {
                collect_mutated(b, out);
            }
            for (_, v) in &s.fields {
                collect_mutated(v, out);
            }
        }
        ExprKind::Range(r) => {
            collect_mutated(&r.start, out);
            collect_mutated(&r.end, out);
        }
        ExprKind::Access(Access::Dot { left, .. }) => collect_mutated(left, out),
        ExprKind::Access(Access::Square { left, key, .. }) => {
            collect_mutated(left, out);
            collect_mutated(key, out);
        }
        ExprKind::Propagate(p) => collect_mutated(&p.expr, out),
        // A comprehension's value, a raise and an unwrap can hold a block
        // that reassigns its own `let`.
        ExprKind::Collect(c) => collect_mutated(&c.value, out),
        ExprKind::Raise(r) => collect_mutated(&r.value, out),
        ExprKind::Unwrap(u) => collect_mutated(&u.expr, out),
        ExprKind::In(i) => {
            collect_mutated(&i.left, out);
            collect_mutated(&i.right, out);
        }
        ExprKind::FString(f) => {
            for part in &f.parts {
                if let FStringPart::Expr(hole) = part {
                    collect_mutated(hole, out);
                }
            }
        }
        _ => {}
    }
}

fn is_builtin_js_class(name: &str) -> bool {
    matches!(
        name,
        "TextEncoder" | "TextDecoder" | "URL" | "URLSearchParams" | "Date" | "Promise" | "RegExp"
            | "Error" | "TypeError" | "RangeError" | "SyntaxError" | "URIError" | "DOMException"
            | "Blob" | "File" | "ArrayBuffer" | "SharedArrayBuffer" | "DataView"
            | "Uint8Array" | "Int8Array" | "Uint16Array" | "Int16Array" | "Uint32Array" | "Int32Array"
            | "Float32Array" | "Float64Array" | "Uint8ClampedArray" | "BigInt64Array" | "BigUint64Array"
            | "Map" | "Set" | "WeakMap" | "WeakSet" | "WeakRef" | "FinalizationRegistry"
            | "AbortController" | "EventTarget" | "ReadableStream" | "WritableStream" | "TransformStream"
            | "Response" | "Request" | "Headers" | "FormData" | "Worker" | "BroadcastChannel"
            | "MessageChannel" | "CustomEvent" | "Event" | "Proxy" | "CompressionStream"
            | "DecompressionStream" | "AudioContext" | "WebSocket" | "EventSource" | "FileReader"
    )
}

fn collect_mutated_stmt(s: &Stmt, out: &mut BTreeSet<String>) {
    match s.kind() {
        StmtKind::Assignment(a) => {
            if let Some(id) = a.left.as_ident() {
                out.insert(id.lexeme.clone());
            }
            collect_mutated(&a.right, out);
        }
        StmtKind::Let(l) => collect_mutated(&l.right, out),
        StmtKind::Expr(e) => collect_mutated(e, out),
        _ => {}
    }
}

fn branch(head: String, body: Vec<String>) -> Vec<String> {
    match body.as_slice() {
        [one] if !one.contains('\n') => vec![format!("{head} {one}")],
        _ => [vec![format!("{head} {{")], indent(body), vec!["}".into()]].concat(),
    }
}

pub fn indent(lines: Vec<String>) -> Vec<String> {
    lines.into_iter().map(|l| l.split('\n').map(|part| format!("    {part}")).collect::<Vec<_>>().join("\n")).collect()
}

fn braces(fields: Vec<String>) -> String {
    if fields.is_empty() { "{}".into() } else { format!("{{ {} }}", fields.join(", ")) }
}

fn field_name(field: &parse::StructField) -> Option<&str> {
    match &field.name {
        FieldKey::Ident(i) => Some(i.lexeme.as_str()),
        FieldKey::Int(_) => None,
    }
}

fn is_path(e: &Expr) -> bool {
    match e.kind() {
        ExprKind::Ident(_) => true,
        ExprKind::Grouping(g) => is_path(&g.inner),
        ExprKind::Access(Access::Dot { left, right, kind: AccessKind::Direct }) => right.as_ident().is_some() && is_path(left),
        ExprKind::Access(Access::Identity { .. }) => true,
        _ => false,
    }
}

pub fn kind_name(kind: &ExprKind) -> &'static str {
    match kind {
        ExprKind::Absolve(_) => "absolve",
        ExprKind::Catch(_) => "catch",
        ExprKind::Access(_) => "access",
        ExprKind::Atom(_) => "atom",
        ExprKind::Block(_) => "block",
        ExprKind::Break(_) => "break",
        ExprKind::Call(_) => "call",
        ExprKind::Closure(_) => "closure",
        ExprKind::Collect(_) => "collect",
        ExprKind::Continue(_) => "continue",
        ExprKind::Equality(_) => "comparison",
        ExprKind::Evaluation(_) => "arithmetic",
        ExprKind::For(_) => "for loop",
        ExprKind::FString(_) => "f-string",
        ExprKind::Grouping(_) => "parentheses",
        ExprKind::Ident(_) => "name",
        ExprKind::If(_) => "if",
        ExprKind::In(_) => "`in` test",
        ExprKind::Is(_) => "`is` test",
        ExprKind::Literal(_) => "literal",
        ExprKind::Logical(_) => "`and` / `or`",
        ExprKind::Loop(_) => "loop",
        ExprKind::Match(_) => "match",
        ExprKind::Coalescence(_) => "`??`",
        ExprKind::Propagate(_) => "`?` propagation",
        ExprKind::Raise(_) => "raise",
        ExprKind::Range(_) => "range",
        ExprKind::Return(_) => "return",
        ExprKind::Unary(_) => "unary operator",
        ExprKind::Unwrap(_) => "`!` unwrap",
        ExprKind::While(_) => "while loop",
        ExprKind::Poison(_) => "expression that did not parse",
    }
}

pub fn stmt_name(kind: &StmtKind) -> &'static str {
    match kind {
        StmtKind::Let(_) => "let",
        StmtKind::Module(_) => "module declaration",
        StmtKind::Assignment(_) => "assignment",
        StmtKind::Expr(_) => "expression statement",
        StmtKind::Item(_) => "item",
        StmtKind::Unit(_) => "unit declaration",
        StmtKind::Needs(_) => "needs declaration",
    }
}

fn collect_pat_names(pat: &Pat, out: &mut BTreeSet<String>) {
    match pat.kind() {
        PatKind::Ident(id) => {
            if id.lexeme != "_" {
                out.insert(id.lexeme.clone());
            }
        }
        PatKind::Tuple(ps) => {
            for p in ps {
                collect_pat_names(p, out);
            }
        }
        _ => {}
    }
}

pub(crate) fn expr_has_await(e: &Expr) -> bool {
    match e.kind() {
        ExprKind::Call(c) => {
            if c.left.as_ident().is_some_and(|i| matches!(i.lexeme.as_str(), "await_js" | "__await")) {
                return true;
            }
            expr_has_await(&c.left) || c.arguments.iter().any(|a| expr_has_await(&a.value))
        }
        ExprKind::Block(b) => {
            b.body.iter().any(stmt_has_await) || b.yielded_expr.as_ref().is_some_and(|y| expr_has_await(y))
        }
        ExprKind::If(i) => {
            expr_has_await(&i.condition)
                || expr_has_await(&i.main_body)
                || i.else_expr.as_ref().is_some_and(|el| expr_has_await(el))
        }
        ExprKind::Grouping(g) => expr_has_await(&g.inner),
        ExprKind::Unwrap(u) => expr_has_await(&u.expr),
        ExprKind::Unary(u) => expr_has_await(&u.right),
        ExprKind::Evaluation(ev) => expr_has_await(&ev.left) || expr_has_await(&ev.right),
        ExprKind::Logical(l) => expr_has_await(&l.left) || expr_has_await(&l.right),
        ExprKind::Coalescence(c) => expr_has_await(&c.left) || expr_has_await(&c.right),
        ExprKind::Equality(eq) => expr_has_await(&eq.left) || expr_has_await(&eq.right),
        ExprKind::Return(r) => r.value.as_ref().is_some_and(|v| expr_has_await(v)),
        ExprKind::For(f) => expr_has_await(&f.iterator) || expr_has_await(&f.body),
        ExprKind::While(w) => expr_has_await(&w.header) || expr_has_await(&w.body),
        ExprKind::Loop(l) => expr_has_await(&l.body),
        ExprKind::Absolve(a) => expr_has_await(&a.left) || expr_has_await(&a.handler),
        ExprKind::Catch(c) => expr_has_await(&c.body) || expr_has_await(&c.handler),
        // `(await x).ok`, `[await a, b]`, `{ v: await x }`: an await under
        // a member, an index or a literal still makes the block async.
        ExprKind::Access(access) => match access {
            Access::Identity { .. } => false,
            Access::Dot { left, right, .. } => expr_has_await(left) || expr_has_await(right),
            Access::DoubleColon { left, .. } => expr_has_await(left),
            Access::Square { left, key, .. } => expr_has_await(left) || expr_has_await(key),
        },
        ExprKind::Literal(literal) => match literal {
            Literal::Array(xs) | Literal::Tuple(xs) => xs.iter().any(expr_has_await),
            Literal::Record(fields) => fields.iter().any(|(_, v)| expr_has_await(v)),
            Literal::Struct(st) => st.fields.iter().any(|(_, v)| expr_has_await(v)) || st.base.as_ref().is_some_and(|b| expr_has_await(b)),
            _ => false,
        },
        ExprKind::FString(f) => f.parts.iter().any(|p| matches!(p, FStringPart::Expr(x) if expr_has_await(x))),
        ExprKind::Match(m) => {
            expr_has_await(&m.identity) || m.cases.iter().any(|c| c.guard().is_some_and(expr_has_await) || expr_has_await(c.body()))
        }
        ExprKind::Raise(r) => expr_has_await(&r.value),
        ExprKind::Range(r) => expr_has_await(&r.start) || expr_has_await(&r.end),
        ExprKind::Propagate(p) => expr_has_await(&p.expr),
        ExprKind::Closure(_) => false,
        _ => false,
    }
}

fn stmt_has_await(s: &Stmt) -> bool {
    match s.kind() {
        StmtKind::Let(l) => expr_has_await(&l.right),
        StmtKind::Assignment(a) => expr_has_await(&a.left) || expr_has_await(&a.right),
        StmtKind::Expr(e) => expr_has_await(e),
        _ => false,
    }
}

/// A format spec, parsed the way `lina-library`'s `std::fmt` parses it.
#[derive(Default)]
struct FmtSpec {
    fill: Option<char>,
    align: Option<char>,
    plus: bool,
    zero: bool,
    width: usize,
    group: bool,
    precision: Option<usize>,
    kind: Option<char>,
}

impl FmtSpec {
    fn parse(text: &str) -> Option<FmtSpec> {
        let cs: Vec<char> = text.chars().collect();
        let mut s = FmtSpec::default();
        let mut i = 0;
        let is_align = |c: char| matches!(c, '<' | '>' | '^');
        if cs.len() >= 2 && is_align(cs[1]) {
            (s.fill, s.align, i) = (Some(cs[0]), Some(cs[1]), 2);
        } else if cs.first().copied().is_some_and(is_align) {
            (s.align, i) = (Some(cs[0]), 1);
        }
        if cs.get(i) == Some(&'+') {
            (s.plus, i) = (true, i + 1);
        }
        if cs.get(i) == Some(&'0') {
            (s.zero, i) = (true, i + 1);
        }
        let digits = |i: &mut usize| -> Option<usize> {
            let start = *i;
            while cs.get(*i).is_some_and(char::is_ascii_digit) {
                *i += 1;
            }
            (*i > start).then(|| cs[start..*i].iter().collect::<String>().parse().ok()).flatten()
        };
        s.width = digits(&mut i).unwrap_or(0);
        if cs.get(i) == Some(&',') {
            (s.group, i) = (true, i + 1);
        }
        if cs.get(i) == Some(&'.') {
            i += 1;
            s.precision = Some(digits(&mut i)?);
        }
        if let Some(&c) = cs.get(i)
            && matches!(c, 'x' | 'X' | 'b' | 'o' | 'e' | 'f' | '%')
        {
            (s.kind, i) = (Some(c), i + 1);
        }
        (i == cs.len()).then_some(s)
    }
}

/// The pattern and flags of a `re"…"` literal: `re"/a+/gi"` is `("a+", "gi")`, `re"a+"` is
/// `("a+", "")`.
fn lit_re(e: &Expr) -> Option<(String, String)> {
    let ExprKind::Call(call) = e.kind() else { return None };
    let ExprKind::Ident(i) = call.left.kind() else { return None };
    if i.lexeme != "__lit_re" || call.arguments.len() != 1 {
        return None;
    }
    let ExprKind::Literal(Literal::String(raw)) = call.arguments[0].value.kind() else { return None };
    if let Some(rest) = raw.strip_prefix('/')
        && let Some(slash) = rest.rfind('/')
        && rest[slash + 1..].chars().all(|c| matches!(c, 'g' | 'i' | 'm' | 's' | 'u' | 'y' | 'd' | 'v'))
    {
        return Some((rest[..slash].to_string(), rest[slash + 1..].to_string()));
    }
    Some((raw.clone(), String::new()))
}
