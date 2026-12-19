//! Structured recursion schemes, higher-kinded functors, and coalgebraic stepping.
//!
//! Installed into every Nina runtime by [`crate::runtime::install`] so every
//! page gets `Recur<S, R>`, `pact Functor<_>`, `struct Fix<F<_>>`, `tail_recurse`,
//! `tail_trace`, `fixpoint`, `unfold`, `cata`, `ana`, `hylo`, `para`, `Split`,
//! `BiSplit`, `hylo_split`, `hylo_bin`, and `play_steps` automatically.

use lina::vm::api::Api;

/// Shipped Mimas source for structured recursion schemes and HKT functors.
pub const REC_SRC: &str = include_str!("rec.lina");

/// Install the bundled `<rec>` Mimas definitions into a runtime.
pub(crate) fn install<'gc>(api: &mut Api<'_, 'gc>) {
    api.library.add_source("<rec>", REC_SRC);
}

#[cfg(test)]
mod tests {
    use crate::game::{Game, Input, Key};
    use crate::{run_source, splice_includes, DrawPrim};

    fn assert_all_checks(src: &str, min_checks: usize) {
        let report = run_source(src);
        assert!(
            report.compile_error.is_none(),
            "compile error: {:?}",
            report.compile_error
        );
        assert!(
            report.compile_warnings.is_empty(),
            "warnings: {:?}",
            report.compile_warnings
        );
        assert!(
            report.top_level_error.is_none(),
            "top-level error: {:?}",
            report.top_level_error
        );
        for r in &report.results {
            assert!(
                r.ok,
                "check failed on line {} ({}): {:?}",
                r.check.line, r.check.name, r.message
            );
        }
        assert!(
            report.results.len() >= min_checks,
            "expected at least {min_checks} checks, got {}",
            report.results.len()
        );
    }

    #[test]
    fn bundled_tail_recurse_fixpoint_unfold_and_trace() {
        let src = r#"
// Tail-recursive factorial via `tail_recurse` (zero stack growth)
fn fact(n: int) -> int {
    tail_recurse((n, 1), |st| {
        let (k, acc) = st;
        if k <= 1 {
            Recur::Done(acc)
        } else {
            Recur::Next((k - 1, acc * k))
        }
    })
}

check fact(0) == 1
check fact(6) == 720

// Bounded trace of Collatz starting from 6
let (collatz_states, collatz_done) = tail_trace(6, 20, |n| {
    if n == 1 {
        Recur::Done(1)
    } else if n mod 2 == 0 {
        Recur::Next(n ~/ 2)
    } else {
        Recur::Next(3 * n + 1)
    }
});
check collatz_states == [6, 3, 10, 5, 16, 8, 4, 2, 1]
check collatz_done == 1

// Fixed-point Newton square root
let root = fixpoint(1.0, |x| 0.5 * (x + 2.0 / x), |a, b| (a - b).abs() < 1.0e-12);
check (root * root - 2.0).abs() < 1.0e-10

// Unfold countdown
let down = unfold(5, |n| if n <= 0 { null } else { (n, n - 1) });
check down == [5, 4, 3, 2, 1]

// Recur helper methods
check Recur::Next(4).map_next(|x| x * 2).is_next()
check Recur::Done("ok").map_done(|s| f"{s}!").is_done()
"#;
        assert_all_checks(src, 8);
    }

