//! One library set for every runtime (H2): a module that compiles in the
//! notebook compiles in a game session, the console and a world card,
//! and a native that needs another host refuses by name.
// r[verify eval.runtime.install]
// r[verify eval.runtime.refuse]

use literate_eval::{game::Game, repl::Repl, run_source, world::World};

const SIM_CAD: &str = r##"use sim;
use cad;
let n = sim::new("p", 2, 7);
let s = cad::box(40mm, 30mm, 6mm);
"##;

/// The same `sim::`/`cad::` source compiles in the notebook pass and as
/// a game page. Before H2 the game session had no `sim` or `cad`.
#[test]
fn notebook_and_game_compile_the_same_sim_and_cad_call() {
    let report = run_source(SIM_CAD);
    assert!(report.compile_error.is_none(), "notebook: {:?}", report.compile_error);
    let game = format!("use game;\n{SIM_CAD}fn tick(w, i) -> int {{ w }}\n");
    if let Err(e) = Game::compile(&game) {
        panic!("game: {e}");
    }
}

/// The shared modules resolve in every runtime: `game`, `sim`, `cad` and
/// `ws` compile in a game session and a world card.
#[test]
fn shared_modules_resolve_in_every_runtime() {
    let all = "use game;\nuse sim;\nuse cad;\nuse ws;\nfn f() -> int { sim::new(\"p\", 2, 7) }\n";
    let nb = run_source(all);
    assert!(nb.compile_error.is_none(), "notebook: {:?}", nb.compile_error);
    Game::compile(all).unwrap_or_else(|e| panic!("game: {e}"));
    World::compile(all).unwrap_or_else(|e| panic!("world: {e}"));
}

/// A module that needs another host fails to compile with the module,
/// the runtime and the module's home by name, in every runtime that
/// cannot run it. Before, it was "undefined variable" with no help.
// r[verify eval.runtime.absent]
#[test]
fn an_absent_module_names_the_runtime() {
    let e = Game::compile("use game;\nuse world;\nfn tick(w, i) -> int { w }\n").err().expect("game refuses world");
    assert!(e.contains("`world` is not available in a game session; it runs in world cards"), "{e}");
    let nb = run_source("use world;\nlet x = 1;\n");
    let e = nb.compile_error.expect("notebook refuses world");
    assert!(e.contains("`world` is not available in the notebook; it runs in world cards"), "{e}");
}

/// The console runs `world` (a world card's `level()` seed runs there),
/// but a `world::` command has no room to act on: it does nothing and
/// warns with the native and the runtime by name, and `world::quitting()`
/// answers true so a world loop ends instead of spinning.
#[test]
fn a_world_native_refuses_in_the_console_by_name() {
    let mut r = Repl::new();
    let out = r.eval("use world;\nworld::status(\"hi\");");
    let text = format!("{} {:?}", out.out, out.err);
    assert!(text.contains("world::status"), "{text}");
    assert!(text.contains("a world card"), "{text}");
    assert!(text.contains("the console"), "{text}");
    let out = r.eval("world::quitting()");
    assert!(out.err.is_none(), "{:?}", out.err);
    assert!(out.out.lines().any(|l| l.trim() == "true"), "{}", out.out);
}

/// `api_reference` lists the full set.
#[test]
fn api_reference_lists_every_module() {
    let r = literate_eval::api_reference();
    for m in ["game::", "sim::", "world::", "scene::", "phys::", "ws::", "cad::"] {
        assert!(r.contains(m), "api_reference lacks {m}");
    }
}

/// H3: the scene vocabulary and the host pacts are library source. A
/// program with no `use "img"` draws an `Img`, implements `Draw` and
/// `Respond`, and builds a `LitEv` the way the host does.
// r[verify page.host-pacts]
#[test]
fn host_pacts_need_no_include() {
    let src = r##"
struct Dot { x: float }
impl Draw for Dot {
    fn draw(self) -> [Img] { [Img::Rect { x = self.x * 1.0px, y = 0.0px, w = 4.0px, h = 4.0px, fill = "#f00", stroke = "", stroke_w = 0.0px }] }
}
impl Respond for Dot {
    fn respond(self, ev: LitEv) -> Dot { Dot { x = self.x + ev.dx.to(1px) } }
}
let d = Dot { x = 1.0 };
let moved = d.respond(LitEv { on = "d", kind = Gesture::Drag, x = 0.0px, y = 0.0px, dx = 1.0px, dy = 0.0px });
check moved.x == 2.0
check d.draw().len() == 1
"##;
    let r = run_source(src);
    assert!(r.compile_error.is_none(), "{:?}", r.compile_error);
    assert!(r.ok(), "{:?}", r.results);
    assert_eq!(r.check_count(), 2);
}

