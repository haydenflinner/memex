//! The page manifest: what a program declares and reaches, read from the
//! solved program instead of its text.
//!
//! A host used to answer "is this a game?", "does it drive the chrome?",
//! "which `live_*` fns does it define?" with regexes over the source. A
//! regex counts a word in a comment, a string or an included kit the same
//! as code. [`manifest`] solves the source once and answers from the
//! resolved names and the inferred effects:
//!
//! - `uses`: the bare modules the page's own text `use`s (a spliced kit's
//!   `use host;` is the kit's, not the page's);
//! - `modules`: `uses` plus every module whose items reachable code names;
//! - `natives`: every native fn reachable code calls, `module::name`;
//! - `entries`, `game_impl`, `yields`: how the game session drives it;
//! - `live`: the `live`/`live_*`/`show_*` fns, the live pass's draws;
//! - `marks`: every marked fn (`@test`, `@command`, …) with its doc;
//! - `fx`: the inferred effect set of the top level.
//!
//! "Reachable" starts at the top-level statements, the entry fns, the live
//! fns and the marked fns, and follows every name a body resolves to. A
//! type's methods are reachable once reachable code names the type.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use api::{ApiEntry, Library, NativeId};
use parse::{Ident, Item, ItemKind, StmtKind, Use, Visitor, walk_item, walk_stmt};
use shared::Fx;
use solve::{Resolutions, ResolvedDeclKind};

/// The entry fn names the game driver looks for, in the order it tries
/// them (`game.rs`, `entry_driver`).
pub const ENTRY_FNS: [&str; 4] = ["init", "tick", "update", "draw"];

/// The `host::` verbs that steer the app's chrome (narrate, navigate,
/// press keys, spotlight). A program that reaches one runs as a driver,
/// not as a canvas game. `host::set_card`/`set_const` edit page data and
/// stay off this list: a canvas game may write a widget's value back.
pub const CHROME_VERBS: [&str; 10] = [
    "host::say",
    "host::go",
    "host::press",
    "host::insert",
    "host::choices",
    "host::spot",
    "host::focus",
    "host::portal_screen",
    "host::portal_canvas",
    "host::unportal",
];

/// One marked fn: its name (`Type::m` for a method), the attribute names
/// in source order, and its `///` doc comment, joined with spaces.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Mark {
    pub name: String,
    pub marks: Vec<String>,
    pub doc: String,
    /// The region that defines it: `""` for the page's own text, else
    /// the kit's name from its `//# page: NAME` splice mark.
    pub region: String,
    /// Each mark's arguments as text, parallel to `marks`
    /// (`@on(click)` gives `[["click"]]`).
    pub args: Vec<Vec<String>>,
    /// The 1-based line of the marked item in the spliced source, so a
    /// host can put a handler's fault on the card that holds it.
    pub line: usize,
}

impl Mark {
    /// The message an `@on` handler answers: the mark's first argument
    /// (`@on(click)`), else the fn's own name. `None` when it has no
    /// `on` mark.
    pub fn message(&self) -> Option<&str> {
        let i = self.marks.iter().position(|m| m == "on")?;
        Some(self.args.get(i).and_then(|a| a.first()).map_or(self.name.as_str(), |s| s.as_str()))
    }
}

/// What [`manifest`] answers. Every list is sorted and has no repeats,
/// except `marks`, which keeps source order.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Manifest {
    pub widgets: Vec<Widget>,
    pub uses: Vec<String>,
    pub modules: Vec<String>,
    pub natives: Vec<String>,
    pub entries: Vec<String>,
    pub game_impl: bool,
    pub yields: bool,
    pub driver: bool,
    pub live: Vec<String>,
    /// The `live` fns the page's own text defines (not a spliced kit's):
    /// what the web draws as this page's output.
    pub own_live: Vec<String>,
    pub marks: Vec<Mark>,
    pub fx: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Widget {
    pub model: String,
    pub binding: Option<String>,
    pub kind: Option<String>,
    pub from_text: bool,
    pub canvas: bool,
    /// The model has `fn page_writes(self) -> ([(str, str)], Self)`: the
    /// adapter drains its pending vault writes after each update and
    /// records each one as a `page::vault` op.
    pub writes: bool,
    /// The model splits per-viewer local state from the shared model:
    /// it has `fn local(self) -> L` and `fn with_local(self, l: L) -> Self`
    /// (the `FaceLocal` host pact checks them). The adapter then keeps
    /// `L` in the viewer's local store and only the shared part in the
    /// card prop. A canvas widget never splits.
    // r[impl ui.face.local.optin]
    pub local: bool,
}

