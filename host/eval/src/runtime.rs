//! One library set for every runtime.
//!
//! The notebook pass, the game session, the console and a `world` card
//! each installed their own subset of the host modules, so a
//! `sim::` or `cad::` call compiled in one and was an unknown name in
//! another. [`install`] puts every module in every runtime. A native that
//! needs its own host (a `world::` command needs the 3D room) refuses in
//! another runtime: it does nothing and warns at the call with the native
//! and the runtime by name ([`refuse`]).

use std::cell::Cell;

use lina::vm::Ctx;

/// Where a program runs. The host sets it on the VM after it compiles
/// ([`set`]); natives that need one host read it ([`refuse`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Runtime {
    /// The live pass and the checks over a page's code cards.
    #[default]
    Notebook,
    /// A running `use game` session (VM or compiled wasm).
    Game,
    /// The console (`repl.rs`).
    Console,
    /// A `world` card's program, stepped by the 3D room.
    World,
}

impl Runtime {
    /// The runtime's name in a refusal message.
    pub fn name(self) -> &'static str {
        match self {
            Runtime::Notebook => "the notebook",
            Runtime::Game => "a game session",
            Runtime::Console => "the console",
            Runtime::World => "a world card",
        }
    }
}

/// The per-VM fixture that holds the [`Runtime`].
#[derive(Default)]
pub struct RuntimeTag(pub Cell<Runtime>);

/// Tag `vm` with the runtime it runs in.
pub fn set(vm: &lina::Vm, rt: Runtime) {
    vm.fixture::<RuntimeTag>().0.set(rt);
}

/// The runtime a native runs in.
pub fn of(ctx: Ctx) -> Runtime {
    ctx.fixture::<RuntimeTag>().0.get()
}

/// `true` when `native` (`module::name`) runs outside `home`. Then the
/// native must do nothing; this warns once per call site with both names.
// r[impl eval.runtime.refuse]
pub fn refuse(ctx: Ctx, native: &str, home: Runtime) -> bool {
    let rt = of(ctx);
    if rt == home {
        return false;
    }
    ctx.warn(&format!(
        "`{native}` runs only in {}; this program runs in {}, so the call does nothing",
        home.name(),
        rt.name()
    ));
    true
}

/// Install std and every host module: `game` (with `host`, `io`, `js`,
/// `music`, `fuzz`, `layout`, `chan`, `squish`), `sim`, `cad`, `ws`,
/// `agent`, `world`, `scene`, `phys`, `page`, `ink`, `jit`, `cache`, `metrics` and `bio`. The
/// runtime does not change the set; it is a parameter so a runtime-only
/// addition has one place to go.
// r[impl eval.runtime.install]
pub fn install<'gc>(api: &mut lina::vm::api::Api<'_, 'gc>, rt: Runtime) {
    let _ = rt;
    lina::library::std(api);
    crate::case::install(api);
    crate::rec::install(api);
    crate::html::install(api);
    crate::game::install(api);
    crate::bio::install(api);
    crate::sim::install(api);
    #[cfg(feature = "cad")]
    crate::cad::install(api);
    crate::ws::install(api);
    crate::agent::install(api);
    crate::world::install(api);
    crate::scene::install(api);
    #[cfg(feature = "phys")]
    crate::phys::install(api);
    crate::pagemod::install(api);
    crate::inkmod::install(api);
    crate::jit::install(api);
    crate::cache::install(api);
    crate::capillary::install(api);
    crate::metrics::install(api);
}

/// The modules that need their own host, the runtimes that run them, and
/// where an author finds that host. The console runs them too: a world
/// card's `level()` seed runs in a console session, and its commands
/// refuse at the call ([`refuse`]).
pub const HOMES: &[(&str, &[Runtime], &str)] = &[
    ("world", &[Runtime::World, Runtime::Console], "world cards"),
];

/// The bare modules `source` `use`s, from its parsed top-level items (a
/// `use` in a comment or a string does not count), in source order.
pub fn module_uses(source: &str) -> Vec<String> {
    use parse::{lex::Lexer, ItemKind, Parser, StmtKind};
    let (ast, _) = Parser::new(Lexer::new(source, 0, "<compile>".to_owned())).into_ast();
    let mut out = Vec::new();
    for stmt in ast.own_stmts() {
        let StmtKind::Item(item) = stmt.kind() else { continue };
        let ItemKind::Use(u) = item.kind() else { continue };
        if let Some(m) = crate::manifest::use_module(u) {
            out.push(m.to_string());
        }
    }
    out
}

/// Refuse a program that `use`s a module this runtime cannot run, with
/// the module, the runtime and the module's home by name. The modules
/// still resolve (the names are installed everywhere); this turns "the
/// call does nothing" into a compile error where it can only be a
/// mistake.
// r[impl eval.runtime.absent]
pub fn check_modules(source: &str, rt: Runtime) -> Result<(), String> {
    // Every compile of a page passes here, and `module_uses` parses the
    // whole text. A text that does not hold the name of a module with a
    // home cannot `use` one, so it skips the parse (6 ms of a 66 ms
    // compile on a 1,400-line page, native).
    if !HOMES.iter().any(|(name, _, _)| source.contains(name)) {
        return Ok(());
    }
    for m in module_uses(source) {
        if let Some((_, homes, place)) = HOMES.iter().find(|(name, _, _)| *name == m) {
            if !homes.contains(&rt) {
                return Err(format!(
                    "`{m}` is not available in {}; it runs in {place}",
                    rt.name()
                ));
            }
        }
    }
    Ok(())
}