/// H5: a pointer event's `kind` is a `Gesture`, not a string. The old
/// `ev.kind == "down"` is a compile error that names both types, and the
/// variant compare and a `match` both work.
// r[verify program.livelit.gesture]
#[test]
fn gesture_kind_is_an_enum() {
    let old = r##"
struct Dot { n: int }
impl Respond for Dot {
    fn respond(self, ev: LitEv) -> Dot { if ev.kind == "down" { Dot { n = self.n + 1 } } else { self } }
}
"##;
    let r = run_source(old);
    let err = r.compile_error.expect("comparing a Gesture with a string compiles");
    // the checker names both sides at the string; a hint naming the
    // variant (`Gesture::Down`) is lang request 6
    assert!(err.contains("expected Gesture but found str"), "{err}");
    let new = r##"
struct Dot { n: int }
impl Respond for Dot {
    fn respond(self, ev: LitEv) -> Dot {
        let step = match ev.kind { Gesture::Down => 1, Gesture::Drag => 10, Gesture::Up => 100, Gesture::Key => 1000 };
        if ev.kind == Gesture::Up { self } else { Dot { n = self.n + step } }
    }
}
let d = Dot { n = 0 };
let ev = |k: Gesture| LitEv { on = "d", kind = k, x = 0.0px, y = 0.0px, dx = 0.0px, dy = 0.0px };
check d.respond(ev(Gesture::Down)).n == 1
check d.respond(ev(Gesture::Drag)).n == 10
check d.respond(ev(Gesture::Up)).n == 0
"##;
    let r = run_source(new);
    assert!(r.compile_error.is_none(), "{:?}", r.compile_error);
    assert!(r.ok(), "{:?}", r.results);
    assert_eq!(r.check_count(), 3);
}

/// H4: a `live_*` fn that draws with `game::` prims draws them (they
/// used to pile up unseen), and a colour name warns instead of painting
/// nothing in silence. `Img::Cam` and `Img::Table` are nodes too.
// r[verify page.scene.live-prims]
// r[verify page.scene.color]
#[test]
fn live_fns_draw_game_prims_and_bad_colours_warn() {
    let src = "use game;\nfn live_box() -> int {\n    game::rect(1.0px, 2.0px, 3.0px, 4.0px, \"#f00\", null, 0.0px);\n    game::rect(0.0px, 0.0px, 1.0px, 1.0px, \"red\", null, 0.0px);\n    0\n}\nfn live_cam() -> [Img] { [Img::Cam { x = 10.0px, y = 20.0px, zoom = 2.0 }, Img::Table { cols = [\"a\"], rows = [[\"1\"]], text = \"\" }] }\n";
    let (scenes, prints) = literate_eval::live_draws_full(src).unwrap();
    let boxes = scenes.iter().find(|s| s.name == "live_box").expect("live_box scene");
    assert_eq!(boxes.prims.len(), 2, "{:?}", boxes.prims);
    let warn = prints.iter().find(|p| p.warn && p.text.contains("red")).expect("a colour-name warning");
    assert!(warn.text.contains("not a colour"), "{}", warn.text);
    let cam = scenes.iter().find(|s| s.name == "live_cam").expect("live_cam scene");
    let kinds: Vec<String> = cam.prims.iter().map(|p| format!("{:?}", p.prim).split_whitespace().next().unwrap_or("").to_string()).collect();
    assert!(kinds.iter().any(|k| k.starts_with("Cam")) && kinds.iter().any(|k| k.starts_with("Table")), "{kinds:?}");
}