impl Manifest {
    /// Does the program use module `m`, by a `use` line or by name?
    pub fn uses_module(&self, m: &str) -> bool {
        self.modules.iter().any(|x| x == m)
    }
}

/// The live pass's draw fns: `live`, `live_*`, and the `show_*` fns whose
/// name is a plain identifier. One rule for every host
/// (`lib.rs` `live_page`, the web's live and bake passes).
pub fn is_live_name(n: &str) -> bool {
    n == "live"
        || n.starts_with("live_")
        || (n.starts_with("show_") && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
}

/// Does an inferred top-level effect set show the program yielding a
/// frame itself? An ungraded call makes the set a floor, every flag is
/// on, so it answers no and the driver's compile decides.
pub fn fx_yields(fx: Fx) -> bool {
    fx.contains(Fx::YIELD) && !fx.contains(Fx::UNAUDITED)
}

/// The marks the host reads: `@on` handlers and `@command` page
/// commands. Mimas accepts a mark only when some `fns!(mark)` in the
/// program reads it (`mimas.reflect.mark`), so every host compile
/// appends [`MARK_TAIL`], one fn whose body reads each host mark. It is
/// a fn, not a `let`: it never runs, and it adds no binding to the env.
pub const HOST_MARKS: [&str; 3] = ["on", "command", "kind"];

/// The source a host appends so its marks are legal. `fns!` sees the
/// declarations above it, and the tail sits below everything.
pub const MARK_TAIL: &str =
    "\nfn __host_marks() -> int { fns!(on).len() + fns!(command).len() + fns!(kind).len() }\n";

/// `source` with [`MARK_TAIL`] appended when it may carry a mark. The
/// `@` test only skips work for a source with no attribute at all; the
/// marks themselves come from the parsed items.
// r[impl page.manifest.marks]
pub fn with_host_marks(source: &str) -> std::borrow::Cow<'_, str> {
    if source.contains('@') && !source.ends_with(MARK_TAIL) {
        std::borrow::Cow::Owned(format!("{source}{MARK_TAIL}"))
    } else if !source.ends_with('\n') {
        // The editor strips the last newline. A final let uses it to end the statement.
        std::borrow::Cow::Owned(format!("{source}\n"))
    } else {
        std::borrow::Cow::Borrowed(source)
    }
}

thread_local! {
    /// The manifest's library, built once per thread: installing it is
    /// most of a solve's cost.
    static LIBRARY: RefCell<Option<Library<()>>> = const { RefCell::new(None) };
}

fn with_library<R>(f: impl FnOnce(&Library<()>) -> R) -> R {
    LIBRARY.with(|cell| {
        let mut slot = cell.borrow_mut();
        let lib = slot.get_or_insert_with(|| {
            lina::vm::Vm::new().install_library(crate::fx::install_eval_lib)
        });
        f(lib)
    })
}

/// Where a name was written: the top level, a fn, or a method.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum Site {
    Script,
    Fn(String),
}

#[derive(Default)]
struct Idents(Vec<parse::NodeId>);
impl Visitor for Idents {
    fn ident(&mut self, ident: &Ident) {
        self.0.push(ident.id);
    }
}

fn idents_of_item(item: &Item) -> Vec<parse::NodeId> {
    let mut v = Idents::default();
    walk_item(item, &mut v);
    v.0
}

/// The `///` lines right above byte `at` of `src`, joined with spaces.
fn doc_above(src: &str, at: usize) -> String {
    let head = &src[..at.min(src.len())];
    let mut lines: Vec<&str> = Vec::new();
    // skip the fn's own line start, then walk up over `#[…]` and `///`
    let mut rest = head.trim_end_matches([' ', '\t']);
    rest = rest.strip_suffix('\n').unwrap_or(rest);
    for line in rest.rsplit('\n') {
        let t = line.trim();
        if let Some(doc) = t.strip_prefix("///") {
            lines.push(doc.trim());
        } else if t.starts_with("#[") || t.starts_with("pub ") && t.ends_with(']') {
            continue;
        } else {
            break;
        }
    }
    lines.reverse();
    lines.join(" ")
}

pub(crate) fn use_module(u: &Use) -> Option<&str> {
    match u {
        Use::Singular(path, last) => Some(path.first().unwrap_or(last).lexeme.as_str()),
        Use::Multi(path, _) | Use::All(path) => path.first().map(|i| i.lexeme.as_str()),
        Use::Host(_) => None,
    }
}

/// The page manifest of `source` (a spliced source: kits sit under
/// `//# page:` marks, the page's own text under the unnamed mark). `Err`
/// carries the first solve error when the source does not compile.
pub fn manifest(source: &str) -> Result<Manifest, String> {
    with_library(|lib| manifest_with(source, lib))
}