    #[test]
    fn bundled_hkt_cata_ana_hylo_and_para() {
        let src = r#"
enum ExprF<R> {
    Lit(int),
    Add(R, R),
    Mul(R, R),
}

impl Functor for ExprF {
    fn fmap<A, B>(self: ExprF<A>, f: (A) -> B) -> ExprF<B> {
        match self {
            ExprF::Lit(n) => ExprF::Lit(n),
            ExprF::Add(a, b) => ExprF::Add(f(a), f(b)),
            ExprF::Mul(a, b) => ExprF::Mul(f(a), f(b)),
        }
    }
}

fn lit(n: int) -> Fix<ExprF> { fix(ExprF::Lit(n)) }
fn add(a: Fix<ExprF>, b: Fix<ExprF>) -> Fix<ExprF> { fix(ExprF::Add(a, b)) }
fn mul(a: Fix<ExprF>, b: Fix<ExprF>) -> Fix<ExprF> { fix(ExprF::Mul(a, b)) }

fn eval(e: Fix<ExprF>) -> int {
    cata(|layer: ExprF<int>| match layer {
        ExprF::Lit(n) => n,
        ExprF::Add(a, b) => a + b,
        ExprF::Mul(a, b) => a * b,
    }, e)
}

// Paramorphism: count nodes while also inspecting whether a child is a literal
fn lit_adds(e: Fix<ExprF>) -> int {
    para(|layer: ExprF<(Fix<ExprF>, int)>| match layer {
        ExprF::Lit(_) => 0,
        ExprF::Add(a, b) => {
            let bonus = match a.0.unfix {
                ExprF::Lit(_) => 1,
                _ => 0,
            };
            bonus + a.1 + b.1
        }
        ExprF::Mul(a, b) => a.1 + b.1,
    }, e)
}

let tree = add(lit(2), mul(lit(3), add(lit(4), lit(5))));
check eval(tree) == 29
check lit_adds(tree) == 2

// Anamorphism + catamorphism over NatF
enum NatF<R> {
    Zero,
    Succ(R),
}

impl Functor for NatF {
    fn fmap<A, B>(self: NatF<A>, f: (A) -> B) -> NatF<B> {
        match self {
            NatF::Zero => NatF::Zero,
            NatF::Succ(x) => NatF::Succ(f(x)),
        }
    }
}

let four: Fix<NatF> = ana(|n: int| if n <= 0 { NatF::Zero } else { NatF::Succ(n - 1) }, 4);
check cata(|layer: NatF<int>| match layer { NatF::Zero => 0, NatF::Succ(k) => k + 1 }, four) == 4

// Hylomorphism: deforested quicksort via `hylo_bin`
fn qsort(xs: [int]) -> [int] {
    hylo_bin(
        xs,
        |arr: [int]| {
            if arr.len() <= 1 {
                BiSplit::Leaf(arr)
            } else {
                let p = arr[0];
                let rest = arr.slice(1, arr.len());
                BiSplit::Branch(p, rest.filter(|x| x <= p), rest.filter(|x| x > p))
            }
        },
        |node: BiSplit<[int], int, [int]>| match node {
            BiSplit::Leaf(a) => a,
            BiSplit::Branch(p, l, r) => {
                let out: [int] = [];
                out.extend(l);
                out.push(p);
                out.extend(r);
                out
            }
        },
    )
}

check qsort([5, 1, 9, 2, 8, 3]) == [1, 2, 3, 5, 8, 9]

// N-ary `hylo_split`: sum of nested digit chunks
let digits_sum = hylo_split(
    12345,
    |n: int| if n < 10 { Split::Leaf(n) } else { Split::Branch(0, [n ~/ 10, n mod 10]) },
    |node: Split<int, int, int>| match node {
        Split::Leaf(d) => d,
        Split::Branch(_, parts) => parts.collapse(0, |a, b| a + b),
    },
);
check digits_sum == 15
"#;
        assert_all_checks(src, 5);
    }