/// H5's stream half: one opt-in style. Reading `host::ink()` or
/// `host::pages()` opts the session in, as `host::mic()` always did; the
/// `watch_*` calls stay as the explicit spelling.
// r[verify game.stream.optin]
#[test]
fn reading_a_stream_opts_in() {
    use literate_eval::game::Input;
    use literate_eval::GameOut;
    let src = "use game;\nuse host;\nfn init() -> int { 0 }\nfn tick(w, i) -> int { let n = host::ink().len() + host::pages().len(); w + n }\nfn draw(w) {}\n";
    let mut g = Game::compile(src).unwrap_or_else(|e| panic!("{e}"));
    g.feed_and_frame(Input::default(), vec![]).unwrap();
    let out = g.take_out();
    assert!(out.iter().any(|o| matches!(o, GameOut::WantInk)), "{out:?}");
    assert!(out.iter().any(|o| matches!(o, GameOut::WantPages)), "{out:?}");
}

/// H4: one colour reader. A native takes bare 6-digit hex, and a scene
/// node takes a `Color` the way a native does.
// r[verify page.scene.color]
#[test]
fn one_colour_reader_for_natives_and_nodes() {
    let src = "use game;\nfn live_a() -> int { game::rect(0.0px, 0.0px, 1.0px, 1.0px, \"4ec9f5\", null, 0.0px); 0 }\nfn live_b() -> [Img] { [Img::Rect { x = 0.0px, y = 0.0px, w = 1.0px, h = 1.0px, fill = \"4ec9f5\", stroke = \"\", stroke_w = 0.0px }] }\n";
    let (scenes, prints) = literate_eval::live_draws_full(src).unwrap();
    assert!(!prints.iter().any(|p| p.warn), "{prints:?}");
    for name in ["live_a", "live_b"] {
        let s = scenes.iter().find(|s| s.name == name).unwrap();
        let dbg = format!("{:?}", s.prims);
        assert!(dbg.contains("78, 201, 245"), "{name}: {dbg}");
    }
}

/// lang2's C5 note: a top-level check that calls a fn whose block check
/// fails fails too, in the host's check runner (it only marked the block
/// check's own line).
#[test]
fn a_failing_block_check_fails_the_check_that_ran_it() {
    let src = "fn half(n: int) -> int {\n    check n mod 2 == 0\n    n ~/ 2\n}\ncheck half(3) == 1\ncheck half(4) == 2\n";
    let r = run_source(src);
    assert!(r.compile_error.is_none(), "{:?}", r.compile_error);
    let top: Vec<(bool, String)> = r.results.iter().map(|c| (c.ok, c.message.clone())).collect();
    assert!(top.iter().any(|(ok, m)| !ok && m.contains("a check in a block")), "{top:?}");
    assert!(top.iter().any(|(ok, _)| *ok), "{top:?}");
}

/// H7 in a game session: a game reads its page once the host feeds the
/// cards (it asks by reading), and its `page::` writes come back as ops
/// for the host to apply.
// r[verify page.mod.session]
#[test]
fn a_game_session_reads_and_writes_its_page() {
    use literate_eval::game::Input;
    use literate_eval::pagemod::Card;
    let src = "use game;\nfn init() -> int { 0 }\nfn tick(w, i) -> int {\n    let n = page::cards().len();\n    if n > 0 { page::write(\"c1\", f\"{n} cards\"); }\n    w + 1\n}\nfn draw(w) {}\n";
    let mut g = Game::compile(src).unwrap_or_else(|e| panic!("{e}"));
    assert!(!g.page_wanted());
    g.feed_and_frame(Input::default(), vec![]).unwrap();
    assert!(g.page_wanted(), "reading page::cards asks for them");
    assert!(g.take_page_ops().is_empty(), "no cards fed yet");
    g.set_page_cards(vec![
        Card { id: "c1".into(), kind: "markdown".into(), text: "x".into(), ..Card::default() },
        Card { id: "c2".into(), kind: "code".into(), text: "".into(), ..Card::default() },
    ]);
    g.feed_and_frame(Input::default(), vec![]).unwrap();
    let ops = g.take_page_ops();
    assert_eq!(ops, vec![serde_json::json!({"op": "write", "card": "c1", "text": "2 cards"})]);
}

