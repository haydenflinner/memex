//! A scratch-pad Mimas repl for the `repl` card: inputs accumulate into
//! one transcript source that recompiles per eval, so `let`s and `fn`s
//! persist. The whole session replays on every input. Prints route
//! through the [`Out`] sink: the eval seeds a unique marker echo between
//! the replayed transcript and the new input and reports everything past
//! it, which is what keeps a pure replay from re-printing history —
//! a byte-offset split would corrupt whenever the replay's bytes drift.
//!
//! An input that parses as a lone expression is wrapped in `__repl_echo`
//! so its value prints. `()`/`null` results (a mutating call, `print`
//! itself) stay quiet, same convention as Python's `None`.

use std::cell::RefCell;
use std::rc::Rc;

use lina::native;
use lina::vm::{fixtures::Out, Ctx, RtErr, Val};
use parse::{lex::Lexer, Parser, Stmt, StmtKind};

/// `__repl_echo v`. The repl's value echo: writes `v` unless it's
/// `()`/`null`, which is what calls like `xs.push(3)` hand back.
#[native]
fn repl_echo<'gc>(ctx: Ctx<'gc>, v: Val<'gc>) -> Result<(), RtErr> {
    if !matches!(v, Val::Null) {
        ctx.fixture::<Out>().write(&ctx.to_string(v)?);
    }
    Ok(())
}

/// One input's outcome, serialized to JSON for the wasm boundary.
pub struct ReplOut {
    /// Output this input produced, value echo and/or `print` lines.
    pub out: String,
    /// The compile/runtime failure, if any. Failed inputs don't join the
    /// transcript: the session replays as if they were never typed.
    pub err: Option<String>,
    /// The transcript now holds this input, the UI appends a history line.
    pub committed: bool,
    /// Ops the run spent past replaying the transcript — the input's own
    /// cost, deterministic for a deterministic input. r[impl check.ops]
    pub ops: u64,
}

/// A live repl session. Transcript is the accumulated *runnable* source,
/// expression inputs are stored in their `__repl_echo` wrapper so replay
/// re-binds `__it` the same way the live eval did.
#[derive(Default)]
pub struct Repl {
    transcript: String,
    /// Eval counter, salts the output-split marker so a marker string in
    /// user output can only collide with itself.
    evals: u64,
    /// Ops the last committed replay used. The next eval gets this plus
    /// [`REPL_OP_BUDGET`], so the budget limits only the new input and
    /// not the replay of the history.
    replay_ops: u64,
}

impl Repl {
    pub fn new() -> Self {
        Self {
            transcript: String::new(),
            evals: 0,
            replay_ops: 0,
        }
    }

    // r[impl app.console]
    /// The inputs that ran clean, verbatim, the UI replays them into a
    /// fresh session when the worker restarts.
    pub fn transcript(&self) -> &str {
        &self.transcript
    }

    fn compile(source: &str) -> Result<lina::Vm, String> {
        lina::vm::Vm::compile(source, |api| {
            crate::runtime::install(api, crate::runtime::Runtime::Console);
            api.add_named("__repl_echo", repl_echo);
        })
        .map(|vm| {
            crate::runtime::set(&vm, crate::runtime::Runtime::Console);
            vm
        })
        .map_err(|e| e.to_string())
    }

    fn parse(input: &str) -> Option<Vec<Stmt>> {
        let (ast, errs) =
            Parser::new_extending(Lexer::new(input, 0, "<repl>".to_owned())).into_ast();
        // `unpack` carries the prelude too — a bare `1 + 1` would never
        // be one stmt, and lone exprs would lose their value echo.
        errs.is_empty().then(|| ast.own_stmts().to_vec())
    }

    /// The input's transcript form. A lone expression (echo candidates,
    /// `x + 1`, `xs.push(0)`) gets the `__it` bind + value echo, which
    /// stays quiet for `()`/`null` results. Statements pass through, and
    /// a missing trailing `;` is supplied, the prompt shouldn't demand
    /// one. Unparseable input goes through untouched so `compile`
    /// reports the real diagnostic.
    fn stored_form(input: &str) -> String {
        let lone_expr = |s: &str| {
            let stmts = Self::parse(s).unwrap_or_default();
            stmts.len() == 1 && matches!(stmts[0].kind(), StmtKind::Expr(_))
        };
        if lone_expr(input) || lone_expr(&format!("{input};")) {
            // `let` binds the value as `__it` (Python's `_`), a unit
            // result rebinds it to `()`, where `_` keeps the last
            // non-None; an accepted simplification.
            format!("let __it = ({input});\n__repl_echo(__it);")
        } else if Self::parse(input).is_some() {
            input.to_string()
        } else {
            format!("{input};")
        }
    }