fn manifest_with(source: &str, lib: &Library<()>) -> Result<Manifest, String> {
    let tailed = with_host_marks(source);
    let loaded = solve::load_files([("page", tailed.as_ref())], lib);
    if let Some(e) = loaded.errors.first() {
        return Err(format!("{e:?}"));
    }
    let Some(ast) = loaded.asts.iter().find(|a| a.name() == "page") else {
        return Err("nothing parsed".into());
    };
    let page_marks = ast.page_marks();
    let region_of = |at: usize| -> String {
        let k = page_marks.partition_point(|(s, _)| *s <= at);
        page_marks.get(k.wrapping_sub(1)).map(|(_, n)| n.to_string()).unwrap_or_default()
    };
    let own = |at: usize| region_of(at).is_empty();
    let natives: HashMap<NativeId, String> = lib
        .natives()
        .filter_map(|(id, e)| match e {
            ApiEntry::Function(f) if !f.module.is_empty() => {
                Some((id, format!("{}::{}", f.module.join("::"), f.name)))
            }
            _ => None,
        })
        .collect();

    // Pass 1: each top-level statement's names, by the site that wrote them.
    let mut uses = BTreeSet::new();
    let mut names: Vec<(Site, Vec<parse::NodeId>)> = Vec::new();
    let mut fns: BTreeSet<String> = BTreeSet::new();
    let mut own_fns: BTreeSet<String> = BTreeSet::new();
    let mut methods: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut marks = Vec::new();
    let mut game_impl = false;
    let mut mark_item = |name: &str, item: &Item, marks: &mut Vec<Mark>| {
        if !item.attrs().is_empty() {
            marks.push(Mark {
                name: name.to_string(),
                marks: item.attrs().iter().map(|a| a.name.lexeme.clone()).collect(),
                doc: doc_above(source, item_start(item)),
                region: region_of(item_start(item)),
                args: item.attrs().iter().map(|a| a.args.clone()).collect(),
                line: source[..item_start(item).min(source.len())].matches('\n').count() + 1,
            });
        }
    };
    for stmt in ast.own_stmts() {
        let StmtKind::Item(item) = stmt.kind() else {
            let mut v = Idents::default();
            walk_stmt(stmt, &mut v);
            names.push((Site::Script, v.0));
            continue;
        };
        match item.kind() {
            ItemKind::Function(f) if f.name.lexeme == "__host_marks" => {}
            ItemKind::Function(f) => {
                let n = f.name.lexeme.clone();
                mark_item(&n, item, &mut marks);
                if own(item_start(item)) {
                    own_fns.insert(n.clone());
                }
                fns.insert(n.clone());
                names.push((Site::Fn(n), idents_of_item(item)));
            }
            ItemKind::Impl(imp) => {
                let ty = imp.target.lexeme.clone();
                if imp.pact.as_ref().is_some_and(|p| p.lexeme == "Game") {
                    game_impl = true;
                }
                for m in &imp.items {
                    let Some(f) = m.as_function() else { continue };
                    let n = format!("{ty}::{}", f.name.lexeme);
                    mark_item(&n, m, &mut marks);
                    methods.entry(ty.clone()).or_default().push(n.clone());
                    names.push((Site::Fn(n), idents_of_item(m)));
                }
            }
            ItemKind::Use(u) => {
                if own(item_start(item)) {
                    if let Some(m) = use_module(u) {
                        uses.insert(m.to_string());
                    }
                }
            }
            _ => {
                let mut v = Idents::default();
                walk_item(item, &mut v);
                names.push((Site::Script, v.0));
            }
        }
    }

    // Pass 2: resolve every name to what it refers to.
    let res = Resolutions::from(loaded.solver);
    let mut widgets = Vec::new();
    let mut models = BTreeSet::new();
    let mut canvases = BTreeSet::new();
    for stmt in ast.own_stmts() {
        let StmtKind::Item(item) = stmt.kind() else { continue };
        let ItemKind::Impl(imp) = item.kind() else { continue };
        if imp.pact.as_ref().is_some_and(|p| p.lexeme == "ui::Face") {
            models.insert(imp.target.lexeme.clone());
        }
        if imp.pact.as_ref().is_some_and(|p| p.lexeme == "Draw") {
            canvases.insert(imp.target.lexeme.clone());
        }
    }
    if !models.is_empty() {
        for stmt in ast.own_stmts() {
            match stmt.kind() {
                StmtKind::Let(l) => {
                    let parse::components::PatKind::Ident(id) = l.left.kind() else { continue };
                    let Some(shared::Ty::Adt(a, _)) = res.node_ty(&l.right.id()) else { continue };
                    let model = res.adts[*a].name.clone();
                    if models.contains(&model) && own(id.location.span.start) {
                        let canvas = canvases.contains(&model);
                        let writes = methods.get(&model).is_some_and(|ms| ms.contains(&format!("{model}::page_writes")));
                        let local = !canvas && splits_local(&methods, &model);
                        widgets.push(Widget {
                            model,
                            binding: Some(id.lexeme.clone()),
                            kind: None,
                            from_text: false,
                            canvas,
                            writes,
                            local,
                        });
                    }
                }
                StmtKind::Item(item) => {
                    let Some(attr) = item.attrs().iter().find(|a| a.name.lexeme == "card") else { continue };
                    let model = match item.kind() {
                        ItemKind::Struct(s) => s.name.lexeme.clone(),
                        ItemKind::Impl(i) => i.target.lexeme.clone(),
                        _ => continue,
                    };
                    if models.contains(&model) {
                        let kind = attr.args.first().cloned().unwrap_or_else(|| model.to_lowercase());
                        let from_text = methods.get(&model).is_some_and(|ms| ms.contains(&format!("{model}::from_text")));
                        let writes = methods.get(&model).is_some_and(|ms| ms.contains(&format!("{model}::page_writes")));
                        let local = splits_local(&methods, &model);
                        widgets.push(Widget {
                            model,
                            binding: None,
                            kind: Some(kind),
                            from_text,
                            canvas: false,
                            writes,
                            local,
                        });
                    }
                }
                _ => {}
            }
        }
    }
    #[derive(Default)]
    struct Out {
        calls: BTreeSet<String>,
        natives: BTreeSet<String>,
        types: BTreeSet<String>,
    }
    let mut out: BTreeMap<Site, Out> = BTreeMap::new();
    for (site, ids) in &names {
        let o = out.entry(site.clone()).or_default();
        for id in ids {
            let Some(&d) = res.node_decs.get(id) else { continue };
            let dec = &res.decs[d];
            match &dec.kind {
                ResolvedDeclKind::Item { native: Some(nid), .. } => {
                    if let Some(n) = natives.get(nid) {
                        o.natives.insert(n.clone());
                    }
                }
                ResolvedDeclKind::Item { native: None, .. } => {
                    let key = match dec.owner {
                        Some(a) => format!("{}::{}", res.adts[a].name, dec.name),
                        None => dec.name.clone(),
                    };
                    o.calls.insert(key);
                }
                ResolvedDeclKind::Adt(a) => {
                    o.types.insert(res.adts[*a].name.clone());
                }
                ResolvedDeclKind::Variant { parent, .. } => {
                    o.types.insert(res.adts[*parent].name.clone());
                }
                _ => {}
            }
        }
    }

    // Reach from the roots: a fixpoint over calls and named types.
    let reach_from = |roots: Vec<Site>| -> BTreeSet<String> {
        let mut seen: BTreeSet<Site> = BTreeSet::new();
        let mut reached_natives = BTreeSet::new();
        let mut stack = roots;
        while let Some(s) = stack.pop() {
            if !seen.insert(s.clone()) {
                continue;
            }
            let Some(o) = out.get(&s) else { continue };
            reached_natives.extend(o.natives.iter().cloned());
            for c in &o.calls {
                stack.push(Site::Fn(c.clone()));
            }
            for t in &o.types {
                for m in methods.get(t).into_iter().flatten() {
                    stack.push(Site::Fn(m.clone()));
                }
            }
        }
        reached_natives
    };
    let live: Vec<String> = fns.iter().filter(|n| is_live_name(n)).cloned().collect();
    let entries: Vec<String> = ENTRY_FNS
        .iter()
        .filter(|n| fns.contains(**n))
        .map(|n| n.to_string())
        .collect();
    let mut roots = vec![Site::Script];
    roots.extend(entries.iter().chain(&live).map(|n| Site::Fn(n.clone())));
    roots.extend(marks.iter().map(|m: &Mark| Site::Fn(m.name.clone())));
    if game_impl {
        for ms in methods.values() {
            roots.extend(ms.iter().map(|m| Site::Fn(m.clone())));
        }
    }
    let reached = reach_from(roots);
    let script_reached = reach_from(vec![Site::Script]);
    let script_fx = res
        .script_effects
        .values()
        .fold(Fx::empty(), |acc, fx| acc | *fx);
    let yields = script_reached.contains("game::yield_frame");
    let mut modules = uses.clone();
    modules.extend(
        reached
            .iter()
            .filter_map(|n| n.split_once("::").map(|(m, _)| m.to_string())),
    );
    let driver = CHROME_VERBS.iter().any(|v| reached.contains(*v));
    Ok(Manifest {
        widgets,
        uses: uses.into_iter().collect(),
        modules: modules.into_iter().collect(),
        natives: reached.into_iter().collect(),
        entries,
        game_impl,
        yields,
        driver,
        own_live: live.iter().filter(|n| own_fns.contains(*n)).cloned().collect(),
        live,
        marks,
        fx: crate::diag::fx_names(script_fx)
            .into_iter()
            .map(String::from)
            .collect(),
    })
}