/// H4, the two tracks agree: `Img::Qr` draws the same rects `game::qr`
/// pushes for the same payload, box and colour.
// r[verify page.scene.qr]
#[test]
fn img_qr_draws_what_game_qr_draws() {
    let src = "use game;\nfn live_a() -> int { game::qr(\"nina\", 10.0px, 20.0px, 100.0px, \"#000\"); 0 }\nfn live_b() -> [Img] { [Img::Qr { data = \"nina\", x = 10.0px, y = 20.0px, w = 100.0px, fill = \"#000\" }] }\n";
    let (scenes, _) = literate_eval::live_draws_full(src).unwrap();
    let a = scenes.iter().find(|s| s.name == "live_a").unwrap();
    let b = scenes.iter().find(|s| s.name == "live_b").unwrap();
    assert!(a.prims.len() > 20, "{}", a.prims.len());
    let pa: Vec<String> = a.prims.iter().map(|p| format!("{:?}", p.prim)).collect();
    let pb: Vec<String> = b.prims.iter().map(|p| format!("{:?}", p.prim)).collect();
    assert_eq!(pa, pb);
}

/// H4, the two tracks agree: `game::arrow` and `game::dashed` push the
/// prims the walk makes for `Img::Arrow` and `Img::Dashed`.
// r[verify page.scene.dashed]
#[test]
fn game_arrow_and_dashed_match_their_nodes() {
    let src = "use game;\nfn live_a() -> int {\n    game::arrow(0.0px, 0.0px, 30.0px, 40.0px, \"#f00\", 2.0px, 6.0px);\n    game::dashed([(0.0px, 0.0px), (10.0px, 0.0px), (10.0px, 10.0px)], \"#0f0\", 1.0px, 4.0px, 2.0px, true);\n    0\n}\nfn live_b() -> [Img] { [\n    Img::Arrow { x = 0.0px, y = 0.0px, x2 = 30.0px, y2 = 40.0px, stroke = \"#f00\", stroke_w = 2.0px, head = 6.0px },\n    Img::Dashed { points = [(0.0px, 0.0px), (10.0px, 0.0px), (10.0px, 10.0px)], closed = true, stroke = \"#0f0\", stroke_w = 1.0px, dash = 4.0px, gap = 2.0px },\n] }\n";
    let (scenes, prints) = literate_eval::live_draws_full(src).unwrap();
    assert!(!prints.iter().any(|p| p.warn), "{prints:?}");
    let a = scenes.iter().find(|s| s.name == "live_a").unwrap();
    let b = scenes.iter().find(|s| s.name == "live_b").unwrap();
    let pa: Vec<String> = a.prims.iter().map(|p| format!("{:?}", p.prim)).collect();
    let pb: Vec<String> = b.prims.iter().map(|p| format!("{:?}", p.prim)).collect();
    assert_eq!(pa.len(), 2, "{pa:?}");
    assert_eq!(pa, pb);
}

/// H4, group alpha as a layer: a faded `Img::Group` and a `push_alpha`
/// bracket both emit one `Layer` head over their children; a group that
/// omits `alpha` (it defaults to 1) and `push_alpha(1.0)` emit nothing
/// extra. A page's own `Group` struct with an `alpha` walks the same way.
// r[verify page.scene.layer]
#[test]
fn faded_groups_draw_as_one_layer() {
    let src = "use game;\nfn sq(x: px↔) -> Img { Img::Rect { x, y = 0.0px, w = 10.0px, h = 10.0px, fill = \"#f00\", stroke = \"\", stroke_w = 0.0px } }\nstruct Group { at: (px↔, px↕), children: [Img], alpha: float }\nfn live_faded() -> [Img] { [Img::Group { at = (0.0px, 0.0px), children = [sq(0.0px), sq(5.0px)], alpha = 0.5 }] }\nfn live_own() -> [Group] { [Group { at = (0.0px, 0.0px), children = [sq(0.0px), sq(5.0px)], alpha = 0.5 }] }\nfn live_plain() -> [Img] { [Img::Group { at = (0.0px, 0.0px), children = [sq(0.0px), sq(5.0px)] }] }\nfn live_imm() -> int {\n    game::push_alpha(0.25);\n    game::rect(0.0px, 0.0px, 10.0px, 10.0px, \"#00f\", null, 0.0px);\n    game::rect(5.0px, 0.0px, 10.0px, 10.0px, \"#00f\", null, 0.0px);\n    game::pop_alpha();\n    game::push_alpha(1.0);\n    game::rect(0.0px, 0.0px, 1.0px, 1.0px, \"#000\", null, 0.0px);\n    game::pop_alpha();\n    0\n}\n";
    let (scenes, prints) = literate_eval::live_draws_full(src).unwrap();
    assert!(!prints.iter().any(|p| p.warn), "{prints:?}");
    let kinds = |n: &str| -> Vec<String> {
        scenes.iter().find(|s| s.name == n).unwrap().prims.iter().map(|p| format!("{:?}", p.prim).split([' ', '{']).next().unwrap().to_string()).collect()
    };
    assert_eq!(kinds("live_faded"), vec!["Layer", "Rect", "Rect"]);
    assert_eq!(kinds("live_own"), vec!["Layer", "Rect", "Rect"]);
    assert_eq!(kinds("live_plain"), vec!["Rect", "Rect"]);
    assert_eq!(kinds("live_imm"), vec!["Layer", "Rect", "Rect", "Rect"]);
    let faded = &scenes.iter().find(|s| s.name == "live_faded").unwrap().prims[0].prim;
    assert!(matches!(faded, literate_eval::DrawPrim::Layer { alpha, n: 2 } if (*alpha - 0.5).abs() < 1e-9), "{faded:?}");
    let imm = &scenes.iter().find(|s| s.name == "live_imm").unwrap().prims[0].prim;
    assert!(matches!(imm, literate_eval::DrawPrim::Layer { n: 2, .. }), "{imm:?}");
}