    /// Eval one input: recompile `transcript + input`, run, return the
    /// output tail. On any failure the transcript is untouched.
    pub fn eval(&mut self, input: &str) -> ReplOut {
        self.eval_inner(input, false)
    }

    /// `eval` with `game::quitting()` pre-set, the page-source replay
    /// behind a `model-gen` card ends in `game_loop(...)`, which is a
    /// `while !quitting() { yield_frame() }` spin: pre-set, the loop
    /// never starts and the concat's top-level `let`s/`fn`s still land.
    pub fn eval_quiet_game(&mut self, input: &str) -> ReplOut {
        self.eval_inner(input, true)
    }

    /// The compile/parse half of `eval_inner`: on success an
    /// [`EvalPump`] ready for its first `step`; on the early outs
    /// (empty input, compile failure) the `ReplOut` to return directly.
    /// A body that answers `ws` requests (thin `eval`, the console)
    /// pumps: `begin` → `step`/`fulfill_ws` loop → `finish`.
    pub fn begin(&mut self, input: &str, quiet_game: bool) -> Result<EvalPump, ReplOut> {
        let input = input.trim();
        if input.is_empty() {
            return Err(ReplOut {
                out: String::new(),
                err: None,
                committed: false,
                ops: 0,
            });
        }
        let stored = Self::stored_form(input);
        // Split the capture at a marker echoed between the transcript
        // replay and this input — replay output isn't byte-stable
        // (nondeterministic prints, float order), so an offset into
        // `buf` can land mid-line. The salt makes a user echoing the
        // marker collide only with her own eval's split.
        self.evals += 1;
        let mark = format!("__repl_tail_{}__", self.evals);
        let source = format!(
            "{}\n__repl_echo({:?});\n{}",
            self.transcript, mark, stored
        );

        let mut vm = match Self::compile(&source) {
            Ok(vm) => vm,
            Err(err) => {
                return Err(ReplOut {
                    out: String::new(),
                    err: Some(err),
                    committed: false,
                    ops: 0,
                });
            }
        };
        if quiet_game {
            crate::game::session_request_quit(&vm);
        }
        let cap = Rc::new(RefCell::new(String::new()));
        let sink = Rc::clone(&cap);
        vm.fixture::<Out>().set(move |line| {
            let mut buf = sink.borrow_mut();
            buf.push_str(line);
            buf.push('\n');
        });
        let budget = self.replay_ops.saturating_add(REPL_OP_BUDGET);
        vm.set_op_budget(budget);
        vm.set_mem_budget(crate::eval_mem_budget());
        Ok(EvalPump {
            vm,
            cap,
            mark,
            stored,
            budget,
        })
    }

    /// `eval_inner`'s tail: measure the run, commit or discard the
    /// input, and cut the capture at the marker. `ran` is the final
    /// `step` result — `Ok(())` done, `Err` the fault text.
    pub fn finish(&mut self, pump: EvalPump, ran: Result<(), String>) -> ReplOut {
        let EvalPump {
            vm,
            cap,
            mark,
            stored,
            budget,
        } = pump;
        let used = budget - vm.ops_left();
        // the input's own spend: the whole run's count minus what the
        // last committed transcript replay cost (r[impl check.ops])
        let ops = used.saturating_sub(self.replay_ops);
        let tail = tail_from(&cap.borrow(), &mark).to_string();
        match ran {
            Err(err) => ReplOut {
                out: tail,
                err: Some(err),
                committed: false,
                ops,
            },
            Ok(()) => {
                self.replay_ops = used;
                self.transcript.push('\n');
                self.transcript.push_str(&stored);
                ReplOut {
                    out: tail,
                    err: None,
                    committed: true,
                    ops,
                }
            }
        }
    }

    fn eval_inner(&mut self, input: &str, quiet_game: bool) -> ReplOut {
        let mut pump = match self.begin(input, quiet_game) {
            Ok(pump) => pump,
            Err(out) => return out,
        };
        // No host answers ws requests on this path — the call's own
        // retry budget ends it with a named fault instead of a hang.
        let ran = loop {
            match pump.step() {
                Err(e) => break Err(e),
                Ok(true) => break Ok(()),
                Ok(false) => {
                    let _ = pump.take_ws();
                }
            }
        };
        self.finish(pump, ran)
    }
}

/// One eval in flight. [`Repl::begin`] compiles `transcript + input`
/// exactly like `eval`; the host then drives `step` — between steps it
/// may answer `ws` requests parked by the program (`take_ws` /
/// `fulfill_ws`), which is how the thin `eval` op and the console give
/// `ws::call` its body's own capabilities. [`Repl::finish`] folds the
/// run back into the session.
// r[impl app.console.ws]
pub struct EvalPump {
    vm: lina::Vm,
    /// The output capture `begin` seeds, drained in `finish`.
    cap: Rc<RefCell<String>>,
    mark: String,
    /// The input in transcript form, committed only on a clean run.
    stored: String,
    budget: u64,
}