    #[test]
    fn coalgebraic_game_loop_runs_and_terminates_on_recur_done() {
        let src = r##"
use game;

struct World { x: int, goal: int }
enum Outcome { Won(int), Lost }

fn init() -> World {
    World { x = 0, goal = 3 }
}

fn step(w: World, inp: Input) -> Recur<World, Outcome> {
    let dx = if inp.held.contains(Key::ArrowRight) { 1 } else { 0 };
    let nx = w.x + dx;
    if nx >= w.goal {
        Recur::Done(Outcome::Won(nx))
    } else {
        Recur::Next(World { x = nx, goal = w.goal })
    }
}

fn draw(w: World) {
    game::text(10.0px, 10.0px, f"x={w.x}", 14.0px, "#ffffff");
}

fn draw_done(w: World, out: Outcome) {
    let msg = match out {
        Outcome::Won(n) => f"WON:{n}",
        Outcome::Lost => "LOST",
    };
    game::text(10.0px, 10.0px, msg, 14.0px, "#00ff00");
}
"##;
        let mut g = Game::compile(src).expect("coalgebraic game should compile");
        let right = || Input {
            dt: 1.0 / 60.0,
            held: vec![Key::ArrowRight],
            ..Default::default()
        };

        let texts = |prims: &[DrawPrim]| -> Vec<String> {
            prims
                .iter()
                .filter_map(|p| match p {
                    DrawPrim::Text { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };

        // Frame 1: x advances 0 -> 1 (Recur::Next)
        let f1 = g.feed_and_frame(right(), vec![]).unwrap();
        assert_eq!(texts(&f1), vec!["x=1"]);
        assert!(!g.is_finished());

        // Frame 2: x advances 1 -> 2 (Recur::Next)
        let f2 = g.feed_and_frame(right(), vec![]).unwrap();
        assert_eq!(texts(&f2), vec!["x=2"]);
        assert!(!g.is_finished());

        // Frame 3: x reaches 3 -> Recur::Done(Outcome::Won(3)) draws final frame via draw_done
        let f3 = g.feed_and_frame(right(), vec![]).unwrap();
        assert_eq!(texts(&f3), vec!["WON:3"]);

        // Frame 4: loop has broken, session is finished
        let _ = g.feed_and_frame(right(), vec![]).unwrap();
        assert!(g.is_finished(), "coalgebraic game loop should finish after Recur::Done");
    }

    #[test]
    fn play_steps_replays_coalgebraic_game_headlessly() {
        let src = r#"
struct World { x: int }

fn step(w: World, dx: int) -> Recur<World, str> {
    let nx = w.x + dx;
    if nx >= 3 {
        Recur::Done("goal")
    } else if nx < 0 {
        Recur::Done("fell")
    } else {
        Recur::Next(World { x = nx })
    }
}

let (states, outcome) = play_steps(World { x = 0 }, [1, 1, 1, 1], step);
check states.len() == 3
check outcome == "goal"

let (states2, outcome2) = play_steps(World { x = 0 }, [1, 0], step);
check states2.len() == 3
check outcome2 == null
"#;
        assert_all_checks(src, 4);
    }

    #[test]
    fn rec_kit_and_recursion_schemes_lesson_pass_all_checks() {
        fn lit_code(raw: &str) -> String {
            let mut out = String::new();
            let mut in_mimas = false;
            for line in raw.lines() {
                let trim = line.trim();
                if !in_mimas && trim.starts_with("```lina") || line.starts_with("```lina") {
                    in_mimas = true;
                } else if in_mimas && trim == "```" {
                    in_mimas = false;
                    out.push('\n');
                } else if in_mimas {
                    out.push_str(line);
                    out.push('\n');
                }
            }
            out
        }
        let web_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
        let lessons_dir = web_dir.join("lessons");
        let games_dir = web_dir.join("games");
        let resolve = |name: &str| -> Option<String> {
            for dir in [&lessons_dir, &games_dir] {
                let p = dir.join(format!("{name}.lina"));
                if let Ok(s) = std::fs::read_to_string(&p) {
                    return Some(s);
                }
                let p2 = dir.join(format!("{name}.memex"));
                if let Ok(raw) = std::fs::read_to_string(&p2) {
                    return Some(lit_code(&raw));
                }
            }
            None
        };
        let lit_raw =
            std::fs::read_to_string(lessons_dir.join("recursion-schemes.memex")).unwrap();
        let code = lit_code(&lit_raw);
        let spliced = splice_includes(&code, resolve).expect("rec-kit includes should resolve");
        assert_all_checks(&spliced, 14);
        // Browser `cards.join('\n')` omits a trailing newline; verify both
        // `symbol_at` and `loop_to_tail_recurse` work on EOF-unterminated `let`.
        let no_eof_nl = spliced.trim_end_matches('\n');
        let sum_pos = no_eof_nl.find("fn sum_to(").expect("sum_to in lesson") + 3;
        let sym = crate::symbols::symbol_at(no_eof_nl, sum_pos)
            .expect("symbol_at should succeed on spliced lesson without trailing newline")
            .expect("sum_to should resolve");
        assert_eq!(sym.name, "sum_to");
        let plan = crate::refactor::loop_to_tail_recurse(no_eof_nl, sum_pos)
            .expect("loop_to_tail_recurse should succeed on spliced lesson without trailing newline")
            .expect("sum_to should produce a refactor plan");
        assert!(plan.kind == "while");
    }

    #[test]
    fn apo_and_fused_unfold_work_in_runtime() {
        let src = r#"
enum ListF<R> {
    Nil,
    Cons(int, R),
}

impl Functor for ListF {
    fn fmap<A, B>(self: ListF<A>, f: (A) -> B) -> ListF<B> {
        match self {
            ListF::Nil => ListF::Nil,
            ListF::Cons(x, r) => ListF::Cons(x, f(r)),
        }
    }
}

let tail = fix(ListF::Cons(99, fix(ListF::Nil)));
let built = apo(|n: int| {
    if n <= 0 {
        ListF::Cons(0, Recur::Done(tail))
    } else {
        ListF::Cons(n, Recur::Next(n - 1))
    }
}, 2);

let sum_list = cata(|layer: ListF<int>| match layer {
    ListF::Nil => 0,
    ListF::Cons(x, rest) => x + rest,
}, built);

check sum_list == 102

let first_sq = unfold(1, |k| (k, k + 1))
    .map(|k| k * k)
    .find(|sq| sq > 100);
check first_sq == 121
"#;
        assert_all_checks(src, 2);
    }
}