/// H4, silent drops become diagnostics. (a) A `live_*` fn whose value
/// holds a node the scene cannot draw warns, naming the kind and the fn;
/// a `show_*` fn (which shows any value) and a real picture stay quiet.
// r[verify page.scene.unknown]
#[test]
fn an_undrawable_live_node_warns_with_its_fn() {
    let src = "struct Ball { x: float, y: float }\nfn live_ball() -> Ball { Ball { x = 1.0, y = 2.0 } }\nfn show_ball() -> Ball { Ball { x = 1.0, y = 2.0 } }\nfn live_ok() -> [Img] { [Img::Text { x = 0.0px, y = 0.0px, text = \"hi\", size = 10.0px, fill = \"#000\" }] }\n";
    let (_, prints) = literate_eval::live_draws_full(src).unwrap();
    let warns: Vec<&str> = prints.iter().filter(|p| p.warn).map(|p| p.text.as_str()).collect();
    assert_eq!(warns.len(), 1, "{warns:?}");
    assert!(warns[0].contains("`live_ball`") && warns[0].contains("`ball` node"), "{warns:?}");
    let w = prints.iter().find(|p| p.warn).unwrap();
    assert_eq!(w.line, 2, "the warning sits on the fn's line");
}

/// (b) A `game::` prim at the notebook top level warns on a page that is
/// not a game, and stays quiet on a game page that draws at top level.
// r[verify page.scene.toplevel]
#[test]
fn a_top_level_game_prim_warns_only_off_a_game_page() {
    let notebook = "use game;\nlet n = 3;\ngame::rect(0.0px, 0.0px, 1.0px, 1.0px, \"#000\", null, 0.0px);\n";
    let (_, prints) = literate_eval::live_draws_full(notebook).unwrap();
    let w: Vec<&str> = prints.iter().filter(|p| p.warn).map(|p| p.text.as_str()).collect();
    assert!(w.iter().any(|t| t.contains("not a game")), "{w:?}");
    let game = "use game;\ngame::rect(0.0px, 0.0px, 1.0px, 1.0px, \"#000\", null, 0.0px);\nfn init() -> int { 0 }\nfn tick(w, i) -> int { w + 1 }\nfn draw(w) { game::rect(0.0px, 0.0px, 1.0px, 1.0px, \"#000\", null, 0.0px); }\n";
    let (_, prints) = literate_eval::live_draws_full(game).unwrap();
    assert!(!prints.iter().any(|p| p.warn), "{:?}", prints.iter().filter(|p| p.warn).map(|p| &p.text).collect::<Vec<_>>());
    let looped = "use game;\nwhile !game::quitting() {\n    game::rect(0.0px, 0.0px, 1.0px, 1.0px, \"#000\", null, 0.0px);\n    game::yield_frame();\n}\n";
    let (_, prints) = literate_eval::live_draws_full(looped).unwrap();
    assert!(!prints.iter().any(|p| p.warn), "a frame-loop page stays quiet: {:?}", prints.iter().filter(|p| p.warn).map(|p| &p.text).collect::<Vec<_>>());
}