impl EvalPump {
    /// `run_frame` until paused or done. `Ok(false)` = parked: a
    /// `ws` request may be waiting on [`Self::take_ws`], or a
    /// `yield_frame` fired (no host meaning in eval — `step` again
    /// resumes past it, the way `Vm::run` ignores the flag).
    pub fn step(&mut self) -> Result<bool, String> {
        // `{:?}` on a miette Report renders the source snippet + carets,
        // not just the one-line message.
        self.vm.run_frame().map_err(|e| format!("{e:?}"))
    }

    /// The `ws::call` request the program is paused on, if any.
    pub fn take_ws(&self) -> Option<serde_json::Value> {
        crate::ws::take_request(&self.vm)
    }

    /// Hand the body's dispatch answer back to the paused call.
    pub fn fulfill_ws(&mut self, receipt: serde_json::Value) {
        crate::ws::fulfill(&self.vm, receipt);
    }
}

/// The output after the last `mark` echo — everything the replay of the
/// transcript re-emitted sits before it, this input's prints and value
/// echo after. The marker lands alone on a line (`Out.write` + `\n`),
/// so a run that never reached it (compile died mid-replay) still
/// reports the whole capture rather than losing the diagnostics.
fn tail_from<'a>(buf: &'a str, mark: &str) -> &'a str {
    match buf.rfind(mark) {
        Some(i) => {
            let tail = &buf[i + mark.len()..];
            tail.strip_prefix('\n').unwrap_or(tail)
        }
        None => buf,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_splits_at_the_marker() {
        let m = "__repl_tail_1__";
        assert_eq!(tail_from("history\n__repl_tail_1__\nnew\n", m), "new\n");
        // last marker wins — a salted echo inside user output still
        // leaves a sane tail
        assert_eq!(tail_from("a\n__repl_tail_1__\nb\n__repl_tail_1__\nlast", m), "last");
        // no marker (the run died before echoing it) → the whole
        // capture, diagnostics and all
        assert_eq!(tail_from("partial output", m), "partial output");
    }

    #[test]
    fn budget_is_for_the_new_input_not_the_history() {
        // each input alone fits REPL_OP_BUDGET; together they don't,
        // the replay of earlier inputs must not count against the next one
        let mut repl = Repl::new();
        let n = REPL_OP_BUDGET / 4 / 4; // ~4 ops per iteration, a quarter of the budget
        for i in 0..6 {
            let r = repl.eval(&format!("let i{i} = 0; while i{i} < {n} {{ i{i} += 1; }}"));
            assert!(r.committed, "input {i}: {:?}", r.err);
        }
        // an input that is endless on its own still stops
        let r = repl.eval("while true { }");
        assert!(!r.committed);
        assert!(r.err.unwrap_or_default().contains("ran too long"));
    }

    /// r[verify model3d.gen]
    #[test]
    fn quiet_game_ends_a_game_loop_replay() {
        // the page concat behind a `model-gen` card splices `use
        // "game-kit"` and ends in a `game_loop` tail — `while
        // !quitting() { yield_frame() }` — which suspends plain eval;
        // pre-setting the flag lets the same source run to its end.
        let (pages, _) = crate::shipped::pages();
        let resolve = |name: &str| {
            pages
                .get(&name.to_lowercase())
                .and_then(|p| std::fs::read_to_string(p).ok())
        };
        let own = "use \"game-kit\";\nfn tick(w: float, _i: Input, _e: [Ev]) -> float { w }\nfn draw(_w: float) { }\ngame_loop(0.0, tick, draw)\nlet after = 7;";
        let src = crate::splice_includes(own, resolve).unwrap();
        let mut repl = Repl::new();
        let r = repl.eval_quiet_game(&src);
        assert!(r.committed, "quiet replay must commit: {:?}", r.err);
        let r = repl.eval_quiet_game("after");
        assert_eq!(r.out.trim(), "7");
    }
}

/// One eval's op budget. A `loop {}` typed at the prompt dies here
/// instead of taking the worker (and its watchdog respawn) down.
const REPL_OP_BUDGET: u64 = 20_000_000;

// r[impl lina.array.resident]
pub use lina::vm::ColumnVm;

pub fn column_vm(source: &str) -> Result<ColumnVm, String> {
    let mut vm = Repl::compile(source)?;
    vm.run().map_err(|e| e.to_string())?;
    Ok(ColumnVm::new(vm))
}