/// Does `model` split per-viewer local state from its shared model?
/// Both halves of the split must be there: `local` reads the viewer's
/// part and `with_local` puts one back.
// r[impl ui.face.local.optin]
fn splits_local(methods: &BTreeMap<String, Vec<String>>, model: &str) -> bool {
    let Some(ms) = methods.get(model) else {
        return false;
    };
    let has = |m: &str| ms.contains(&format!("{model}::{m}"));
    has("local") && has("with_local")
}

fn item_start(item: &Item) -> usize {
    use shared::Located;
    item.location().span.start
}

#[cfg(test)]
mod tests {
    use super::*;

    fn man(src: &str) -> Manifest {
        manifest(src).unwrap_or_else(|e| panic!("{e}\n{src}"))
    }

    #[test]
    fn live_rule_matches_the_live_pass() {
        assert!(is_live_name("live"));
        assert!(is_live_name("live_ship"));
        assert!(is_live_name("show_total"));
        assert!(!is_live_name("lively"));
        assert!(!is_live_name("show_x() is 3"));
    }

    #[test]
    fn doc_above_reads_doc_lines() {
        let src = "/// tidy the page\n/// now\nfn tidy() @command {}";
        let at = src.find("fn tidy").unwrap();
        assert_eq!(doc_above(src, at), "tidy the page now");
    }