/// H4, draw order: in a `live_*` fn the `game::` prims the call pushed
/// draw under the picture it returns.
// r[verify page.scene.live-prims]
#[test]
fn immediate_prims_draw_under_the_returned_picture() {
    let src = "use game;\nfn live_mix() -> [Img] {\n    game::rect(0.0px, 0.0px, 9.0px, 9.0px, \"#00f\", null, 0.0px);\n    [Img::Text { x = 0.0px, y = 0.0px, text = \"on top\", size = 10.0px, fill = \"#000\" }]\n}\n";
    let (scenes, _) = literate_eval::live_draws_full(src).unwrap();
    let mix = scenes.iter().find(|s| s.name == "live_mix").unwrap();
    let kinds: Vec<String> = mix.prims.iter().map(|p| format!("{:?}", p.prim).split([' ', '{']).next().unwrap().to_string()).collect();
    assert_eq!(kinds, vec!["Rect", "Text"], "the rect the call pushed is under the text it returned");
}

/// H4: `game::poke` pushes the `Poke` prim an `Img::Poke` node makes over
/// the same rect, so an immediate-drawn region is a hit region too.
// r[verify page.scene.poke]
#[test]
fn game_poke_matches_the_poke_node() {
    let src = "use game;\nfn live_a() -> int {\n    game::rect(10.0px, 20.0px, 30.0px, 40.0px, \"#f00\", null, 0.0px);\n    game::poke(\"knob\", 10.0px, 20.0px, 30.0px, 40.0px);\n    0\n}\nfn live_b() -> [Img] { [Img::Poke { on = \"knob\", at = (0.0px, 0.0px), children = [Img::Rect { x = 10.0px, y = 20.0px, w = 30.0px, h = 40.0px, fill = \"#f00\", stroke = \"\", stroke_w = 0.0px }] }] }\n";
    let (scenes, _) = literate_eval::live_draws_full(src).unwrap();
    let poke = |n: &str| scenes.iter().find(|s| s.name == n).unwrap().prims.iter().find_map(|p| match &p.prim {
        literate_eval::DrawPrim::Poke { x, y, w, h, on, .. } => Some((*x, *y, *w, *h, on.clone())),
        _ => None,
    });
    let a = poke("live_a").expect("game::poke made a Poke");
    let b = poke("live_b").expect("Img::Poke made a Poke");
    assert_eq!(a, b);
}

fn prim_kinds(prims: &[literate_eval::DrawPrim]) -> Vec<String> {
    prims.iter().map(|p| format!("{p:?}").split([' ', '{']).next().unwrap().to_string()).collect()
}

/// Scene merge, written order: in a game's `draw`, immediate calls and
/// `game::draw(tree)` land in the order written; in a `live_*` fn the
/// same, and the returned picture comes last (on top).
// r[verify page.scene.order]
#[test]
fn both_tracks_draw_in_written_order() {
    use literate_eval::game::Input;
    let src = "use game;\nfn init() -> int { 0 }\nfn tick(w, i) -> int { w + 1 }\nfn draw(w) {\n    game::rect(0.0px, 0.0px, 1.0px, 1.0px, \"#f00\", null, 0.0px);\n    game::draw([Img::Text { x = 0.0px, y = 0.0px, text = \"mid\", size = 10.0px, fill = \"#000\" }]);\n    game::line(0.0px, 0.0px, 5.0px, 5.0px, \"#00f\", 1.0px);\n}\n";
    let mut g = Game::compile(src).unwrap_or_else(|e| panic!("{e}"));
    let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
    assert_eq!(prim_kinds(&prims), vec!["Rect", "Text", "Line"]);
    let live = "use game;\nfn live_mix() -> [Img] {\n    game::rect(0.0px, 0.0px, 1.0px, 1.0px, \"#f00\", null, 0.0px);\n    game::draw([Img::Text { x = 0.0px, y = 0.0px, text = \"mid\", size = 10.0px, fill = \"#000\" }]);\n    game::line(0.0px, 0.0px, 5.0px, 5.0px, \"#00f\", 1.0px);\n    [Img::Ellipse { x = 0.0px, y = 0.0px, w = 2.0px, h = 2.0px, fill = \"#0f0\", stroke = \"\", stroke_w = 0.0px }]\n}\n";
    let (scenes, _) = literate_eval::live_draws_full(live).unwrap();
    let mix: Vec<literate_eval::DrawPrim> = scenes.iter().find(|s| s.name == "live_mix").unwrap().prims.iter().map(|p| p.prim.clone()).collect();
    assert_eq!(prim_kinds(&mix), vec!["Rect", "Text", "Line", "Ellipse"]);
}

/// Scene merge, `game::on` and `game::hit`: a keyed rect becomes a
/// `Poke` over its bounds, and `game::hit` in the next frame answers its
/// key; regions from `game::poke` and from an `Img::Poke` tree answer
/// too, last match wins, and a `push_tf` bracket moves the region.
// r[verify page.scene.on]
// r[verify page.scene.hit]
#[test]
fn keyed_shapes_answer_hit_tests() {
    use literate_eval::game::Input;
    let src = r##"use game;
fn init() -> str { "" }
fn tick(w, i) -> str {
    let a = game::hit(15.0px, 15.0px) ?? "none";
    let b = game::hit(55.0px, 15.0px) ?? "none";
    let c = game::hit(105.0px, 105.0px) ?? "none";
    let d = game::hit(305.0px, 5.0px) ?? "none";
    let e = game::hit(500.0px, 500.0px) ?? "none";
    f"{a} {b} {c} {d} {e}"
}
fn draw(w) {
    game::text(0.0px, 200.0px, w, 10.0px, "#000");
    game::rect(10.0px, 10.0px, 20.0px, 20.0px, "#f00", null, 0.0px);
    game::on("start");
    game::rect(50.0px, 10.0px, 20.0px, 20.0px, "#f00", null, 0.0px);
    game::on("left");
    game::poke("over", 50.0px, 10.0px, 20.0px, 20.0px);
    game::draw([Img::Poke { on = "tree", at = (0.0px, 0.0px), children = [Img::Rect { x = 100.0px, y = 100.0px, w = 10.0px, h = 10.0px, fill = "#0f0", stroke = "", stroke_w = 0.0px }] }]);
    game::push_tf(300.0px, 0.0px, 0.0, 1.0);
    game::rect(0.0px, 0.0px, 10.0px, 10.0px, "#00f", null, 0.0px);
    game::on("moved");
    game::pop_tf();
}
"##;
    let mut g = Game::compile(src).unwrap_or_else(|e| panic!("{e}"));
    let first = g.feed_and_frame(Input::default(), vec![]).unwrap();
    assert!(first.iter().any(|p| matches!(p, literate_eval::DrawPrim::Poke { on, x, w, .. } if on == "start" && *x == 10.0 && *w == 20.0)), "{first:?}");
    let second = g.feed_and_frame(Input::default(), vec![]).unwrap();
    let text = second.iter().find_map(|p| match p { literate_eval::DrawPrim::Text { text, .. } => Some(text.clone()), _ => None }).unwrap();
    assert_eq!(text, "start over tree moved none", "game::poke after .on wins its overlap; the tf moves `moved`");
}

/// The piano finds the key under the pointer with `game::hit` over its
/// keyed key shapes (it used to repeat the keyboard's geometry in a
/// `key_at` fn): hovering a white key lights it in the next frames.
#[test]
fn piano_hovers_through_game_hit() {
    use literate_eval::game::Input;
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
    let src = std::fs::read_to_string(dir.join("piano.lina")).unwrap();
    let src = literate_eval::splice_includes(&src, |inc| std::fs::read_to_string(dir.join(format!("{inc}.lina"))).ok()).unwrap();
    let mut g = Game::compile(&src).unwrap_or_else(|e| panic!("{e}"));
    // The first white key spans y = 140..380. Black keys stop at 260.
    let at = Input { mouse_x: 75.0, mouse_y: 320.0, dt: 1.0 / 60.0, ..Default::default() };
    let mut lit = false;
    for _ in 0..4 {
        let prims = g.feed_and_frame(at.clone(), vec![]).unwrap();
        lit |= prims.iter().any(|p| matches!(p, literate_eval::DrawPrim::Rect { fill: Some([255, 204, 204, 255]), .. }));
    }
    assert!(lit, "the hovered white key never lit");
}