    #[test]
    fn comment_mentioning_yield_frame_does_not_yield() {
        let m = man("use game;\n// call game::yield_frame() in a loop\nfn tick(w) { w }\n");
        assert!(!m.yields);
        assert_eq!(m.entries, vec!["tick"]);
    }

    // r[verify page.manifest.marks]
    #[test]
    fn marks_read_back_with_their_doc() {
        let m = man("/// say hello\nfn click(me, ev) @on { }\nfn tidy() @command { }\n");
        let marks: Vec<Mark> = m.marks.iter().cloned().map(|mut k| { k.line = 0; k }).collect();
        assert_eq!(
            marks,
            vec![
                Mark { name: "click".into(), marks: vec!["on".into()], doc: "say hello".into(), region: String::new(), args: vec![vec![]], line: 0 },
                Mark { name: "tidy".into(), marks: vec!["command".into()], doc: String::new(), region: String::new(), args: vec![vec![]], line: 0 },
            ]
        );
    }

    // r[verify page.manifest.driver]
    #[test]
    fn a_kits_use_host_does_not_make_a_driver() {
        let src = "//# page: kit\nuse host;\nfn tour() { host::say(\"hi\"); }\n\n//# page: \nuse game;\nfn tick(w) { w }\n";
        let m = man(src);
        assert_eq!(m.uses, vec!["game"]);
        assert!(!m.uses_module("host"), "{m:?}");
        assert!(!m.driver);
        assert!(m.own_live.is_empty());
        let calls = format!("{src}tour();\n");
        let m = man(&calls);
        assert!(m.driver, "{m:?}");
        assert!(m.uses_module("host"));
    }

    #[test]
    fn own_live_skips_a_kits_live_fns() {
        let m = man("//# page: kit\nfn live_k() -> int { 1 }\n\n//# page: \nfn live_o() -> int { 2 }\nfn show_n() -> int { 3 }\n");
        assert_eq!(m.live, vec!["live_k", "live_o", "show_n"]);
        assert_eq!(m.own_live, vec!["live_o", "show_n"]);
    }

    #[test]
    fn methods_reach_through_their_type() {
        let src = "use host;\nstruct T { n: int }\nimpl T { fn go(self) { host::press(\"x\"); } }\nlet t = T { n = 1 };\nt.go();\n";
        let m = man(src);
        assert!(m.natives.contains(&"host::press".to_string()), "{m:?}");
        assert!(m.driver);
    }

    // r[verify page.manifest.yields]
    #[test]
    fn explicit_loop_yields() {
        let m = man("use game;\nwhile !game::quitting() { game::yield_frame(); }\n");
        assert!(m.yields);
        assert!(m.uses_module("game"));
    }
}
