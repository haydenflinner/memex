//! Compile and run the Mimas on a literate page.

use literate_page::checks::{self, Check};
pub use lina::vm::ArgVal;
pub use lina::vm::Inspect;
use lina::vm::{fixtures::Prints, DebugEvent, FrameView, SceneResult};
pub use shared::Fx;
use shared::Located as _;

pub mod agent;
pub mod autodiagram;
pub mod bio;
#[cfg(feature = "bot")]
pub mod bot;
pub mod bulk;
#[cfg(feature = "cad")]
pub mod cad;
pub mod cache;
pub mod capillary;
#[cfg(feature = "gen")]
pub mod source_image;
pub mod case;
pub mod html;
pub mod chan;
pub mod coverage;
pub mod diag;
pub mod drag;
pub mod hostcall;
pub mod explore;
pub mod facelocal;
pub mod fuzz;
pub mod fx;
pub mod game;
pub mod gamecorpus;
pub mod imports;
pub mod inkmod;
pub mod jit;
mod isolate;
pub mod layout;
pub mod manifest;
pub mod metrics;
pub mod pagemod;
pub mod runtime;
pub mod scene;
#[cfg(feature = "phys")]
pub mod phys;
pub mod mcts;
pub mod mutation;
pub mod nativerule;
#[cfg(feature = "gen")]
pub mod mrt;
pub mod pat;
#[cfg(feature = "pl")]
pub mod pl;
pub mod rec;
pub mod refactor;
pub mod repl;
pub mod shelf;
pub mod rollback;
pub mod sim;
pub mod simfuzz;
pub mod spec;
#[cfg(feature = "squish")]
pub mod squish;
pub mod srcmap;
pub mod symbols;
pub mod tiering;
pub mod trace;
pub mod trophy;
#[cfg(not(target_arch = "wasm32"))]
pub mod wgame;
pub mod world;
pub mod ws;

/// Test-side parallelism: `f(&item)` for every item across a small
/// scoped-thread pool, results back in input order. Exists because the
/// corpus tests (`panic_fuzz`, `dcic`, `lphw`, `seeded_games`) iterate
/// independent pages/chapters serially and dominate the suite's wall
/// clock; under nextest each is one process, so intra-test fan-out is
/// the only lever. Worker count caps at 6, matching the machine-wide
/// `~/.cargo/config.toml` build.jobs cap, this box has OOM-frozen
/// under unbounded parallel work.
///
/// `#[doc(hidden)]`: public only so `tests/` integration binaries can
/// share it; not part of the API surface.
#[doc(hidden)]
pub fn par_map<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .min(6);
    if threads <= 1 || items.len() <= 1 {
        return items.iter().map(f).collect();
    }
    let next = AtomicUsize::new(0);
    // one slot per item, a panic in `f` propagates through scope's join
    // before we unwrap the slots.
    let slots: Vec<Mutex<Option<R>>> = items.iter().map(|_| Mutex::new(None)).collect();
    let f = &f;
    let slots = &slots;
    let next = &next;
    std::thread::scope(|s| {
        for _ in 0..threads.min(items.len()) {
            s.spawn(move || loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= items.len() {
                    return;
                }
                *slots[i].lock().unwrap() = Some(f(&items[i]));
            });
        }
    });
    slots
        .iter()
        .map(|m| m.lock().unwrap().take().unwrap())
        .collect()
}

// `PartialEq` but not `Eq`: `operands`/`draws` carry floats.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckResult {
    pub check: Check,
    pub ok: bool,
    pub message: String,
    /// The check statement's own inferred `Fx`, as flag names, what the
    /// check is allowed to do, not what the whole page can.
    pub fx: Vec<&'static str>,
    /// `Fx ⊆ {rng}`, provably deterministic, safe to run headless and
    /// in parallel with anything else (the sandbox grade Stage 2
    /// promises checks).
    pub sandbox: bool,
    /// The operand values the check compared — `check 39 == 40` keeps
    /// `39` and `40`, a predicate check its arguments, a bare `check x`
    /// the checked value — each an [`Inspect`] tree a host opens as an
    /// example object, not just text inside `message`. Empty when the
    /// check passed (a pass never records), faulted before its operands
    /// were evaluated, or never ran.
    pub operands: Vec<Inspect>,
    /// Per operand of `operands`, the picture its own `draw` makes —
    /// an example shown the way its type wants, the same protocol the
    /// debugger's hover uses. `None` for an operand with no `draw`
    /// method, a faulting one, or an empty scene.
    pub draws: Vec<Option<Vec<LivePrim>>>,
    /// The failed check run again for what it computed: every statement
    /// its body executed, in order, with the value each left — the strip a
    /// host scrubs to step through the failure. `Some` only when the check
    /// failed, its effects fit `{rng}` (the sandbox grade — the run can
    /// re-arm the seeded stream it drew from), and the replay failed the
    /// same way the first run did. A check that passes records nothing.
    /// r[impl check.tape]
    pub tape: Option<CheckTape>,
    /// Ops the check's own call consumed — the vm's deterministic
    /// instruction count, same number on every run of the same program,
    /// so cost is compared on work, not wall time. `0` for a check that
    /// never ran. r[impl check.ops]
    pub ops: u64,
    /// A `check` inside a block that no run reached: neither passed nor
    /// failed. `ok` is false and `message` says "not reached"
    /// (r[impl check.block.unreached]).
    pub not_reached: bool,
}

/// What a failed check's taped rerun computed: one entry per statement
/// its body executed, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckTape {
    /// The statements the rerun ran, earliest first.
    pub entries: Vec<TapeEntry>,
    /// Entries past [`lina::vm::fixtures::Echoes::CAP`] that didn't fit —
    /// the strip ends early when this is positive.
    pub dropped: usize,
}

/// One statement of a check's tape: where it sits in the page source and
/// the value it left — the same `text` + `Inspect` pair `echo` records for
/// a top-level expression, see [`EchoLine`].
#[derive(Debug, Clone, PartialEq)]
pub struct TapeEntry {
    /// Byte offsets into the page's source — for the operand lets the
    /// check desugar emits, the operand's own span (`x + 1` in
    /// `check x + 1 == 3`), so the entry names the subexpression.
    pub start: usize,
    pub end: usize,
    /// 1-based line, utf16 column and utf16 length of `start..end`, the
    /// same coordinates every other span in a report ships.
    pub line: usize,
    pub col: usize,
    pub len: usize,
    /// The value's display text (quoted strings, `Name { .. }`).
    pub text: String,
    /// The value's structure, for a host that opens it as an object.
    pub value: Inspect,
}

/// `tape`'s JSON shape for hosts: one entry per recorded statement —
/// `start`/`end` byte offsets into the source the host passed, `line`/
/// `col`/`len` its utf16 marking, `text`/`value` as `echo` records them —
/// and `dropped`, the entries `Echoes::CAP` didn't hold. r[impl check.tape]
pub fn tape_json(tape: &CheckTape) -> serde_json::Value {
    serde_json::json!({
        "entries": tape.entries.iter().map(|e| serde_json::json!({
            "start": e.start,
            "end": e.end,
            "line": e.line,
            "col": e.col,
            "len": e.len,
            "text": e.text,
            "value": inspect_json(&e.value),
        })).collect::<Vec<_>>(),
        "dropped": tape.dropped,
    })
}

impl CheckResult {
    pub fn counts_overlay(&self) -> String {
        format!(
            "{}\nok        {}\nmessage   {}",
            self.check.counts_overlay(),
            self.ok,
            self.message
        )
    }
}

// `PartialEq` but not `Eq`: `CheckResult` carries float-bearing trees.
#[derive(Debug, Clone, PartialEq)]
pub struct RunReport {
    pub compile_error: Option<String>,
    pub results: Vec<CheckResult>,
    /// Lint warnings the compile emitted, a host draws them on the
    /// source cards (empty when the compile itself failed).
    pub compile_warnings: Vec<crate::diag::ProgDiag>,
    /// The program's inferred effect footprint, flag names like
    /// `doc`/`yield`/`net`, `…` when ungraded calls slipped through.
    pub fx: Vec<String>,
    /// The fault that stopped the page's top-level code before the
    /// checks ran (first line of the rendered diagnostic). Checks still
    /// run against the bindings made so far, so a failing check can be a
    /// symptom of this, a host shows it next to them.
    pub top_level_error: Option<String>,
    /// Ops the whole run consumed — top level, checks, operand draws and
    /// tape replays together. Deterministic for a deterministic program.
    /// r[impl check.ops]
    pub ops: u64,
}

impl RunReport {
    pub fn ok(&self) -> bool {
        !self.has_compile_error() && self.results.iter().all(|r| r.ok || r.not_reached)
    }

    pub fn check_count(&self) -> usize {
        self.results.len()
    }

    pub fn passed(&self) -> usize {
        self.results.iter().filter(|r| r.ok).count()
    }

    pub fn failed(&self) -> usize {
        self.results.iter().filter(|r| !r.ok && !r.not_reached).count()
    }

    pub fn is_empty(&self) -> bool {
        self.results.is_empty() && !self.has_compile_error()
    }

    pub fn summary(&self) -> String {
        if let Some(e) = &self.compile_error {
            return first_line(e, "compile error");
        }
        if self.is_empty() {
            return "ran (no checks)".into();
        }
        if let Some(f) = self.first_fail() {
            format!(
                "FAIL line {}: {} — {}",
                f.check.line, f.check.name, f.message
            )
        } else {
            format!("{}/{} checks ok", self.passed(), self.check_count())
        }
    }

    /// One line per check, for a results overlay on the page.
    pub fn overlay_lines(&self) -> Vec<(String, bool)> {
        if let Some(e) = &self.compile_error {
            return vec![(first_line(e, "compile error"), false)];
        }
        if self.is_empty() {
            return vec![("no checks".into(), true)];
        }
        self.results
            .iter()
            .map(|r| {
                let mark = if r.ok { "·" } else if r.not_reached { "○" } else { "✕" };
                let line = r.check.overlay_line();
                let text = if r.ok {
                    format!("{mark}  {line}")
                } else {
                    format!("{mark}  {line}  — {}", r.message)
                };
                (text, r.ok)
            })
            .collect()
    }

    pub fn overlay(&self) -> String {
        self.overlay_lines()
            .into_iter()
            .map(|(text, _)| text)
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn has_compile_error(&self) -> bool {
        self.compile_error.is_some()
    }

    pub fn counts_overlay(&self) -> String {
        format!(
            "checks    {}\npassed    {}\nfailed    {}\nempty     {}\nok        {}\ncompile   {}",
            self.check_count(),
            self.passed(),
            self.failed(),
            self.is_empty(),
            self.ok(),
            self.has_compile_error()
        )
    }

    pub fn fail_lines(&self) -> Vec<usize> {
        self.results
            .iter()
            .filter(|r| !r.ok && !r.not_reached)
            .map(|r| r.check.line)
            .collect()
    }

    pub fn first_fail(&self) -> Option<&CheckResult> {
        self.results.iter().find(|r| !r.ok && !r.not_reached)
    }

    pub fn first_fail_line(&self) -> Option<usize> {
        self.first_fail().map(|f| f.check.line)
    }
}

/// Ops one check / one live scene may run before it's stopped as endless. Generous,
/// real checks use thousands, but bounded, so a `while true` is an error, not a hung tab.
pub const CHECK_OP_BUDGET: u64 = 40_000_000;

/// Ops `host::report` may spend on one whole graded submission. Top-level
/// code and every check together. It runs on the main thread inside a game
/// frame, so fifty endless checks must cost one budget, not fifty.
pub const REPORT_OP_BUDGET: u64 = 40_000_000;

use std::sync::atomic::{AtomicUsize, Ordering as AtomicOrdering};

/// Heap bytes a VM on the browser's main thread may hold: games, bots,
/// theme music, the stepping debugger, `host::report`. That thread also
/// holds the user's documents, and a tab dies anywhere from ~800 MB
/// (iOS Safari under pressure) to 4 GiB (Chrome's wasm32 cap).
static GAME_MEM_BUDGET: AtomicUsize = AtomicUsize::new(256 << 20);
/// Heap bytes a VM in the eval worker may hold: checks, live scenes,
/// probes, the repl. A worker that dies is replaced, so this is larger.
static EVAL_MEM_BUDGET: AtomicUsize = AtomicUsize::new(512 << 20);

/// Set both memory budgets, in bytes (see [`game_mem_budget`] and
/// [`eval_mem_budget`]). `lina::vm::mem::UNLIMITED` turns one off.
/// Applies to VMs made after the call.
pub fn set_mem_budgets(game: usize, eval: usize) {
    GAME_MEM_BUDGET.store(game, AtomicOrdering::Relaxed);
    EVAL_MEM_BUDGET.store(eval, AtomicOrdering::Relaxed);
}

/// The heap budget for main-thread VMs. Default 256 MiB.
pub fn game_mem_budget() -> usize {
    GAME_MEM_BUDGET.load(AtomicOrdering::Relaxed)
}

/// The heap budget for eval-worker VMs. Default 512 MiB.
pub fn eval_mem_budget() -> usize {
    EVAL_MEM_BUDGET.load(AtomicOrdering::Relaxed)
}

/// How a check run is bounded: ops per check, ops for the whole run
/// (top-level code included), and the VM's heap budget.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CheckLimits {
    pub per_check_ops: u64,
    pub total_ops: u64,
    pub mem: usize,
}

impl CheckLimits {
    /// The eval worker's check run: each check gets its own budget.
    pub(crate) fn worker() -> Self {
        Self {
            per_check_ops: CHECK_OP_BUDGET,
            total_ops: u64::MAX,
            mem: eval_mem_budget(),
        }
    }

    /// `host::report` on the main thread: one budget for everything.
    pub(crate) fn report() -> Self {
        Self {
            per_check_ops: CHECK_OP_BUDGET,
            total_ops: REPORT_OP_BUDGET,
            mem: game_mem_budget(),
        }
    }
}

/// Ops a host probe may burn. The `.draw` behind `resolve_for_scene`
/// or a page's `call_str` accessor runs user bytecode on the live
/// session VM, outside any armed budget the caller set for its own
/// work. Uncapped, a `fn draw` containing `while true` hangs the
/// debugger that only wanted to hover a local.
pub(crate) const INSPECT_OP_BUDGET: u64 = 4_000_000;

/// Run `f` with the VM's op budget capped at [`INSPECT_OP_BUDGET`],
/// then restore the caller's remaining budget minus what the probe
/// spent. Probes spend *the caller's* ops: an unarmed session pays at
/// most `INSPECT_OP_BUDGET` per probe, and one already near exhaustion
/// stays near it.
pub(crate) fn with_probe_budget<T>(vm: &mut lina::Vm, f: impl FnOnce(&mut lina::Vm) -> T) -> T {
    let prev = vm.ops_left();
    let probe = prev.min(INSPECT_OP_BUDGET);
    vm.set_op_budget(probe);
    let out = f(vm);
    vm.set_op_budget(prev.saturating_sub(probe - vm.ops_left()));
    out
}

fn first_line(e: &str, prefix: &str) -> String {
    let line = e.lines().next().unwrap_or(e);
    format!("{prefix}: {line}")
}

fn no_pages() -> std::rc::Rc<dyn Fn(&str) -> Option<String>> {
    std::rc::Rc::new(|_| None)
}
pub fn run_source(source: &str) -> RunReport {
    run_filtered(source, None, None, &no_pages())
}
pub fn run_source_pages(source: &str, pages: &[(&str, &str)]) -> RunReport {
    let map: std::collections::HashMap<String, String> = pages
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let resolve: std::rc::Rc<dyn Fn(&str) -> Option<String>> =
        std::rc::Rc::new(move |n| map.get(n).cloned());
    run_filtered(source, None, None, &resolve)
}

/// `run_source` with the `check` statements that start on the given lines
/// blanked before the compile. Ranges are 1-based lines, `[lo, hi)`.
/// Blanking keeps every newline, so the other checks keep their numbers.
/// `examples/kitprof.rs` blanks every check to time the compile and the
/// top level alone.
pub fn run_source_skip_checks(source: &str, skip_lines: &[(usize, usize)]) -> RunReport {
    run_source(&blank_checks_in(source, skip_lines))
}

/// `source` with every top-level `check` that starts inside `skip_lines`
/// blanked (see `run_source_skip_checks`).
pub(crate) fn blank_checks_in(source: &str, skip_lines: &[(usize, usize)]) -> String {
    if skip_lines.is_empty() {
        return source.to_string();
    }
    let lines = LineTable::new(source);
    let mut out = source.to_string();
    // last first, so earlier spans keep their offsets
    let mut stmts: Vec<_> = isolate::top_stmts(source).into_iter().filter(|s| s.check).collect();
    stmts.sort_by_key(|s| std::cmp::Reverse(s.start));
    for st in stmts {
        let line = lines.line_of(st.start.min(source.len())) + 1;
        if skip_lines.iter().any(|&(lo, hi)| line >= lo && line < hi) {
            out = isolate::blank(&out, st.start, st.end);
        }
    }
    out
}

/// Page names `src` pulls in. The host's `includeNames`: a `use "name";`
/// line (the compiler accepts and ignores it; splicing is the host's job).
/// A trailing `// …` comment is fine. The line just can't carry more code.
/// A `use` inside a ```` ``` ```` prose island is prose text, not an
/// include — the same boundary the lexer swallows on.
pub fn include_names(src: &str) -> Vec<String> {
    literate_page::directives::include_lines(src)
        .into_iter()
        .map(|i| i.name)
        .collect()
}

/// A page's `use "…"` closure in run order: each include after the
/// includes it uses (depth-first, post-order), deduped case-
/// insensitively, the page itself excluded, it runs last. Imports are
/// dependencies, so the `let`s a kit keeps run before the page's own,
/// exactly as `Vm::compile_files` runs a program's files in order. The
/// splice itself is [`literate_page::splice`]. `resolve` maps a page
/// name to its source; unresolved names come back in the `Err` list. The graph caps at [`MAX_INCLUDE_PAGES`]
/// fetched pages and the total at [`MAX_SPLICED_BYTES`]. A workspace of
/// mutually-including megabyte pages is a compile-time memory bomb
/// otherwise; breaches report as pseudo-names in the `Err` list.
pub fn include_order(
    own: &str,
    resolve: impl FnMut(&str) -> Option<String>,
) -> Result<Vec<(String, String)>, Vec<String>> {
    include_order_with(own, &[], include_names, resolve)
}

/// [`include_order`] with the walk's knobs exposed: `names_of` finds a
/// source's includes (the lint sweep adds bare `use page;` lines) and
/// `skip` names pages never to splice (the page itself, a sibling the
/// caller places by hand).
pub fn include_order_with(
    own: &str,
    skip: &[&str],
    names_of: impl Fn(&str) -> Vec<String>,
    mut resolve: impl FnMut(&str) -> Option<String>,
) -> Result<Vec<(String, String)>, Vec<String>> {
    struct Walk<'r> {
        names_of: &'r dyn Fn(&str) -> Vec<String>,
        resolve: &'r mut dyn FnMut(&str) -> Option<String>,
        seen: std::collections::HashSet<String>,
        out: Vec<(String, String)>,
        missing: Vec<String>,
        bytes: usize,
        capped: bool,
    }
    impl Walk<'_> {
        fn visit(&mut self, name: String) {
            if self.capped || !self.seen.insert(name.to_lowercase()) {
                return;
            }
            if self.seen.len() > MAX_INCLUDE_PAGES {
                self.missing.push(format!(
                    "(include limit reached: {MAX_INCLUDE_PAGES} pages)"
                ));
                self.capped = true;
                return;
            }
            let Some(inc) = (self.resolve)(&name) else {
                self.missing.push(name);
                return;
            };
            if self.bytes + inc.len() > MAX_SPLICED_BYTES {
                self.missing.push(format!(
                    "(include size limit reached: {MAX_SPLICED_BYTES} bytes)"
                ));
                self.capped = true;
                return;
            }
            self.bytes += inc.len();
            for dep in (self.names_of)(&inc) {
                self.visit(dep);
            }
            self.out.push((name, inc));
        }
    }
    let mut w = Walk {
        names_of: &names_of,
        resolve: &mut resolve,
        seen: skip.iter().map(|n| n.to_lowercase()).collect(),
        out: Vec::new(),
        missing: Vec::new(),
        bytes: own.len(),
        capped: false,
    };
    for name in names_of(own) {
        w.visit(name);
    }
    if w.missing.is_empty() {
        Ok(w.out)
    } else {
        Err(w.missing)
    }
}

/// The page and its includes as one program text: every `use "…"`
/// import ahead of the page, each under its `//# page: name` mark and
/// followed by a blank line, then the page's own text under an unnamed
/// mark; an `embed "…"` puts its page's whole text right after its line.
/// [`literate_page::splice`] is the one implementation; see its module
/// doc for the rule. No includes: the text is `own`.
///
/// The imported pages come in as definitions: their checks, examples and
/// unreached `let`s are blanked ([`imports::slice`], `use.defs`). An
/// embedded page comes whole. A missing page, a limit or a refused embed
/// (a loop, a page embedded twice) is the `Err`, by name.
pub fn splice_includes(
    own: &str,
    resolve: impl FnMut(&str) -> Option<String>,
) -> Result<String, Vec<String>> {
    splice_whole(own, resolve).map(|src| imports::slice(&src))
}

/// [`splice_includes`] before the slice: every used page whole.
fn splice_whole(
    own: &str,
    resolve: impl FnMut(&str) -> Option<String>,
) -> Result<String, Vec<String>> {
    let sp = splice_program(own, 0, "", resolve);
    if sp.missing.is_empty() {
        Ok(sp.src)
    } else {
        Err(sp.missing)
    }
}

/// A spliced program and the include names that did not resolve. A
/// refused embed (`include.embed.loop`, `include.embed.once`) is in
/// `missing` too, as its sentence.
#[derive(Debug, Clone, PartialEq)]
pub struct Splice {
    pub src: String,
    pub missing: Vec<String>,
}

/// The splice every host shares ([`literate_page::splice::splice`]):
/// the browser reaches the same function through wasm and the thin's
/// check run calls this one. `text` may start with a generated card
/// block (widget, table and `page` lets) of `pre_len` bytes, the
/// caller's `{pre}\n\n` prefix: its lines are not include sites.
/// `selfname` is the page's own name (never spliced into itself); `""`
/// for none. Unlike [`splice_includes`] the imported pages come whole,
/// not sliced to their definitions.
pub fn splice_program(
    text: &str,
    pre_len: usize,
    selfname: &str,
    resolve: impl FnMut(&str) -> Option<String>,
) -> Splice {
    splice_program_cut(text, pre_len, selfname, &[], resolve)
}

/// [`splice_program`] for a text made of code cards: `cuts` are the byte
/// offsets where each card's text ends ([`literate_page::splice::
/// card_cuts`]), so an embed lands after the card that holds it, as in
/// the browser.
pub fn splice_program_cut(
    text: &str,
    pre_len: usize,
    selfname: &str,
    cuts: &[usize],
    resolve: impl FnMut(&str) -> Option<String>,
) -> Splice {
    let mut resolve = resolve;
    let sp = literate_page::splice::splice(
        literate_page::splice::SpliceInput {
            text,
            pre_len,
            selfname,
            cuts,
            ..Default::default()
        },
        |name| resolve(name).or_else(|| crate::case::bundled_kit(name).map(str::to_string)),
    );
    let mut missing = sp.missing;
    missing.extend(sp.errors);
    Splice {
        src: sp.src,
        missing,
    }
}

/// An include line of a page: where it sits, and whether it is an
/// import (`head`, spliced ahead of the page) or an embed.
pub struct IncludeSite {
    pub name: String,
    /// Byte offset past the line's newline (or the end of text).
    pub end: usize,
    pub head: bool,
    pub embed: bool,
}

/// [`include_names`] with positions. `use` lines inside a ```` ``` ````
/// prose island are prose text, not sites.
pub fn include_sites(src: &str) -> Vec<IncludeSite> {
    include_sites_from(src, 0)
}

/// [`include_sites`] for a text whose first `from` bytes are a generated
/// card block: lines there are not sites.
pub fn include_sites_from(src: &str, from: usize) -> Vec<IncludeSite> {
    literate_page::directives::include_sites(src, from)
        .into_iter()
        .map(|s| IncludeSite {
            name: s.name,
            end: s.end,
            head: s.head,
            embed: s.embed,
        })
        .collect()
}

/// The line that opens a page in a splice: `//# page: name\n`.
pub fn page_mark(name: &str) -> String {
    literate_page::splice::page_mark(name)
}

/// Where `own` begins inside `splice_includes(own, …)`'s result, when
/// the page embeds nothing (own is then the suffix). A page with an
/// `embed` has its own text in pieces; this names the first piece's
/// start only if the whole of `own` is a suffix.
pub fn own_start(spliced: &str, own: &str) -> usize {
    spliced.len() - own.len()
}

use literate_page::splice::{MAX_INCLUDE_PAGES, MAX_SPLICED_BYTES};

/// Flat reference for the std natives the eval path installs: one `fn`
/// signature per entry (real parameter names where `NativeMeta` recorded
/// them), followed by its doc comment. Adts and constants print with their
/// variants/values. This is what `pair docs` and the wasm `apiDocs` surface
/// hand an agent that asks "what can this page call?".
pub fn api_reference() -> String {
    let mut vm = lina::vm::Vm::new();
    let lib = vm.install_library(|api| {
        crate::runtime::install(api, crate::runtime::Runtime::Notebook);
    });
    // Seed the thread-local name table so `Ty`'s `Display` renders adt
    // names instead of `<adt>` placeholders.
    for adt in lib.adts() {
        shared::name_adt(adt.adt_id.index(), &adt.name);
    }
    let show_ty = |ty: &Option<lina::Ty>| -> String {
        ty.as_ref().map(|t| format!(": {t}")).unwrap_or_default()
    };
    // `Ty::Anon`/`Vid` render with the internal `?mimas<…>` leak marker,
    // a doc surface should show `T`, `U`, … instead, consistent within a
    // single signature (slots are per-call: `A0` in one fn is unrelated to
    // `A0` in the next). Shared with the spec manifest (`spec.rs`).
    let generic_names = |sig: String| -> String { spec::normalize_generics(&sig) };
    let mut out = String::from("# std library reference (generated — `lit pair <file> docs`)\n");
    for adt in lib.adts() {
        let mut header = format!("\n== {} ==", adt.name);
        if !adt.module.is_empty() {
            header = format!("\n== {} ({}) ==", adt.name, adt.module.join("::"));
        }
        out.push_str(&header);
        for var in &adt.variants {
            match &var.fields {
                api::ApiVariantFields::Unit => out.push_str(&format!("\n  {}", var.name)),
                api::ApiVariantFields::Tuple(tys) => {
                    let args = tys
                        .iter()
                        .map(|t| format!("{t}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    out.push_str(&format!("\n  {}({args})", var.name));
                }
                api::ApiVariantFields::Named(fields) => {
                    let args = fields
                        .iter()
                        .map(|(n, t, _)| format!("{n}: {t}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    out.push_str(&format!("\n  {} {{ {args} }}", var.name));
                }
            }
        }
        out.push('\n');
    }
    // Natives arrive grouped by module/recv, keep that order, sort inside
    // each group so related overloads stay adjacent.
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for (_id, entry) in lib.natives() {
        let (module, sig, doc) = match entry {
            api::ApiEntry::Function(f) => {
                let params = f
                    .param_names
                    .iter()
                    .zip(&f.parameters)
                    .map(|(n, t)| format!("{n}{}", show_ty(t)))
                    .collect::<Vec<_>>()
                    .join(", ");
                let mut sig = format!("fn {}({params})", f.name);
                if let Some(ret) = &f.return_ty {
                    sig.push_str(&format!(" -> {ret}"));
                }
                (f.module.join("::"), generic_names(sig), &f.doc)
            }
            api::ApiEntry::Method(m) => {
                let params = m
                    .param_names
                    .iter()
                    .zip(&m.parameters)
                    .map(|(n, t)| format!("{n}{}", show_ty(t)))
                    .collect::<Vec<_>>()
                    .join(", ");
                let mut sig = format!("fn {}.{}({params})", m.recv_ty, m.name);
                if let Some(ret) = &m.return_ty {
                    sig.push_str(&format!(" -> {ret}"));
                }
                if m.mutates_recv {
                    sig.push_str("  // mutates");
                }
                (
                    generic_names(m.recv_ty.to_string()),
                    generic_names(sig),
                    &m.doc,
                )
            }
            api::ApiEntry::Constant(c) => {
                let sig = match &c.recv_ty {
                    Some(recv) => format!("let {recv}::{}: {}", c.name, c.ty),
                    None => format!("let {}: {}", c.name, c.ty),
                };
                (c.module.join("::"), generic_names(sig), &c.doc)
            }
        };
        if groups.last().map(|(m, _)| m != &module).unwrap_or(true) {
            groups.push((module, Vec::new()));
        }
        let mut block = format!("{sig}\n");
        if !doc.trim().is_empty() {
            for line in doc.trim().lines() {
                block.push_str(&format!("    {}\n", line.trim_end()));
            }
        }
        groups.last_mut().unwrap().1.push(block);
    }
    for (module, mut blocks) in groups {
        out.push('\n');
        // Function groups are keyed by module, method groups by receiver,
        // the empty key is the prelude either way.
        out.push_str(&format!(
            "== {} ==\n",
            if module.is_empty() {
                "prelude".to_string()
            } else if module.contains('[') {
                // a list receiver (`[[int]]`) in backticks, so a doc page
                // made from this text reads it as a type, never a `[[link]]`
                format!("`{module}`")
            } else {
                module
            }
        ));
        blocks.sort();
        for block in blocks {
            out.push_str(&block);
        }
    }
    out
}

/// Every eval-path compile gets std + `game`: pages declaring `use game`
/// (`Input`/`Ev`/`Vec2` in `tick`/`live*` signatures) must resolve in
/// checks and step sessions, not only in `Game::compile`.
///
/// `debug` keeps the optimizer's shadow copies of dissolved struct locals
/// (`Vm::compile_debug`), which a step session's frame view reads; checks
/// and live evals only run, and skip the cost.
///
/// The last few programs are kept by their text ([`KEEP_PROGRAMS`]). A
/// host runs one text more than once for one edit: the live pass, then
/// the first probe of the dependency sweep, then each message dispatch
/// and each drag state. Each of those took a whole compile (66 ms native
/// on a 1,400-line page, though the body cache had every body). A text
/// met again now loads the kept program, and the Vm it gets is the Vm a
/// compile gives ([`lina::vm::Kept`]).
// r[impl eval.compile.kept]
fn compile_page(
    source: &str,
    mem: usize,
    debug: bool,
) -> Result<lina::Vm, lina::vm::ExecuteError> {
    crate::runtime::check_modules(source, crate::runtime::Runtime::Notebook)
        .map_err(|e| lina::vm::ExecuteError(shared::Error::msg(e)))?;
    let source = crate::manifest::with_host_marks(source);
    let kept = KEPT.with_borrow_mut(|k| {
        let at = k.iter().position(|(text, dbg, _)| *dbg == debug && text == source.as_ref())?;
        let hit = k.remove(at);
        let program = hit.2.clone();
        k.insert(0, hit);
        Some(program)
    });
    if let Some(mut vm) = kept.and_then(|k| lina::vm::Vm::from_kept(&k, crate::fx::install_eval_lib)) {
        COMPILES.set((COMPILES.get().0, COMPILES.get().1 + 1));
        crate::metrics::count("page.compile.hits", 1);
        vm.set_mem_budget(mem);
        return Ok(vm);
    }
    let compile_started = web_time::Instant::now();
    let compiled = lina::vm::Vm::compile_files_kept(
        &[("<compile>", source.as_ref())],
        crate::fx::install_eval_lib,
        None,
        debug,
    );
    crate::metrics::count("page.compile.misses", 1);
    crate::metrics::time_ms("page.compile", ms_since(compile_started));
    let (mut vm, kept) = compiled?;
    COMPILES.set((COMPILES.get().0 + 1, COMPILES.get().1));
    KEPT.with_borrow_mut(|k| {
        k.insert(0, (source.into_owned(), debug, kept));
        k.truncate(KEEP_PROGRAMS);
    });
    vm.set_mem_budget(mem);
    Ok(vm)
}

/// How many compiled programs a thread keeps for [`compile_page`].
const KEEP_PROGRAMS: usize = 4;

thread_local! {
    /// `(text, debug, program)` of the last programs `compile_page`
    /// built, the last one used first.
    static KEPT: std::cell::RefCell<Vec<(String, bool, std::rc::Rc<lina::vm::Kept>)>> = const { std::cell::RefCell::new(Vec::new()) };
    /// `(compiled, loaded from a kept program)` on this thread.
    static COMPILES: std::cell::Cell<(u64, u64)> = const { std::cell::Cell::new((0, 0)) };
}

/// How many page programs this thread compiled, and how many it loaded
/// from a kept program instead: `(compiled, kept)`. For tests and benchmarks.
pub fn page_compiles() -> (u64, u64) {
    COMPILES.get()
}

/// The notebook compile a message dispatch runs (`pagemod::dispatch`).
pub(crate) fn compile_page_for_dispatch(source: &str) -> Result<lina::Vm, String> {
    compile_page(source, CheckLimits::worker().mem, false).map_err(|e| e.to_string())
}

/// Run `expr` in a fresh VM over `source` — `host::eval`'s workhorse.
/// `use` lines resolve through `resolve` (the pages `host::read`
/// already delivered), the expression lands in a `__host_eval`
/// function after the source so `graph!` and the other reflection
/// macros see every top-level declaration, and the returned [`Inspect`]
/// serializes through [`inspect_json`]. Top level runs with the check
/// bounds (`quitting` pre-set, the check op budget) so a `use game`
/// page's loop can't hang the caller. Returns the value and the ops the
/// call consumed (check.ops).
pub(crate) fn eval_expr(
    source: &str,
    expr: &str,
    resolve: &std::rc::Rc<dyn Fn(&str) -> Option<String>>,
) -> Result<(Inspect, u64), String> {
    let r2 = std::rc::Rc::clone(resolve);
    let spliced = splice_includes(source, move |n| r2(n))
        .map_err(|missing| format!("missing includes: {}", missing.join(", ")))?;
    // The eval fn goes last: `graph!` reads the top-level functions
    // above its call site, so every declaration of the page is in.
    let src = format!("{spliced}\nfn __host_eval() {{ return ({expr}); }}\n");
    let mut vm = compile_page(&src, CheckLimits::report().mem, false).map_err(|e| e.to_string())?;
    if let Some(e) = run_top_level_for_checks(&mut vm) {
        return Err(e.to_string());
    }
    let before = vm.ops_left();
    let v = vm.call_fn_inspect("__host_eval").map_err(|e| e.to_string())?;
    Ok((v, before - vm.ops_left()))
}

/// Compile `source`, then run each `check` line on its own so one
/// failure does not hide the rest.
/// If `only_line` is set, only the check on that 1-based line runs.
pub fn run_source_at(source: &str, only_line: Option<usize>) -> RunReport {
    run_filtered(source, only_line, None, &no_pages())
}

/// Run the entry chunk once so `check` bodies see the page's real
/// top-level bindings instead of cold-vm `Null`s. The same bounds
/// `live_page` relies on: `quitting` pre-set so a `use game` loop exits
/// at its first condition check, the op budget for `while true`. A
/// fault stops mid-run, leaving whatever `let`s already executed bound,
/// partial state is still better than the all-`Null` globals checks
/// used to see.
pub(crate) fn run_top_level_for_checks(vm: &mut lina::Vm) -> Option<lina::vm::Error> {
    vm.set_op_budget(CHECK_OP_BUDGET);
    game::session_request_quit(vm);
    vm.run().err()
}

/// Run checks that mention `name(`.
pub fn run_source_named(source: &str, name: &str) -> RunReport {
    run_filtered(source, None, Some(name), &no_pages())
}

/// Ops `call()` spends on a fresh vm over `source`, with the top level
/// already run (its `let`s bound, `check` bodies untouched). The op
/// counter is deterministic — same program, same count — so a probe can
/// divide runs at growing sizes into a complexity slope without the
/// noise a wall-clock carries. Requires `op-count`; without the feature
/// the counter never ticks and callers get `None`.
#[cfg(feature = "op-count")]
pub fn call_ops(source: &str, call: &str) -> Result<u64, String> {
    let mut vm = compile_page(source, CheckLimits::worker().mem, false)
        .map_err(|e| e.to_string())?;
    if let Some(e) = run_top_level_for_checks(&mut vm) {
        return Err(e.to_string());
    }
    vm.set_op_budget(u64::MAX);
    let trace = vm.fixture::<lina::vm::fixtures::Trace>();
    trace.reset_frames();
    vm.call_fn_result(call).map_err(|e| headline(&e))?;
    Ok(trace.ops_total.get())
}

pub(crate) fn run_filtered(
    source: &str,
    only_line: Option<usize>,
    only_name: Option<&str>,
    resolve: &std::rc::Rc<dyn Fn(&str) -> Option<String>>,
) -> RunReport {
    run_filtered_with(source, only_line, only_name, resolve, CheckLimits::worker())
}

/// The first line of a rendered diagnostic, for one-line report fields.
pub(crate) fn headline(e: &impl std::fmt::Display) -> String {
    let text = e.to_string();
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
        .trim_start_matches(['×', '⚠'])
        .trim()
        .to_string()
}

/// The check run: compile once, run the top level once, then run the
/// checks in source order on that one world, a global a check mutated is
/// what the next check sees (`checks_share_mutated_globals_in_order`). A
/// check that faults no longer forces a recompile: mimas unwinds the
/// faulted call, so the world the earlier checks built stays as it was
/// (it used to reset to a fresh top level after any fault, so a check's
/// result depended on whether an earlier, unrelated check had faulted).
/// Only a check that leaves the heap over its memory budget rebuilds.
pub(crate) fn run_filtered_with(
    source: &str,
    only_line: Option<usize>,
    only_name: Option<&str>,
    resolve: &std::rc::Rc<dyn Fn(&str) -> Option<String>>,
    limits: CheckLimits,
) -> RunReport {
    // A page's source is its cards joined, no final newline, and a `let`
    // at the very end of the input wants its `;` (mimas.stmt.trailing):
    // end the text with a newline so the last card's `let` compiles the
    // way it does in the live pass, which appends a sentinel line.
    let terminated;
    let source: &str = if source.ends_with('\n') {
        source
    } else {
        terminated = format!("{source}\n");
        &terminated
    };
    let mut fx_by_line: std::collections::HashMap<usize, shared::Fx> =
        std::collections::HashMap::new();
    let mut vm = match compile_page(source, limits.mem, false) {
        Err(e) => {
            return RunReport {
                compile_error: Some(e.to_string()),
                results: Vec::new(),
                compile_warnings: Vec::new(),
                fx: Vec::new(),
                top_level_error: None,
                ops: 0,
            }
        }
        Ok(vm) => vm,
    };
    // A failed check re-runs for its tape; the replay can only draw what
    // the first run drew when the stream is on record, so the run seeds
    // itself up front (`random::seed` the program runs later still
    // overwrites it for itself, and a caller that pre-seeded keeps its
    // own — `random` calls read the same values either way, the seed
    // only decides where the entropy comes from).
    // r[impl check.tape]
    let rng_seed = {
        use std::hash::{BuildHasher, Hasher};
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u64(0);
        h.finish() | 1
    };
    {
        let rng = vm.fixture::<lina::vm::fixtures::Rng>();
        if rng.state().is_none() {
            rng.seed(rng_seed);
        }
    }
    let compile_warnings = crate::diag::warnings_of(&vm);
    let fx: Vec<String> = crate::diag::fx_of(&vm)
        .iter()
        .map(|s| s.to_string())
        .collect();
    // Line (1-based) -> the `Fx` of the top-level statement starting
    // there, each `check` line's own footprint, for the yield
    // pump-check and the sandbox grade.
    {
        let lines = LineTable::new(source);
        for (_, site, f) in vm.script_segments() {
            let line = lines.line_of(site.span.start.min(source.len())) + 1;
            *fx_by_line.entry(line).or_insert_with(shared::Fx::empty) |= *f;
        }
    }
    // Ops left for the whole run: each entry gets the smaller of its own
    // budget and what is left.
    let mut total_left = limits.total_ops;
    let arm = |vm: &mut lina::Vm, total_left: u64| -> u64 {
        let b = limits.per_check_ops.min(total_left);
        vm.set_op_budget(b);
        b
    };
    let start_vm_err = |vm: &mut lina::Vm, total_left: &mut u64| -> Option<lina::vm::Error> {
        crate::sim::SimHost::set_resolver(vm, std::rc::Rc::clone(resolve));
        let b = limits.per_check_ops.min(*total_left);
        vm.set_op_budget(b);
        game::session_request_quit(vm);
        let err = vm.run().err();
        *total_left = total_left.saturating_sub(b - vm.ops_left());
        err
    };
    let start_vm = |vm: &mut lina::Vm, total_left: &mut u64| -> Option<String> {
        start_vm_err(vm, total_left).map(|e| headline(&e))
    };
    let first_err = start_vm_err(&mut vm, &mut total_left);
    let top_level_error = first_err.as_ref().map(|e| headline(e));
    // r[impl program.fault.isolate]
    // A faulting top-level statement stops only what reads its names:
    // blank it and its dependents and run the top level again. The checks
    // it took with it report why; a recompile that fails keeps the world
    // built so far.
    let mut run_src = source.to_string();
    // check line -> (the name it needs, why that name's `let` failed)
    let mut not_run: std::collections::HashMap<usize, (String, String)> =
        std::collections::HashMap::new();
    if first_err.is_some() {
        let mut at = entry_at(&mut vm, first_err.as_ref());
        let mut why = top_level_error.clone().unwrap_or_default();
        for _ in 0..isolate::MAX_RETRIES {
            let stmts = isolate::top_stmts(&run_src);
            let Some(failed) = at.iter().find_map(|a| isolate::running_at(&stmts, *a)) else {
                break;
            };
            let deps = isolate::dependents(&stmts, failed);
            let lines = LineTable::new(&run_src);
            let mut next = isolate::blank(&run_src, stmts[failed].start, stmts[failed].end);
            let mut skipped = Vec::new();
            for (j, name) in deps.iter().rev() {
                if stmts[*j].check {
                    skipped.push((lines.line_of(stmts[*j].start) + 1, (name.clone(), why.clone())));
                }
                next = isolate::blank(&next, stmts[*j].start, stmts[*j].end);
            }
            let Ok(mut vm2) = compile_page(&next, limits.mem, false) else {
                break;
            };
            let err = start_vm_err(&mut vm2, &mut total_left);
            vm = vm2;
            run_src = next;
            not_run.extend(skipped);
            if err.is_none() {
                break;
            }
            why = err.as_ref().map(|e| headline(e)).unwrap_or_default();
            at = entry_at(&mut vm, err.as_ref());
        }
    }
    // a top-level `assert!` may have recorded its operands before the
    // run faulted — drop them so they can't ride onto the first check
    let _ = vm
        .fixture::<lina::vm::fixtures::Witnesses>()
        .take();
    let mut check_list = checks::matching(source, only_line, only_name);
    // a pact's laws, checked on each impl, sit on the impl's line; a used
    // page's own impl of its own pact is that page's to check (use.laws)
    let foreign_laws = imports::foreign_law_lines(source);
    check_list.extend(
        checks::laws(source, vm.tests())
            .into_iter()
            .filter(|c| !foreign_laws.contains(&c.line))
            .filter(|c| only_line.is_none_or(|line| c.line == line))
            .filter(|c| only_name.is_none_or(|n| c.mentions(n))),
    );
    let mut results = Vec::with_capacity(check_list.len());
    // `vm` holds more than its memory budget allows and must be rebuilt.
    let mut over = false;
    // `vm` is unusable (a recompile failed); later checks report it.
    let mut broken: Option<String> = None;
    // A block check that failed while the top level ran is its own
    // entry's to report, not the first check's (lang2's C5,
    // `mimas.check.block`; the VM's `run_tests` does the same).
    let _ = vm.fixture::<lina::vm::fixtures::BlockChecks>().take_fresh();
    for check in check_list {
        // the compiler lowered `check <expr>` to a named `#[tests]` body
        let name = check.name.clone();
        let cfx = fx_by_line
            .get(&check.line)
            .copied()
            .unwrap_or_else(shared::Fx::empty);
        let fx_static = crate::diag::fx_names(cfx);
        let sandbox = cfx.fits(shared::Fx::RNG);
        // An unaudited native (`.len()`, `.push()`) taints the set to
        // `unknown()`, YIELD bit included, that's "maybe", not "reaches".
        let yields = cfx.contains(shared::Fx::YIELD) && !cfx.contains(shared::Fx::UNAUDITED);
        let fail = |check, message: String| CheckResult {
            check,
            ok: false,
            message,
            fx: fx_static.clone(),
            sandbox,
            operands: Vec::new(),
            draws: Vec::new(),
            tape: None,
            ops: 0,
            not_reached: false,
        };
        if yields {
            // Pump-check: `check` runs headless, no frame pump exists
            // here, so anything reaching `yield` can never finish. Say
            // so instead of running it into the op budget.
            results.push(fail(
                check,
                "reaches `yield` — checks run without a frame pump".into(),
            ));
            continue;
        }
        if let Some(e) = &broken {
            results.push(fail(check, e.clone()));
            continue;
        }
        if total_left == 0 {
            results.push(fail(
                check,
                "skipped — the run used all of its op budget".into(),
            ));
            continue;
        }
        if let Some((n, why)) = not_run.get(&check.line) {
            // name the cause: "whose `let` failed" alone sent a reader
            // hunting for a fault the check result never showed
            let msg = if why.is_empty() {
                format!("not run: it needs `{n}`, whose `let` failed")
            } else {
                format!("not run: it needs `{n}`, whose `let` failed: {why}")
            };
            results.push(fail(check, msg));
            continue;
        }
        if !vm.tests().contains(&name) {
            results.push(fail(check, format!("check `{name}` was not registered")));
            continue;
        }
        if over {
            over = false;
            {
                match compile_page(&run_src, limits.mem, false) {
                    Ok(fresh) => {
                        vm = fresh;
                        // the rebuilt vm reseeds the same stream start —
                        // each check's snapshot records whatever it finds
                        // anyway, the seed only keeps draws reproducible
                        let rng = vm.fixture::<lina::vm::fixtures::Rng>();
                        if rng.state().is_none() {
                            rng.seed(rng_seed);
                        }
                        start_vm(&mut vm, &mut total_left);
                        let _ = vm
                            .fixture::<lina::vm::fixtures::Witnesses>()
                            .take();
                    }
                    Err(e) => {
                        let msg = first_line(&e.to_string(), "compile");
                        broken = Some(msg.clone());
                        results.push(fail(check, msg));
                        continue;
                    }
                }
            }
        }
        // r[impl check.tape]
        // A failed sandbox check re-runs for its tape — snapshot the state
        // it will see so the rerun starts where it did. `Fx ⊆ {rng}` means
        // nothing outside the heap and the seeded stream can differ between
        // the two runs. Pass and non-sandbox checks skip the clone.
        let tape_snap = sandbox.then(|| vm.snapshot().ok()).flatten();
        let tape_rng = vm.fixture::<lina::vm::fixtures::Rng>().state();
        let budget = arm(&mut vm, total_left);
        // a block check that failed outside this call (a previous check's
        // tape replay, an operand draw) is not this check's to report
        let _ = vm.fixture::<lina::vm::fixtures::BlockChecks>().take_fresh();
        let _ = vm.fixture::<lina::vm::fixtures::BlockChecks>().take_unreached();
        let check_started = web_time::Instant::now();
        let ran = vm.call_fn_result(&name);
        // a `check` inside a block this call ran failed: the top-level
        // check fails with it, not only the block check's own line (C5)
        let block_miss = vm.fixture::<lina::vm::fixtures::BlockChecks>().take_fresh();
        // a block check's entry whose check no run reached
        // (r[impl check.block.unreached])
        let not_reached = vm.fixture::<lina::vm::fixtures::BlockChecks>().take_unreached();
        // the desugared assert records its operands into `Witnesses` just
        // before `panic` unwinds; take whatever this call left, pass or
        // fail, so a stale record can't ride onto the next check
        let witness = vm
            .fixture::<lina::vm::fixtures::Witnesses>()
            .take();
        // the check's own cost, before draws and tape replay pile theirs
        // on — r[impl check.ops]
        let check_ops = budget - vm.ops_left();
        total_left = total_left.saturating_sub(check_ops);
        over = ran.as_ref().err().is_some_and(|e| {
            e.downcast_ref::<lina::vm::LocatedRtErr>()
                .is_some_and(|l| matches!(l.kind, lina::vm::RtErr::OutOfMemory { .. }))
        });
        let mut r = match ran {
            Err(e) => fail(check, first_line(&e.to_string(), "runtime")),
            Ok(lina::vm::Captured::Bool(false)) => fail(check, "assertion failed".into()),
            Ok(lina::vm::Captured::Bool(true)) if block_miss.is_some() => {
                fail(check, format!("a check in a block it ran failed: {}", block_miss.unwrap_or_default()))
            }
            Ok(lina::vm::Captured::Bool(true)) if not_reached => CheckResult {
                check,
                ok: false,
                message: "not reached".into(),
                fx: fx_static.clone(),
                sandbox,
                operands: Vec::new(),
                draws: Vec::new(),
                tape: None,
                ops: check_ops,
                not_reached: true,
            },
            Ok(lina::vm::Captured::Bool(true)) => CheckResult {
                check,
                ok: true,
                message: "ok".into(),
                fx: fx_static.clone(),
                sandbox,
                operands: Vec::new(),
                draws: Vec::new(),
                tape: None,
                ops: check_ops,
                not_reached: false,
            },
            // a check must be exactly `true`, anything else is a bug in the
            // check, not a pass
            Ok(other) => fail(check, format!("check produced {other:?}, expected true")),
        };
        r.ops = check_ops;
        if let Some(w) = witness {
            r.operands = w.operands;
            // the stashed vals are only live in *this* vm — when the
            // check OOMed, `vm` is about to be rebuilt and every draw
            // comes back `None`
            let before = vm.ops_left();
            r.draws = w
                .vals
                .iter()
                .map(|v| operand_draw(&mut vm, v))
                .collect();
            total_left = total_left.saturating_sub(before - vm.ops_left());
        }
        // r[impl check.tape]
        // Run the failed check again on the snapshot with `Echoes` on —
        // the tape is every statement its body executed, with the value
        // each left. The tape ships only when the replay fails the same
        // way: its recorded operands must equal the first run's — a
        // divergent replay means the check wasn't as reproducible as its
        // effects promised, and a strip that disagrees with the reported
        // failure would lie. Draws run first on purpose: `restore` resets
        // the stash roots, so the witness's live handles go dead there.
        if !r.ok
            && !r.not_reached
            && r.sandbox
            && total_left > 0
            && tape_snap
                .as_ref()
                .is_some_and(|snap| vm.restore(snap).is_ok())
        {
            if let Some(state) = tape_rng {
                vm.fixture::<lina::vm::fixtures::Rng>().seed(state);
            }
            let echoes = vm.fixture::<lina::vm::fixtures::Echoes>();
            let dropped_before = echoes.dropped.get();
            echoes.on.set(true);
            let budget = arm(&mut vm, total_left);
            let ran = vm.call_fn_result(&name);
            echoes.on.set(false);
            total_left = total_left.saturating_sub(budget - vm.ops_left());
            over |= ran.as_ref().err().is_some_and(|e| {
                e.downcast_ref::<lina::vm::LocatedRtErr>()
                    .is_some_and(|l| matches!(l.kind, lina::vm::RtErr::OutOfMemory { .. }))
            });
            // the rerun records its own witness — same failure or not?
            let witness = vm
                .fixture::<lina::vm::fixtures::Witnesses>()
                .take();
            let same = match &witness {
                Some(w) => w.operands == r.operands,
                // a check faulting before its operands recorded has no
                // witness either run — the failure's kind must match
                None => {
                    r.operands.is_empty()
                        && matches!(ran, Err(_) | Ok(lina::vm::Captured::Bool(false)))
                }
            };
            let lines = same.then(|| echoes.take());
            if let Some(lines) = lines {
                let table = LineTable::new(source);
                r.tape = Some(CheckTape {
                    entries: lines
                        .into_iter()
                        .filter(|(loc, _, _)| !loc.is_synthetic())
                        .map(|(loc, text, value)| {
                            let (line, col, len) =
                                table.line_col16(source, loc.span.start(), loc.span.len());
                            TapeEntry {
                                start: loc.span.start(),
                                end: loc.span.end(),
                                line,
                                col,
                                len,
                                text,
                                value,
                            }
                        })
                        .collect(),
                    dropped: echoes.dropped.get() - dropped_before,
                });
            } else {
                let _ = echoes.take();
            }
        }
        crate::metrics::count("check.runs", 1);
        crate::metrics::time_ms("check.run", ms_since(check_started));
        results.push(r);
    }
    // a block check whose entry ran before any check reached it may have
    // been reached by a later one: ask its verdict again once every check
    // ran (r[impl check.block.unreached])
    if broken.is_none() {
        for r in results.iter_mut().filter(|r| r.not_reached) {
            let name = r.check.name.clone();
            let _ = vm.fixture::<lina::vm::fixtures::BlockChecks>().take_unreached();
            let ran = vm.call_fn_result(&name);
            if vm.fixture::<lina::vm::fixtures::BlockChecks>().take_unreached() {
                continue;
            }
            r.not_reached = false;
            match ran {
                Ok(lina::vm::Captured::Bool(true)) => {
                    r.ok = true;
                    r.message = "ok".into();
                }
                Err(e) => r.message = first_line(&e.to_string(), "runtime"),
                Ok(other) => r.message = format!("check produced {other:?}, expected true"),
            }
        }
    }
    RunReport {
        compile_error: None,
        results,
        compile_warnings,
        fx,
        top_level_error,
        // everything the run spent: top level, checks, draws, tapes
        ops: limits.total_ops.saturating_sub(total_left),
    }
}

/// Byte offset → 0-based line, by binary search over line starts, built
/// once per source so a per-op or per-print lookup costs `O(log n)`, not a
/// scan from byte 0.
#[derive(Debug, Clone, Default)]
pub struct LineTable {
    starts: Vec<usize>,
}

impl LineTable {
    pub fn new(text: &str) -> Self {
        let mut starts = vec![0];
        starts.extend(text.match_indices('\n').map(|(i, _)| i + 1));
        Self { starts }
    }

    /// The 0-based line holding byte `at` (an offset past the end lands on
    /// the last line).
    pub fn line_of(&self, at: usize) -> usize {
        self.starts.partition_point(|&s| s <= at) - 1
    }

    /// Byte offset of 0-based `line`'s start.
    pub fn start(&self, line: usize) -> usize {
        self.starts[line.min(self.starts.len() - 1)]
    }

    pub fn lines(&self) -> usize {
        self.starts.len()
    }

    /// 1-based line and 1-based column of byte `off` in `src` (the text
    /// this table was built from), plus `len` bytes from there, column
    /// and length in UTF-16 units, which is what CodeMirror counts. A
    /// byte offset would push marks right on a line with non-ASCII text.
    pub fn line_col16(&self, src: &str, off: usize, len: usize) -> (usize, usize, usize) {
        let off = floor_char(src, off);
        let line = self.line_of(off);
        let start = self.start(line).min(off);
        let col = src[start..off].encode_utf16().count() + 1;
        let end = floor_char(src, off.saturating_add(len));
        let len16 = src[off..end].encode_utf16().count();
        (line + 1, col, len16)
    }
}

/// `at` clamped to `s` and moved back to a char boundary.
fn floor_char(s: &str, at: usize) -> usize {
    let mut at = at.min(s.len());
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

/// A VM compiled from the user's source for stepping. `check` lines
/// compile in as `#[tests]` bodies but never run on the main path.
/// Level 1 (replay): an edit means a fresh compile + replay, never a
/// hot-swap, see the content-addressing roadmap.
pub struct Session {
    vm: lina::Vm,
    source: String,
    /// `source` as actually compiled, every byte
    /// offset the VM reports (`current_pos`, `FrameView::loc.span`) indexes
    /// into this. Identical to `source` today.
    body: String,
    /// Line starts of `body`, for the per-op line lookups of
    /// [`Session::run_to_lines`].
    lines: LineTable,
    pub finished: bool,
    pub steps: u64,
    pub last_events: String,
}

/// Ops a `step_line`/`step_out`/`step_frame` call may burn before giving
/// up, the same safety net the inspector's `step_line` uses (a debugger,
/// not a runtime; a `use game` loop never ends by design).
const STEP_BUDGET: u64 = 1_000_000;

/// Outcome of [`Session::run_to_lines`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunTo {
    /// The breakpoint line the session stopped on, if any.
    pub hit: Option<usize>,
    pub finished: bool,
    /// A `game::yield_frame()` boundary fired, only `run_to_lines_yield`
    /// stops for it; the host feeds the next tape input there.
    pub yielded: bool,
    /// Ops this call executed, `budget` when it bounded out.
    pub ops: u64,
}

impl Session {
    pub fn compile(source: &str) -> Result<Self, String> {
        let vm = compile_page(source, game_mem_budget(), true).map_err(|e| e.to_string())?;
        Ok(Self {
            vm,
            source: source.to_string(),
            body: source.to_string(),
            lines: LineTable::new(source),
            finished: false,
            steps: 0,
            last_events: String::new(),
        })
    }

    /// Lint warnings this session's compile carried (they live on the Vm).
    pub fn prog_diags(&self) -> Vec<crate::diag::ProgDiag> {
        crate::diag::warnings_of(&self.vm)
    }

    /// This program's inferred effect footprint, see [`RunReport::fx`].
    pub fn fx(&self) -> Vec<&'static str> {
        crate::diag::fx_of(&self.vm)
    }

    pub fn is_live(&self) -> bool {
        !self.finished
    }

    pub fn counts_overlay(&self) -> String {
        format!(
            "steps     {}\nfinished  {}\nlive      {}",
            self.steps,
            self.finished,
            self.is_live()
        )
    }

    /// One bytecode op. `Ok(true)` means the program finished.
    pub fn step(&mut self) -> Result<bool, String> {
        Ok(self.step_events()?.0)
    }

    /// [`step`] plus the op's structured events, `step_out` diffs frame
    /// depth off these instead of re-reading `frames()` every op.
    fn step_events(&mut self) -> Result<(bool, Vec<DebugEvent>), String> {
        if self.finished {
            return Ok((true, Vec::new()));
        }
        let (done, events) = self.vm.debug_step_events().map_err(|e| e.to_string())?;
        self.steps += 1;
        self.finished = done;
        self.last_events = events.iter().map(fmt_event).collect::<Vec<_>>().join(" · ");
        Ok((done, events))
    }

    /// Step until the innermost frame's source line changes or the program
    /// ends, the "next line" step, ported from the inspector's
    /// `step_line`: the starting line's byte range is computed once up
    /// front, so a long loop body that keeps returning to the same line
    /// stays O(ops). Bounded by [`STEP_BUDGET`].
    pub fn step_line(&mut self) -> Result<bool, String> {
        if self.finished {
            return Ok(true);
        }
        let start = self
            .current_pos()
            .map(|off| line_byte_range(&self.body, off));
        for _ in 0..STEP_BUDGET {
            if self.step()? {
                break;
            }
            let moved = match (&start, self.current_pos()) {
                (Some(range), Some(now)) => !range.contains(&now),
                (None, Some(_)) | (Some(_), None) => true,
                (None, None) => false,
            };
            if moved {
                break;
            }
        }
        Ok(self.finished)
    }

    /// Step until the call depth drops below where it started (the callee
    /// the debugger is sitting in returned) or the program ends. Depth is
    /// tracked off each op's `DebugEvent`s rather than re-reading
    /// `frames()`. At the top level there's nothing to step out of, so
    /// this runs to `finished` (bounded by [`STEP_BUDGET`]).
    pub fn step_out(&mut self) -> Result<bool, String> {
        if self.finished {
            return Ok(true);
        }
        let start = self.vm.frames().len();
        let mut depth = start;
        for _ in 0..STEP_BUDGET {
            let (done, events) = self.step_events()?;
            if done {
                break;
            }
            for e in &events {
                match e {
                    DebugEvent::Called { .. } => depth += 1,
                    DebugEvent::Returned { .. } => depth = depth.saturating_sub(1),
                    DebugEvent::LocalChanged { .. } => {}
                }
            }
            if depth < start {
                break;
            }
        }
        Ok(self.finished)
    }

    /// Step until `game::yield_frame()` fires (one frame of a `use game`
    /// program) or the program ends. Sources without game calls just run
    /// to `finished` (bounded by [`STEP_BUDGET`]).
    pub fn step_frame(&mut self) -> Result<bool, String> {
        if self.finished {
            return Ok(true);
        }
        game::session_clear_yield(&self.vm);
        for _ in 0..STEP_BUDGET {
            if self.step()? {
                break;
            }
            if game::session_yielded(&self.vm) {
                break;
            }
        }
        Ok(self.finished)
    }

    /// Continue until `current_pos`'s line lands on one of `lines`,
    /// breakpoint continue, or the program ends. `budget` caps the ops so
    /// a game loop (which never ends by design) returns cleanly with
    /// `hit: None`, bounding out is a normal outcome, not an error. Steps
    /// at least one op, so stopping *on* a breakpoint doesn't wedge the
    /// next continue.
    pub fn run_to_lines(&mut self, lines: &[usize], budget: u64) -> Result<RunTo, String> {
        let mut ops = 0u64;
        self.last_events.clear();
        while !self.finished && ops < budget {
            self.step_quiet()?;
            ops += 1;
            if self.finished {
                break;
            }
            // `current_pos` + the line table, not `current_line`: this runs
            // once per op, so it needs the cheap (`ip`, span) path and a
            // binary search, not a frame capture or a scan from byte 0.
            let line = self.line_at_pos();
            if line.is_some_and(|l| lines.contains(&l)) {
                return Ok(RunTo {
                    hit: line,
                    finished: false,
                    yielded: false,
                    ops,
                });
            }
        }
        Ok(RunTo {
            hit: None,
            finished: self.finished,
            yielded: false,
            ops,
        })
    }

    /// `run_to_lines` that also stops when `game::yield_frame()` fires,
    /// the host feeds the next recorded/live input exactly at the frame
    /// boundary, then resumes. Tape replay through a continue keeps
    /// inputs on the frames they were recorded for.
    pub fn run_to_lines_yield(&mut self, lines: &[usize], budget: u64) -> Result<RunTo, String> {
        game::session_clear_yield(&self.vm);
        let mut ops = 0u64;
        self.last_events.clear();
        while !self.finished && ops < budget {
            self.step_quiet()?;
            ops += 1;
            if self.finished {
                break;
            }
            if game::session_yielded(&self.vm) {
                return Ok(RunTo {
                    hit: None,
                    finished: false,
                    yielded: true,
                    ops,
                });
            }
            let line = self.line_at_pos();
            if line.is_some_and(|l| lines.contains(&l)) {
                return Ok(RunTo {
                    hit: line,
                    finished: false,
                    yielded: false,
                    ops,
                });
            }
        }
        Ok(RunTo {
            hit: None,
            finished: self.finished,
            yielded: false,
            ops,
        })
    }

    /// One op with no event diff, the run-to loops' step. `step` builds
    /// two frame captures and an event string per op, which a "continue"
    /// over millions of ops can't afford.
    fn step_quiet(&mut self) -> Result<bool, String> {
        if self.finished {
            return Ok(true);
        }
        let done = self.vm.debug_step().map_err(|e| e.to_string())?;
        self.steps += 1;
        self.finished = done;
        Ok(done)
    }

    /// The 1-based line of the current op, from the line table.
    fn line_at_pos(&mut self) -> Option<usize> {
        let off = self.current_pos()?;
        (off <= self.body.len()).then(|| self.lines.line_of(off) + 1)
    }

    pub fn frames(&mut self) -> Vec<FrameView> {
        self.vm.frames()
    }

    /// Coder-facing snapshot of the top frame: function, locals, current line.
    pub fn describe_top(&mut self) -> String {
        if self.finished {
            return format!("done after {} steps", self.steps);
        }
        let Some(top) = self.top_frame() else {
            return format!("step {} (no frame)", self.steps);
        };
        let name = frame_name(&top);
        let line = frame_line(&self.body, &top)
            .map(|n| n.to_string())
            .unwrap_or_else(|| "?".into());
        let locals = if top.locals.is_empty() {
            String::new()
        } else {
            let body = top
                .locals
                .iter()
                .map(|(n, v)| format!("{n}={v}"))
                .collect::<Vec<_>>()
                .join(" ");
            format!("  {body}")
        };
        let events = if self.last_events.is_empty() {
            String::new()
        } else {
            format!("  {}", self.last_events)
        };
        format!("step {}  {name}:{line}{locals}{events}", self.steps)
    }

    /// Multi-line inspect of the top frame, for a panel on the page.
    pub fn inspect_overlay(&mut self) -> String {
        if self.finished {
            return format!("done after {} steps", self.steps);
        }
        let mut lines = {
            let Some(top) = self.top_frame() else {
                return format!("step {} — waiting for a frame", self.steps);
            };
            let mut lines = Vec::new();
            let name = frame_name(&top);
            let loc = match frame_line(&self.body, &top) {
                Some(n) => format!("line {n}"),
                None => "line ?".into(),
            };
            lines.push(format!("step {}  {name}  {loc}", self.steps));
            if top.locals_inspect.is_empty() {
                lines.push("  (no named locals yet)".into());
            } else {
                for (n, v) in &top.locals_inspect {
                    lines.push(format!("  {n} = {}", fmt_inspect(v)));
                }
            }
            lines
        };
        let scene = self.scene_overlay();
        if !scene.is_empty() {
            lines.push(scene);
        }
        lines.join("\n")
    }

    /// `img::Draw` (or to-string fallback) for each named local in the top frame.
    pub fn scene_overlay(&mut self) -> String {
        let names: Vec<String> = {
            let Some(top) = self.top_frame() else {
                return String::new();
            };
            top.locals.iter().map(|(n, _)| n.clone()).collect()
        };
        // Each local's probe injects a `.draw` call on this session's
        // live thread, bounded by the probe budget. A fault unwinds the
        // injected frame inside mimas (`inject_call`), so stepping resumes
        // where the user left it with no snapshot of the heap.
        let depth = self.vm.depth();
        let mut lines = Vec::new();
        for name in names {
            let r = with_probe_budget(&mut self.vm, |vm| scene_draw(vm, &name));
            match r {
                Some(SceneResult::Drawn(v)) => {
                    lines.push(format!("  {name}.draw = {}", fmt_inspect(&v)));
                }
                Some(SceneResult::Fallback(s)) => {
                    lines.push(format!("  {name} ~ {s}"));
                }
                None => {}
            }
            debug_assert_eq!(self.vm.depth(), depth, "a probe left its frame behind");
        }
        lines.join("\n")
    }

    /// Source with the current line prefixed `>>> ` for the on-canvas overlay.
    pub fn source_with_highlight(&mut self) -> String {
        let line_no = self.current_line();
        number_lines(&self.source, line_no)
    }

    /// 1-based source line of the top frame, if the session is still running.
    pub fn current_line(&mut self) -> Option<usize> {
        self.current_loc().map(|(_, n)| n)
    }

    /// Function name and 1-based line of the top frame, if any.
    pub fn current_loc(&mut self) -> Option<(String, usize)> {
        let top = self.top_frame()?;
        let line = frame_line(&self.body, &top)?;
        Some((frame_name(&top).to_string(), line))
    }

    /// The source as actually compiled, the text every byte offset
    /// (`current_pos`, `FrameView::loc.span`) indexes into. Identical
    /// to the display source.
    pub fn compiled(&self) -> &str {
        &self.body
    }

    /// Byte offset of the innermost frame's active op into
    /// [`Self::compiled`], or `None` when there's no live frame, the op's
    /// span is synthetic (compiler-generated), or it isn't in the main
    /// file. Cheap enough to call once per op, unlike `frames()`, no
    /// registers are captured (see `Vm::current_position`).
    pub fn current_pos(&mut self) -> Option<usize> {
        let (_, _, loc) = self.vm.current_position()?;
        if loc.is_synthetic() || loc.file_id != 0 {
            return None;
        }
        Some(loc.span.start)
    }

    /// The call stack, entry frame first: `(function, 1-based line)`,
    /// `line` is `None` for synthetic spans.
    pub fn stack(&mut self) -> Vec<(String, Option<usize>)> {
        if self.finished {
            return Vec::new();
        }
        let frames = self.vm.frames();
        frames
            .iter()
            .map(|f| {
                (
                    f.function_name.clone().unwrap_or_else(|| "<script>".into()),
                    line_of(&self.body, f.loc.span.start),
                )
            })
            .collect()
    }

    /// The top frame's named locals as `(name, value, inspect)` triples,
    /// `value` the flat `Captured` display form, `inspect` the structural
    /// `fmt_inspect` form `inspect_overlay` shows per line.
    pub fn top_locals(&mut self) -> Vec<(String, String, String)> {
        let Some(top) = self.top_frame() else {
            return Vec::new();
        };
        top.locals
            .iter()
            .zip(top.locals_inspect.iter())
            .map(|((name, v), (_, inspect))| (name.clone(), v.to_string(), fmt_inspect(inspect)))
            .collect()
    }

    /// [`crate::resolve_for_host`] on this session's VM.
    pub fn resolve_for_host(&mut self, name: &str) -> Option<(String, Vec<LivePrim>)> {
        resolve_for_host(&mut self.vm, name)
    }

    // ----- `game` fixture (debugging a `use game` source) -----

    /// Set the `GameIo` fixture's input snapshot and append `events` to
    /// the `game::events()` queue, what `Game::feed` does, minus the
    /// `out` clear (the debugger drains via `take_out` on its own
    /// schedule). A `use game` source under this session reads the feed
    /// back through `game::input()`/`game::events()`.
    pub fn feed_input(&mut self, input: game::Input, events: Vec<game::Ev>) {
        game::session_feed(&self.vm, input, events);
    }

    /// [`DrawPrim`]s buffered since the last `take_prims`, peek, no drain.
    pub fn prims(&mut self) -> Vec<DrawPrim> {
        game::session_prims(&self.vm)
    }

    /// Drain the prim buffer, "what the world looks like now" while
    /// stepping a `use game` source.
    pub fn take_prims(&mut self) -> Vec<DrawPrim> {
        game::session_take_prims(&self.vm)
    }

    /// One-shot effects (`sfx`/`burst`/`link`/…) emitted so far, drains.
    pub fn take_out(&mut self) -> Vec<GameOut> {
        game::session_take_out(&self.vm)
    }

    /// The session's `pc → (fn, loc)` tables, see `Vm::trace_map`.
    pub fn trace_map(&self) -> Vec<lina::vm::TraceMapChunk> {
        self.vm.trace_map()
    }

    /// Drain the session's op-hit and call-edge deltas, see
    /// `Vm::trace_take`. Steps since the last drain are what gets scored.
    pub fn trace_take(&mut self) -> (Vec<u32>, Vec<u32>) {
        self.vm.trace_take()
    }

    /// See `Vm::trace_path_enable` — the ordered path recorder is off
    /// until a host that drains it turns it on.
    pub fn trace_path_enable(&mut self, on: bool) {
        self.vm.trace_path_enable(on)
    }

    /// See `Vm::trace_path_take` — the run since the last drain as an
    /// ordered jump stream.
    pub fn trace_path_take(&mut self) -> Vec<u32> {
        self.vm.trace_path_take()
    }

    /// See `Vm::trace_path_next` — the fallthrough table an expanding
    /// host needs.
    pub fn trace_path_next(&mut self) -> Vec<u32> {
        self.vm.trace_path_next()
    }

    /// Whether `game::yield_frame()` has fired since `step_frame` last
    /// cleared the flag, a `use game` session paused at a frame boundary.
    pub fn game_yielded(&mut self) -> bool {
        game::session_yielded(&self.vm)
    }

    /// Set the flag `game::quitting()` reports, the program's own loop
    /// decides what to do with it (same as `Game::request_quit`).
    pub fn request_quit(&mut self) {
        game::session_request_quit(&self.vm);
    }

    fn top_frame(&mut self) -> Option<FrameView> {
        if self.finished {
            return None;
        }
        self.vm.frames().into_iter().next_back()
    }
}

fn frame_name(top: &FrameView) -> &str {
    top.function_name.as_deref().unwrap_or("<script>")
}

fn frame_line(source: &str, top: &FrameView) -> Option<usize> {
    line_of(source, top.loc.span.start)
}

fn line_of(source: &str, byte: usize) -> Option<usize> {
    if byte > source.len() {
        return None;
    }
    Some(source[..byte].bytes().filter(|&b| b == b'\n').count() + 1)
}

/// The `[start, end)` byte range of the line containing `offset`, computed
/// once per `step_line` call (not per op) so repeated stepping through a
/// loop body stays O(ops), not O(ops × source length).
fn line_byte_range(source: &str, offset: usize) -> std::ops::Range<usize> {
    let offset = offset.min(source.len());
    let start = source[..offset].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let end = source[offset..]
        .find('\n')
        .map(|i| offset + i)
        .unwrap_or(source.len());
    start..end
}

fn number_lines(source: &str, current: Option<usize>) -> String {
    source
        .lines()
        .enumerate()
        .map(|(i, line)| {
            let n = i + 1;
            if current == Some(n) {
                format!(">>> {n:>3}  {line}")
            } else {
                format!("    {n:>3}  {line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn fmt_event(e: &DebugEvent) -> String {
    match e {
        DebugEvent::Called { function_name, .. } => {
            format!("call {}", function_name.as_deref().unwrap_or("<fn>"))
        }
        DebugEvent::Returned { .. } => "return".into(),
        DebugEvent::LocalChanged {
            name, was, value, ..
        } => match was {
            None => format!("{name}={value}"),
            Some(old) => format!("{name}:{old}→{value}"),
        },
    }
}
/// An [`Inspect`] tree as hover text. `Vec2 { x: 1, y: 2 }`, tables as
/// `<table C×R>`, depth-capped. The wasm layer ships these next to the
/// JSON env so the host can show a value without a running session.
pub fn fmt_inspect(v: &Inspect) -> String {
    fmt_inspect_at(v, 0)
}

/// Marshal an [`Inspect`] tree to plain JSON, for hosts that show a
/// value without a running session — check operands in `runChecks`/
/// `host::report`, env values, echoes. Representable values map to
/// their natural JSON; the rest come back tagged. `{"$opaque": kind}`
/// for values JSON can't express, `{"$raised": msg}` for a raised
/// return, `{"$float": "nan"|"inf"|"-inf"}` for non-finite floats,
/// `{"$dec": digits}` for a `dec` a JSON number would round.
/// Render a `Template` `Inspect::Instance` as interleaved static text + hole values.
fn render_template_inspect<F>(fields: &[(String, Inspect)], mut fmt_hole: F) -> Option<String>
where
    F: FnMut(&Inspect) -> String,
{
    let strings = match fields.iter().find(|(k, _)| k == "strings")?.1 {
        Inspect::Array(ref xs) => xs,
        _ => return None,
    };
    let holes = match fields.iter().find(|(k, _)| k == "holes")?.1 {
        Inspect::Array(ref xs) => xs,
        _ => return None,
    };
    let mut out = String::new();
    for (i, s) in strings.iter().enumerate() {
        if let Inspect::Str(txt) = s {
            out.push_str(txt);
        }
        if let Some(Inspect::Instance { fields: hf, .. }) = holes.get(i) {
            if let Some((_, val)) = hf.iter().find(|(k, _)| k == "value") {
                match val {
                    Inspect::Str(sv) => out.push_str(sv),
                    other => out.push_str(&fmt_hole(other)),
                }
            }
        }
    }
    Some(out)
}

pub fn inspect_json(v: &Inspect) -> serde_json::Value {
    use serde_json::json;
    /// The shortest list of numbers that crosses as a bulk feed. A
    /// shorter one is small content and stays text.
    const BULK_LIST_MIN: usize = 1024;
    match v {
        Inspect::Null => json!(null),
        Inspect::Bool(b) => json!(b),
        Inspect::Int(i) => json!(i),
        Inspect::Float(f) if f.is_finite() => json!(f),
        Inspect::Float(f) => json!({
            "$float": if f.is_nan() { "nan" } else if *f < 0.0 { "-inf" } else { "inf" },
        }),
        // a `dec` keeps its digits: a JSON number would round through a JS double
        Inspect::Dec(d) => json!({ "$dec": d }),
        Inspect::Str(s) => json!(s),
        // A long packed list is bulk data already: copy its numbers once
        // into the feed's f64 bytes (what a JSON number is to the host),
        // never through one JSON value per element. A float list with a
        // non-finite member keeps the text form, whose `$float` tags a
        // number cannot carry.
        // r[impl page.bulk.list]
        Inspect::Ints(xs) if xs.len() >= BULK_LIST_MIN && bulk::is_open() => {
            let mut bytes = Vec::with_capacity(xs.len() * 8);
            for x in xs.iter() {
                bytes.extend_from_slice(&(*x as f64).to_le_bytes());
            }
            match bulk::put(bulk::Elem::F64, bytes.into()) {
                Some(i) => json!({ "$bulk": i }),
                None => json!(xs.iter().copied().collect::<Vec<_>>()),
            }
        }
        Inspect::Floats(xs)
            if xs.len() >= BULK_LIST_MIN && bulk::is_open() && xs.iter().all(|x| x.is_finite()) =>
        {
            let mut bytes = Vec::with_capacity(xs.len() * 8);
            for x in xs.iter() {
                bytes.extend_from_slice(&x.to_le_bytes());
            }
            match bulk::put(bulk::Elem::F64, bytes.into()) {
                Some(i) => json!({ "$bulk": i }),
                None => json!(xs.iter().map(|x| inspect_json(&Inspect::Float(*x))).collect::<Vec<_>>()),
            }
        }
        Inspect::Ints(xs) => json!(xs.iter().copied().collect::<Vec<_>>()),
        Inspect::Floats(xs) => json!(xs
            .iter()
            .map(|x| inspect_json(&Inspect::Float(*x)))
            .collect::<Vec<_>>()),
        // A long boxed list of numbers is bulk data. When the caller asked for
        // bulk feeds it goes out as one, `f64` elements (what a JSON
        // number is to the host), and the JSON holds `{"$bulk": index}`
        // in its place. A list with a non-finite float keeps the text
        // form, whose `$float` tags a number cannot carry.
        // r[impl page.bulk.list]
        Inspect::Array(xs) if xs.len() >= BULK_LIST_MIN && bulk::is_open() => {
            let mut bytes = Vec::with_capacity(xs.len() * 8);
            let all = xs.iter().all(|x| {
                let n = match x {
                    Inspect::Int(i) => *i as f64,
                    Inspect::Float(f) if f.is_finite() => *f,
                    _ => return false,
                };
                bytes.extend_from_slice(&n.to_le_bytes());
                true
            });
            match all.then(|| bulk::put(bulk::Elem::F64, bytes.into())).flatten() {
                Some(i) => json!({ "$bulk": i }),
                None => json!(xs.iter().map(inspect_json).collect::<Vec<_>>()),
            }
        }
        Inspect::Array(xs) => json!(xs.iter().map(inspect_json).collect::<Vec<_>>()),
        Inspect::Dict(entries) => serde_json::Value::Object(
            entries
                .iter()
                .map(|(k, v)| (k.clone(), inspect_json(v)))
                .collect(),
        ),
        Inspect::Instance {
            type_name, fields, ..
        } if type_name == "Template" => {
            let strings = fields
                .iter()
                .find(|(k, _)| k == "strings")
                .map(|(_, v)| inspect_json(v))
                .unwrap_or_else(|| json!([]));
            let holes = fields
                .iter()
                .find(|(k, _)| k == "holes")
                .map(|(_, v)| inspect_json(v))
                .unwrap_or_else(|| json!([]));
            json!({ "$template": { "strings": strings, "holes": holes } })
        }
        Inspect::Instance { fields, .. } => serde_json::Value::Object(
            fields
                .iter()
                .map(|(k, v)| (k.clone(), inspect_json(v)))
                .collect(),
        ),
        Inspect::Table {
            cols,
            rows,
            dropped,
        } => json!({
            "cols": cols,
            "rows": rows
                .iter()
                .map(|r| r.iter().map(inspect_json).collect::<Vec<_>>())
                .collect::<Vec<_>>(),
            "dropped": dropped,
        }),
        Inspect::Raised(msg) => json!({ "$raised": inspect_json(msg) }),
        Inspect::Fn(_) => json!({ "$opaque": "fn" }),
        Inspect::Cycle => json!({ "$opaque": "cycle" }),
        Inspect::Other => json!({ "$opaque": "value" }),
    }
}

/// [`LivePrim`]s as the `LiveSpec` JSON a host's vector layer reads —
/// [`game::prim_json`] per prim plus the producing node's label, the
/// same shape `prim_spec` emits. Check operand `draws` serialize
/// through this.
pub fn live_prims_json(prims: &[LivePrim]) -> serde_json::Value {
    let mut specs: Vec<serde_json::Value> = prims
        .iter()
        .map(|lp| {
            let mut j = game::prim_json(&lp.prim);
            j["node"] = serde_json::json!(lp.node);
            j
        })
        .collect();
    stamp_tfs(&mut specs);
    serde_json::Value::Array(specs)
}

/// Post-pass over serialized prim specs: every spec a `tf` bracket
/// covers gains `transform`, its covering matrices composed (outer
/// first). `tf` heads stay in the array — `poke.n` ranges index the
/// stream — so hosts read the per-spec matrix and never track scopes.
/// `x' = a·x + c·y + e`, `y' = b·x + d·y + f`, the canvas's order.
// r[impl game.scene.tf]
pub fn stamp_tfs(specs: &mut [serde_json::Value]) {
    // (exclusive end index, composed matrix) — deepest last.
    let mut tfs: Vec<(usize, [f64; 6])> = Vec::new();
    for (i, s) in specs.iter_mut().enumerate() {
        while tfs.last().is_some_and(|(end, _)| i >= *end) {
            tfs.pop();
        }
        let cur = tfs.last().map(|(_, m)| *m);
        if s["kind"] == "tf" {
            let m: [f64; 6] = serde_json::from_value(s["m"].clone())
                .unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
            let m = cur.map(|c| mat_mul(c, m)).unwrap_or(m);
            let n = s["n"].as_u64().unwrap_or(0) as usize;
            tfs.push((i + n + 1, m));
        } else if let Some(m) = cur {
            s["transform"] = serde_json::json!(m);
        }
    }
}

/// The error note a `raise`d scene reports: a `str` payload reads raw,
/// anything else gets its `Inspect` render, `raise` carries any value now,
/// and the host never holds the bare `Val` outside the arena.
fn raised_note(v: &Inspect) -> String {
    match v {
        Inspect::Raised(inner) => match **inner {
            Inspect::Str(ref s) => s.clone(),
            _ => fmt_inspect_at(inner, 0),
        },
        _ => "raised".into(),
    }
}

/// A list of this many items or fewer always prints whole, as it did
/// before long lists were cut.
const LONG_LIST_ITEMS: usize = 64;
/// A longer list prints items until its text passes this many bytes,
/// more than the 400 characters a host shows of a value.
const LONG_LIST_TEXT: usize = 512;

/// Fold `v` into the running FNV-1a hash `h`: the digest a long list's
/// text ends with, so two lists that differ past the head print
/// different text.
fn inspect_digest(v: &Inspect, h: &mut u64) {
    fn word(h: &mut u64, x: u64) {
        *h = (*h ^ x).wrapping_mul(0x0000_0100_0000_01b3);
    }
    fn text(h: &mut u64, s: &str) {
        word(h, s.len() as u64);
        for b in s.bytes() {
            word(h, b as u64);
        }
    }
    match v {
        Inspect::Null => word(h, 1),
        Inspect::Bool(b) => word(h, 2 + *b as u64),
        Inspect::Int(i) => word(h, *i as u64),
        Inspect::Float(f) => word(h, f.to_bits()),
        Inspect::Dec(s) | Inspect::Str(s) => text(h, s),
        Inspect::Array(xs) => {
            word(h, xs.len() as u64);
            for x in xs {
                inspect_digest(x, h);
            }
        }
        Inspect::Ints(xs) => {
            word(h, xs.len() as u64);
            for x in xs.iter() {
                word(h, *x as u64);
            }
        }
        Inspect::Floats(xs) => {
            word(h, xs.len() as u64);
            for x in xs.iter() {
                word(h, x.to_bits());
            }
        }
        Inspect::Dict(fields) | Inspect::Instance { fields, .. } => {
            for (k, x) in fields {
                text(h, k);
                inspect_digest(x, h);
            }
        }
        Inspect::Raised(x) => inspect_digest(x, h),
        Inspect::Table { rows, .. } => {
            for x in rows.iter().flatten() {
                inspect_digest(x, h);
            }
        }
        Inspect::Fn(_) | Inspect::Other | Inspect::Cycle => word(h, 7),
    }
}

/// The exact list text `fmt_inspect_at` writes, over scalar items boxed
/// one at a time. Packed lists use this so their text — including the
/// long-list cut and digest — is byte-identical to the boxed form.
fn fmt_scalar_list(len: usize, xs: impl Iterator<Item = Inspect>, depth: usize) -> String {
    if len > LONG_LIST_ITEMS {
        let mut inner = String::new();
        let mut shown = 0;
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        for v in xs {
            if inner.len() < LONG_LIST_TEXT {
                if shown > 0 {
                    inner.push_str(", ");
                }
                inner.push_str(&fmt_inspect_at(&v, depth + 1));
                shown += 1;
            } else {
                inspect_digest(&v, &mut h);
            }
        }
        if shown == len {
            return format!("[{inner}]");
        }
        return format!("[{inner}, … {} more, digest {:08x}]", len - shown, (h ^ (h >> 32)) as u32);
    }
    let inner = xs.map(|v| fmt_inspect_at(&v, depth + 1)).collect::<Vec<_>>().join(", ");
    format!("[{inner}]")
}

fn fmt_inspect_at(v: &Inspect, depth: usize) -> String {
    if depth > MAX_INSPECT_DEPTH {
        return "…".into();
    }
    match v {
        Inspect::Null => "null".into(),
        Inspect::Bool(b) => b.to_string(),
        Inspect::Int(i) => i.to_string(),
        Inspect::Float(f) => shared::float_text(*f),
        Inspect::Dec(d) => d.clone(),
        Inspect::Str(s) => format!("{s:?}"),
        Inspect::Ints(xs) => fmt_scalar_list(xs.len(), xs.iter().map(|&x| Inspect::Int(x)), depth),
        Inspect::Floats(xs) => fmt_scalar_list(xs.len(), xs.iter().map(|&x| Inspect::Float(x)), depth),
        // A long list is bulk data, and its text is for a reader: write the
        // head, then how many more and a digest of them. A host shows the
        // first 400 characters of a value and compares the whole text to
        // tell that a value changed, so the head keeps what is shown and
        // the digest keeps the comparison exact. A raster's 65,536 pixels
        // were 650 KB of this text on every pass.
        // r[impl page.bulk.value-text]
        Inspect::Array(xs) if xs.len() > LONG_LIST_ITEMS => {
            let mut inner = String::new();
            let mut shown = 0;
            for v in xs {
                if inner.len() >= LONG_LIST_TEXT {
                    break;
                }
                if shown > 0 {
                    inner.push_str(", ");
                }
                inner.push_str(&fmt_inspect_at(v, depth + 1));
                shown += 1;
            }
            if shown == xs.len() {
                return format!("[{inner}]");
            }
            let mut h = 0xcbf2_9ce4_8422_2325u64;
            for v in &xs[shown..] {
                inspect_digest(v, &mut h);
            }
            format!("[{inner}, … {} more, digest {:08x}]", xs.len() - shown, (h ^ (h >> 32)) as u32)
        }
        Inspect::Array(xs) => {
            let inner = xs
                .iter()
                .map(|v| fmt_inspect_at(v, depth + 1))
                .collect::<Vec<_>>()
                .join(", ");
            format!("[{inner}]")
        }
        Inspect::Dict(pairs) => {
            let inner = pairs
                .iter()
                .map(|(k, v)| format!("{k}: {}", fmt_inspect_at(v, depth + 1)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{{{inner}}}")
        }
        Inspect::Instance {
            type_name, fields, ..
        } => {
            if type_name == "Template" {
                if let Some(rendered) =
                    render_template_inspect(fields, |x| fmt_inspect_at(x, depth + 1))
                {
                    return rendered;
                }
            }
            let inner = fields
                .iter()
                .map(|(k, v)| format!("{k}: {}", fmt_inspect_at(v, depth + 1)))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{type_name} {{ {inner} }}")
        }
        Inspect::Fn(_) => "<fn>".into(),
        Inspect::Raised(s) => format!("raised {}", fmt_inspect_at(s, depth + 1)),
        Inspect::Table {
            cols,
            rows,
            dropped,
        } => {
            let more = if *dropped > 0 {
                format!(" (+{dropped})")
            } else {
                String::new()
            };
            format!("<table {}×{}{}>", cols.len(), rows.len(), more)
        }
        Inspect::Other => "<other>".into(),
        Inspect::Cycle => "<cycle>".into(),
    }
}

/// The method key a host call goes through for `pact`'s `method`. A type
/// that has its own `method` beside an `impl pact` keeps the pact's
/// member under `method@pact` (mimas C3), and the host contract is the
/// pact's: `Some(that key)` when any type in the program holds one, so
/// the caller tries it first and falls back to the plain name (a type
/// with the method and no impl, or the one pact method under its own
/// name). `None` costs nothing more than today's by-name call.
// r[impl page.host-pacts.dispatch]
pub(crate) fn pact_key(vm: &lina::Vm, pact: &str, method: &str) -> Option<String> {
    let key = format!("{method}@{pact}");
    vm.root().types.values().any(|t| t.methods.contains_key(&key)).then_some(key)
}

/// `name`'s `draw` for a picture, through the `Draw` pact first
/// ([`pact_key`]), then by name.
pub(crate) fn scene_draw(vm: &mut lina::Vm, name: &str) -> Option<SceneResult> {
    if let Some(key) = pact_key(vm, "Draw", "draw") {
        // `resolve_draw`: this try wants a drawing only, and must not
        // write the value's text to throw it away
        if let Some(v) = vm.resolve_draw(name, &key) {
            return Some(SceneResult::Drawn(v));
        }
    }
    vm.resolve_for_scene(name, "draw")
}

/// [`scene_draw`] for a caller that wants the drawing and nothing else:
/// `None` when the value does not draw itself. The value's text, the
/// fallback a hover shows, is never written.
fn scene_drawn(vm: &mut lina::Vm, name: &str) -> Option<Inspect> {
    if let Some(key) = pact_key(vm, "Draw", "draw") {
        if let Some(v) = vm.resolve_draw(name, &key) {
            return Some(v);
        }
    }
    vm.resolve_draw(name, "draw")
}

/// `name`'s `draw` ([`scene_draw`]) with the `game::` prims the call
/// pushed, as a picture's first prims: they draw under the picture it
/// returns, the rule a `live_*` fn follows (`page.scene.live-prims`), so
/// a helper that paints with `game::` works from a `draw` method too.
/// `None` when the value did not draw itself.
// r[impl page.scene.draw-prims]
pub(crate) fn draw_with_prims(vm: &mut lina::Vm, name: &str) -> Option<(Inspect, Vec<LivePrim>)> {
    // whatever an earlier call left behind is not this picture's
    game::session_take_prims(vm);
    let drawn = scene_drawn(vm, name);
    let under: Vec<LivePrim> = game::session_take_prims(vm)
        .into_iter()
        .map(|prim| LivePrim { prim, node: name.to_string() })
        .collect();
    drawn.map(|v| (v, under))
}

/// `resolve_for_scene(name, "draw")` rendered for a host hover/inspect
/// view: `Some((inspect_text, draw_prims))` when `name` is a live
/// top-level local, `draw_prims` is non-empty only when the value
/// drew itself via its `draw` method (`SceneResult::Drawn`, walked
/// into [`DrawPrim`]s like `live_draws`). Works on any VM whose entry
/// frame is live, a paused [`Session`], a mid-loop [`game::Game`], or
/// either one `finished` (the entry frame is kept for post-mortem
/// inspection).
pub(crate) fn resolve_for_host(vm: &mut lina::Vm, name: &str) -> Option<(String, Vec<LivePrim>)> {
    // `resolve_for_scene` injects a `.draw` call on the local's value; a
    // faulting draw (its own loop hitting the probe budget, say) is
    // unwound by mimas's `inject_call`, so the inspected thread keeps its
    // depth, no heap snapshot needed per probe.
    let depth = vm.depth();
    let out = with_probe_budget(vm, |vm| match scene_draw(vm, name) {
        Some(SceneResult::Drawn(v)) => {
            let mut prims = Vec::new();
            walk_image(&v, 0.0, 0.0, &mut prims);
            Some((fmt_inspect(&v), prims))
        }
        Some(SceneResult::Fallback(s)) => {
            let g = vm.locals_graph(Some(&[name]));
            Some((
                s,
                autodiagram::diagram(&g, name, Some(&std::collections::HashSet::new())),
            ))
        }
        // no text form (a cyclic `prev`/`next` list won't `display`) -- the
        // cycle-safe inspect still has one, and the picture shows the loop
        None => vm.local_inspect(name).map(|i| {
            let g = vm.locals_graph(Some(&[name]));
            (
                fmt_inspect(&i),
                autodiagram::diagram(&g, name, Some(&std::collections::HashSet::new())),
            )
        }),
    });
    debug_assert_eq!(vm.depth(), depth, "a probe left its frame behind");
    out
}

/// One captured check operand drawn through its own `draw` — the
/// example's picture for the host that opens a failing check, under the
/// probe budget like any other injected call. `None` when the value
/// isn't an instance, has no `draw`, its `draw` faulted or drew nothing.
fn operand_draw(vm: &mut lina::Vm, stashed: &lina::vm::Stashed) -> Option<Vec<LivePrim>> {
    let depth = vm.depth();
    let out = with_probe_budget(vm, |vm| {
        let pact = pact_key(vm, "Draw", "draw")
            .and_then(|k| match vm.call_method_on_stashed(stashed, &k) {
                Some(SceneResult::Drawn(v)) => Some(SceneResult::Drawn(v)),
                _ => None,
            });
        match pact.or_else(|| vm.call_method_on_stashed(stashed, "draw")) {
            Some(SceneResult::Drawn(v)) => {
                let mut prims = Vec::new();
                walk_image(&v, 0.0, 0.0, &mut prims);
                if prims.is_empty() { None } else { Some(prims) }
            }
            _ => None,
        }
    });
    debug_assert_eq!(vm.depth(), depth, "an operand draw left its frame behind");
    out
}

/// A top-level binding's picture for the env pass: the value's own
/// `.draw` scene when its type implements one (the debugger's hover
/// protocol, `impl Draw` or an inherent `fn draw(self)`), else the
/// generic boxes-and-arrows diagram. Returns the prims plus whether the
/// picture shows unasked: a `draw` impl is an explicit opt-in; on the
/// diagram path the struct-holding rule decides.
/// `known` is the binding's [`Inspect`] snapshot when the caller has just
/// taken one (the env pass has every binding's): the picture reads it
/// in place of two snapshots of its own, which for a list of pixels are
/// two more copies of the list. The env pass shows a value once: a list
/// that an earlier `let` also holds is a [`Inspect::Cycle`] mark the
/// second time (`let px = ..` then `let pic = [raster(.., px)]`). A
/// snapshot with such a mark is not the whole value, so it is not used.
pub(crate) fn binding_picture(
    vm: &mut lina::Vm,
    name: &str,
    open: &std::collections::HashSet<String>,
    known: Option<&Inspect>,
) -> (Vec<LivePrim>, bool) {
    use std::borrow::Cow;
    let known = known.filter(|v| !has_cycle_mark(v));
    fn snapshot<'a>(vm: &mut lina::Vm, name: &str, known: Option<&'a Inspect>) -> Option<Cow<'a, Inspect>> {
        match known {
            Some(v) => Some(Cow::Borrowed(v)),
            None => vm.local_inspect(name).map(Cow::Owned),
        }
    }
    // Same probe discipline as `resolve_for_host`: the `.draw` call is
    // injected onto the live thread under the probe budget; mimas unwinds
    // a faulting one.
    let depth = vm.depth();
    let out = with_probe_budget(vm, |vm| {
        if let Some((v, mut prims)) = draw_with_prims(vm, name) {
            walk_image(&v, 0.0, 0.0, &mut prims);
            // An impl that draws nothing (or non-image data) still falls
            // back to the diagram, the pin should show *something*.
            if !prims.is_empty() {
                return (prims, true);
            }
        }
        // r[impl program.picture.shape]
        // A value that already is a picture needs no `draw`: a canvas
        // (`w`, `h`, and `children` that each carry a string `kind`) or a
        // table view (`kind = "table"` with `rows`).
        if let Some(v) = snapshot(vm, name, known).filter(|v| picture_shaped(v)) {
            let mut prims = Vec::new();
            walk_image(&v, 0.0, 0.0, &mut prims);
            if !prims.is_empty() {
                return (prims, true);
            }
        }
        if let Some(prims) = pat_grid(vm, name, known) {
            return (prims, true);
        }
        if let Some(prims) = opp_toggle(vm, name, known) {
            return (prims, true);
        }
        let g = vm.locals_graph(Some(&[name]));
        // r[impl program.picture.elements]
        let pictures = element_pictures(vm, name, &g);
        if !pictures.is_empty() {
            return (
                autodiagram::diagram_with(&g, name, Some(open), &pictures),
                true,
            );
        }
        // r[impl program.picture.scene]
        // A list of scene nodes (the `[Img]` a `live_` returns) is the
        // picture itself: the walk draws it. A list of plain structs
        // walks to nothing or only `Opaque` forwards, so it still
        // reaches the boxes-and-arrows diagram below.
        // Only scene nodes count: an `Img`, or a node with a string
        // `kind`. A user's own `Shape::Circle` is data, not `Img::Circle`.
        if let Some(v) =
            snapshot(vm, name, known).filter(|v| matches!(&**v, Inspect::Array(items) if items.iter().all(scene_node)))
        {
            let mut prims = Vec::new();
            walk_image(&v, 0.0, 0.0, &mut prims);
            if prims
                .iter()
                .any(|p| !matches!(p.prim, DrawPrim::Opaque { .. }))
            {
                return (prims, true);
            }
        }
        let auto = g
            .objs
            .iter()
            .any(|o| matches!(o, lina::vm::Obj::Instance { fields, .. } if !fields.is_empty()));
        (autodiagram::diagram(&g, name, Some(open)), auto)
    });
    debug_assert_eq!(vm.depth(), depth, "a probe left its frame behind");
    out
}

/// Whether a snapshot holds an [`Inspect::Cycle`] mark anywhere: a value
/// it shows only by reference to an earlier showing.
fn has_cycle_mark(v: &Inspect) -> bool {
    match v {
        Inspect::Cycle => true,
        Inspect::Array(xs) => xs.iter().any(has_cycle_mark),
        Inspect::Dict(fields) | Inspect::Instance { fields, .. } => fields.iter().any(|(_, x)| has_cycle_mark(x)),
        Inspect::Raised(x) => has_cycle_mark(x),
        Inspect::Table { rows, .. } => rows.iter().flatten().any(has_cycle_mark),
        _ => false,
    }
}

/// Whether a bound value is already a picture: a canvas, an instance
/// with numeric `w` and `h` and a `children` list whose items each have a
/// string `kind`, a table view, `kind = "table"` with `rows`, or a
/// `GpuView`, `kind = "gpu"` with its JSON `text`. A
/// struct merely *named* `Rect` or `Text` doesn't count: the shape has to
/// carry the scene's own fields.
/// A value the scene walk draws as itself: an `Img` variant, a node
/// with a string `kind`, or a list of them.
fn scene_node(v: &Inspect) -> bool {
    match v {
        Inspect::Array(items) => items.iter().all(scene_node),
        Inspect::Dict(fields) => field(fields, "kind").and_then(str_of).is_some(),
        Inspect::Instance {
            type_name, fields, ..
        } => {
            type_name == "Img"
                || type_name.starts_with("Img::")
                || field(fields, "kind").and_then(str_of).is_some()
        }
        _ => false,
    }
}

fn picture_shaped(v: &Inspect) -> bool {
    let Inspect::Instance { fields, .. } = v else {
        return false;
    };
    match field(fields, "kind").and_then(str_of) {
        Some("table") => return matches!(field(fields, "rows"), Some(Inspect::Array(_))),
        // r[impl program.picture.gpu]
        // a `GpuView`: the host runs its JSON `text` on WebGPU
        Some("gpu") => {
            return field(fields, "text")
                .and_then(str_of)
                .is_some_and(|t| !t.is_empty())
        }
        _ => {}
    }
    let sized =
        field(fields, "w").and_then(num).is_some() && field(fields, "h").and_then(num).is_some();
    let Some(Inspect::Array(kids)) = field(fields, "children") else {
        return false;
    };
    sized
        && kids.iter().all(|k| match k {
            Inspect::Instance { fields, .. } => field(fields, "kind").and_then(str_of).is_some(),
            _ => false,
        })
}

/// A list binding's elements that draw themselves, each scene keyed by
/// its element's graph id for [`autodiagram::diagram_with`], so a
/// `[Card]` keeps its index boxes with a face in each. Empty unless `name`
/// holds a list whose elements have a `draw`. A `Poke` region is dropped:
/// the cell is a picture of the element, not the element's own surface.
fn element_pictures(
    vm: &mut lina::Vm,
    name: &str,
    g: &lina::vm::HeapGraph,
) -> std::collections::HashMap<u32, autodiagram::Picture> {
    use lina::vm::{Obj, Slot};
    let mut out = std::collections::HashMap::new();
    // through the `Draw` pact first, by name for the elements it misses
    let mut scenes = match pact_key(vm, "Draw", "draw") {
        Some(k) => vm.resolve_elems_for_scene(name, &k).unwrap_or_default(),
        None => Vec::new(),
    };
    let Some(plain) = vm.resolve_elems_for_scene(name, "draw") else {
        return out;
    };
    for (i, s) in plain {
        if !scenes.iter().any(|(j, _)| *j == i) {
            scenes.push((i, s));
        }
    }
    if scenes.is_empty() {
        return out;
    }
    let Some((_, Slot::Ref(root))) = g.roots.iter().find(|(n, _)| n == name) else {
        return out;
    };
    let Obj::Array {
        items,
        more,
        gap_at,
    } = &g.objs[*root as usize]
    else {
        return out;
    };
    for (i, s) in items.iter().enumerate() {
        let Slot::Ref(r) = s else { continue };
        let real = if *more > 0 && i >= *gap_at {
            i + more
        } else {
            i
        };
        let Some((_, scene)) = scenes.iter().find(|(j, _)| *j == real) else {
            continue;
        };
        let [x, y, w, h] = walk_bounds(scene);
        if w <= 0.0 && h <= 0.0 {
            continue;
        }
        let mut prims = Vec::new();
        walk_image(scene, -x, -y, &mut prims);
        retain_scoped(&mut prims, |p| !matches!(p.prim, DrawPrim::Poke { .. }));
        out.insert(*r, autodiagram::Picture { w, h, prims });
    }
    out
}

/// The two ends of an opp-typed binding (`opp Sky { Sun, Moon }`, the
/// built-in `Size`, …) that has no `draw` of its own: `(here, there)`,
/// the current end's variant path and the other's. `None` unless the
/// value is a field-less variant whose `inv` returns a field-less variant
/// of the same type, which is what an opp is.
fn opp_ends(vm: &mut lina::Vm, name: &str, known: Option<&Inspect>) -> Option<(String, String)> {
    use lina::vm::{Inspect, SceneResult};
    // The caller's snapshot answers first. An opp's value is a bool or a
    // variant with no fields; anything else (a list of pixels, a struct
    // with fields) is not one, and the checks below would write its
    // whole text twice to find that out.
    match known {
        Some(Inspect::Bool(b)) => return Some((b.to_string(), (!b).to_string())),
        Some(Inspect::Instance { fields, .. }) if fields.is_empty() => {}
        Some(_) => return None,
        None => {}
    }
    // r[impl lina.opp.glyph]
    // `bool` is the first opp: a bool `let` is a switch between `false`
    // and `true` (its prelude glyphs ✗ and ✓ come from `bool_glyph`)
    if known.is_none() {
        if let Some(Inspect::Bool(b)) = vm.local_inspect(name) {
            return Some((b.to_string(), (!b).to_string()));
        }
    }
    // no method by this name: the fallback is the value's printed form
    let Some(SceneResult::Fallback(here)) = vm.resolve_for_scene(name, "\u{0}") else {
        return None;
    };
    let Some(SceneResult::Drawn(Inspect::Instance {
        type_name: there,
        fields,
        ..
    })) = vm.resolve_for_scene(name, "inv")
    else {
        return None;
    };
    let (ty, a) = here.rsplit_once("::")?;
    let (ty2, b) = there.rsplit_once("::")?;
    (fields.is_empty() && ty == ty2 && a != b).then(|| (here.clone(), there.clone()))
}

// r[impl program.opp-switch]
/// An opp binding's picture: a two-position switch, both ends labelled
/// and the current one lit, in a `Poke` region a click flips
/// (`respond_source` calls `inv` when the type has no `respond`). The
/// ends sit in sorted order so a flip moves the light, not the labels.
fn opp_toggle(vm: &mut lina::Vm, name: &str, known: Option<&Inspect>) -> Option<Vec<LivePrim>> {
    let (here, there) = opp_ends(vm, name, known)?;
    let label = |p: &str| p.rsplit_once("::").map_or(p, |(_, v)| v).to_string();
    let (cur, other) = (label(&here), label(&there));
    // r[impl lina.opp.glyph]
    // the ends sit in name order (so a flip moves the light, not the
    // labels) but read by their glyphs when the opp has them
    let glyph = |vm: &mut lina::Vm, chain: &[&str]| match vm.resolve_chain(name, chain) {
        Some(Inspect::Str(g)) if !g.is_empty() => Some(g),
        _ => None,
    };
    let bool_glyph = |end: &str| match end {
        "true" => Some("✓".to_string()),
        "false" => Some("✗".to_string()),
        _ => None,
    };
    let cur_g = bool_glyph(&cur)
        .or_else(|| glyph(vm, &["glyph"]))
        .unwrap_or_else(|| cur.clone());
    let other_g = bool_glyph(&other)
        .or_else(|| glyph(vm, &["inv", "glyph"]))
        .unwrap_or_else(|| other.clone());
    let on_left = cur <= other;
    let (l, r) = if on_left {
        (cur_g, other_g)
    } else {
        (other_g, cur_g)
    };
    let width = |s: &str| s.chars().count().max(2);
    let seg = 16.0 + 8.0 * width(&l).max(width(&r)) as f64;
    let (x, y, h) = (8.0, 8.0, 26.0);
    let lit = [0x22, 0xd3, 0xee, 0xcc];
    let ink = [0xe2, 0xe8, 0xf0, 0xff];
    let dim = [0x94, 0xa3, 0xb8, 0xff];
    let edge = [0x47, 0x55, 0x69, 0xff];
    let mut out = Vec::new();
    let mut push = |prim| {
        out.push(LivePrim {
            prim,
            node: "opp".into(),
        })
    };
    push(DrawPrim::Rect {
        x,
        y,
        w: 2.0 * seg,
        h,
        fill: None,
        stroke: Some((edge, 1.0)),
        hatch: None,
    });
    push(DrawPrim::Rect {
        x: if on_left { x } else { x + seg },
        y,
        w: seg,
        h,
        fill: Some(lit),
        stroke: None,
        hatch: None,
    });
    for (i, text) in [l, r].into_iter().enumerate() {
        let lit_here = (i == 0) == on_left;
        push(DrawPrim::Text {
            x: x + seg * (i as f64 + 0.5),
            y: y + h * 0.68,
            text,
            size: 14.0,
            fill: Some(if lit_here { ink } else { dim }),
            align: Some("center".into()),
            weight: None,
            family: None,
            stretch: None,
        });
    }
    push(DrawPrim::Poke {
        x,
        y,
        w: 2.0 * seg,
        h,
        on: "opp".into(),
        n: 0,
    });
    Some(out)
}

/// The pattern string a `Pat`-typed binding expanded from, when it has
/// one that parses as mini-notation. `None` for any other binding, a
/// score (`music::pattern`), or a pattern built without a spec.
fn pat_spec(vm: &mut lina::Vm, name: &str, known: Option<&Inspect>) -> Option<String> {
    let owned;
    let value = match known {
        Some(v) => v,
        None => {
            owned = vm.local_inspect(name)?;
            &owned
        }
    };
    let Inspect::Instance {
        type_name, fields, ..
    } = value
    else {
        return None;
    };
    if type_name != "Pat" {
        return None;
    };
    let spec = fields.iter().find_map(|(n, v)| match (n.as_str(), v) {
        ("spec", Inspect::Str(s)) if !s.trim().is_empty() => Some(s.clone()),
        _ => None,
    })?;
    crate::pat::expand_str(&spec).ok().map(|_| spec)
}

/// The grid's column/row model of a pattern string: the top-level steps
/// (char spans + text) and the distinct plain tokens among them, in
/// first-appearance order (`~` is a rest, never a row; a bracketed step
/// is a column with no row of its own).
fn pat_steps(spec: &str) -> (Vec<(usize, usize, String)>, Vec<String>) {
    let chars: Vec<char> = spec.chars().collect();
    let items: Vec<(usize, usize, String)> = crate::pat::top_items(spec)
        .into_iter()
        .map(|(a, b)| (a, b, chars[a..b].iter().collect()))
        .collect();
    let mut rows: Vec<String> = Vec::new();
    for (_, _, t) in &items {
        if t != "~" && !t.starts_with(['[', '<']) && !rows.contains(t) {
            rows.push(t.clone());
        }
    }
    (items, rows)
}

// r[impl pat.grid]
/// A `Pat` binding's picture: a step grid over its pattern string, one
/// column per top-level step, one row per distinct token, the lit cell
/// the step's token. Every cell is a `Poke` region keyed `s{i}:{tok}`
/// (click: set that step to the token, or back to a rest), and `+`/`−`
/// after the last column append or drop a step. Edits splice the
/// literal in the source (see [`pat_step`] and [`respond_source`]), so
/// a running loop picks them up and the `let` keeps its combinator
/// chain. A bracketed step draws as a dim column, it's edited in text.
fn pat_grid(vm: &mut lina::Vm, name: &str, known: Option<&Inspect>) -> Option<Vec<LivePrim>> {
    let spec = pat_spec(vm, name, known)?;
    let (items, rows) = pat_steps(&spec);
    if items.is_empty() {
        return None;
    }
    let lit = [0x22, 0xd3, 0xee, 0xcc];
    let ink = [0xe2, 0xe8, 0xf0, 0xff];
    let dim = [0x94, 0xa3, 0xb8, 0xff];
    let edge = [0x47, 0x55, 0x69, 0xff];
    let well = [0x1e, 0x29, 0x3b, 0xff];
    let (cell, gap, x0, y0) = (20.0, 3.0, 8.0, 8.0);
    let label_w = 10.0 + 7.0 * rows.iter().map(|r| r.chars().count()).max().unwrap_or(1) as f64;
    let col_x = |i: usize| x0 + label_w + i as f64 * (cell + gap);
    let row_y = |r: usize| y0 + r as f64 * (cell + gap);
    let grid_h = rows.len().max(1) as f64 * (cell + gap) - gap;
    let mut out = Vec::new();
    let mut push = |prim| {
        out.push(LivePrim {
            prim,
            node: "pat".into(),
        })
    };
    for (r, row) in rows.iter().enumerate() {
        push(DrawPrim::Text {
            x: x0,
            y: row_y(r) + cell * 0.72,
            text: row.clone(),
            size: 12.0,
            fill: Some(dim),
            align: None,
            weight: None,
            family: None,
            stretch: None,
        });
    }
    for (i, (_, _, item)) in items.iter().enumerate() {
        let group = item.starts_with(['[', '<']);
        for (r, row) in rows.iter().enumerate() {
            let on = item == row;
            push(DrawPrim::Rect {
                x: col_x(i),
                y: row_y(r),
                w: cell,
                h: cell,
                fill: Some(if on { lit } else { well }),
                stroke: Some((edge, 1.0)),
                hatch: None,
            });
            if !group {
                push(DrawPrim::Poke {
                    x: col_x(i),
                    y: row_y(r),
                    w: cell,
                    h: cell,
                    on: format!("s{i}:{row}"),
                    n: 0,
                });
            }
        }
        if group {
            // a nested step: shown, not clickable, edit it in the text
            push(DrawPrim::Rect {
                x: col_x(i),
                y: y0,
                w: cell,
                h: grid_h,
                fill: Some(edge),
                stroke: None,
                hatch: None,
            });
            push(DrawPrim::Text {
                x: col_x(i) + cell / 2.0,
                y: y0 + grid_h / 2.0 + 4.0,
                text: "[]".into(),
                size: 10.0,
                fill: Some(dim),
                align: Some("center".into()),
                weight: None,
                family: None,
                stretch: None,
            });
        }
    }
    // `+` / `−` after the last column
    let bx = col_x(items.len()) + 4.0;
    for (k, (glyph, key)) in [("+", "add"), ("−", "drop")].into_iter().enumerate() {
        let x = bx + k as f64 * (cell + gap);
        // filled like a cell: the pin sits on the page's paper, where
        // ink-coloured glyphs on no fill would vanish
        push(DrawPrim::Rect {
            x,
            y: y0,
            w: cell,
            h: cell,
            fill: Some(well),
            stroke: Some((edge, 1.0)),
            hatch: None,
        });
        push(DrawPrim::Text {
            x: x + cell / 2.0,
            y: y0 + cell * 0.72,
            text: glyph.into(),
            size: 13.0,
            fill: Some(ink),
            align: Some("center".into()),
            weight: None,
            family: None,
            stretch: None,
        });
        push(DrawPrim::Poke {
            x,
            y: y0,
            w: cell,
            h: cell,
            on: key.into(),
            n: 0,
        });
    }
    Some(out)
}

/// The pattern string after a grid gesture: `s{i}:{tok}` sets step `i`
/// to `tok` (or to `~` when it already is `tok`), `add` appends a rest,
/// `drop` removes the last step (never the only one). `None` for a key
/// the grid didn't make or a step index past the end.
pub(crate) fn pat_step(spec: &str, on: &str) -> Option<String> {
    let chars: Vec<char> = spec.chars().collect();
    let items = crate::pat::top_items(spec);
    let text = |a: usize, b: usize| -> String { chars[a..b].iter().collect() };
    match on {
        "add" => Some(match items.last() {
            Some(&(_, b)) => format!("{} ~{}", text(0, b), text(b, chars.len())),
            None => "~".into(),
        }),
        "drop" => {
            if items.len() < 2 {
                return None;
            }
            let (_, prev_end) = items[items.len() - 2];
            let (_, last_end) = items[items.len() - 1];
            Some(format!(
                "{}{}",
                text(0, prev_end),
                text(last_end, chars.len())
            ))
        }
        _ => {
            let rest = on.strip_prefix('s')?;
            let (i, tok) = rest.split_once(':')?;
            let i: usize = i.parse().ok()?;
            let &(a, b) = items.get(i)?;
            let cur = text(a, b);
            let new = if cur == tok { "~" } else { tok };
            Some(format!("{}{new}{}", text(0, a), text(b, chars.len())))
        }
    }
}

// ── Respond (livelit write-back) ────────────────────────────────────────
//
// The interactive half of the env pictures: an `Img::Poke` node marks a
// region of what a binding's `draw` painted; a pointer event on it calls
// the binding's `respond(self, ev)` on a fresh vm, and the returned
// value is written back into `source` as a literal, the same "computed
// value bakes to data" gesture as flatten. `respond_source` is the whole
// loop: recompile, run top-level bindings, inject the call, repr the
// result, and say where in `source` it lands.

/// What [`respond_source`] hands the host: `text` replaces
/// `source[span.0..span.1]` (byte offsets, the wasm layer converts to
/// the host's char units).
#[derive(Debug, Clone, PartialEq)]
pub struct RespondOut {
    pub text: String,
    pub span: (usize, usize),
    /// One-shot effects the gesture emitted (sound, particles, host asks).
    /// They are edge events like a game frame's `out`, not part of the
    /// literal write-back.
    pub fx: Vec<GameOut>,
}

// r[impl program.livelit]
// r[impl program.livelit.literal]
/// A pointer event on a `Poke` region of `name`'s picture: recompile
/// `source` (same bounds as [`live_page`]), work out the new value, and
/// return the text to write plus the span of `source` it replaces.
///
/// The write-back is an edit to a *literal*, never a silent flatten:
/// - a `Pat` binding's grid gesture (`s{i}:{tok}`, `add`, `drop`)
///   rewrites the pattern string where it sits in the `let`, the
///   combinator chain around it stays;
/// - a type with `respond(self, ev)` (or an opp's `inv`) returns a new
///   value, which replaces the `let`'s RHS when that RHS is already a
///   literal;
/// - a computed RHS (`deal(deck(), 5)`) is refused with a note, unless
///   `fields` carries `bake = true` (the host's shift-click), the
///   explicit flatten that bakes the value to data on purpose.
/// Errors are honest strings, no `respond`, a value that won't
/// literal, or a binding that isn't a plain `let name = …`.
// r[impl program.livelit.fx]
pub fn respond_source(
    source: &str,
    name: &str,
    fields: &[(String, ArgVal)],
) -> Result<RespondOut, String> {
    let on = fields.iter().find_map(|(k, v)| match (k.as_str(), v) {
        ("on", ArgVal::Str(s)) => Some(s.as_str()),
        _ => None,
    });
    let bake = fields
        .iter()
        .any(|(k, v)| k == "bake" && matches!(v, ArgVal::Bool(true)));
    let (span, literal) = let_rhs(source, name)
        .ok_or_else(|| format!("`{name}` isn't a plain `let {name} = …` to write back to"))?;
    let rhs = &source[span.0..span.1];

    // `respond(self, ev: LitEv)`: the event is a Nina literal in a tail
    // statement (its `kind` a `Gesture` variant, which the VM's scalar
    // field bag cannot build), run in the page's own namespace the way a
    // drag asks its `drag`, in the same env the live picture was drawn
    // in. Through the `Respond` pact when a type keeps its own `respond`
    // beside the impl ([`pact_key`]). A tail that does not compile means
    // no `respond`: the pattern grid and the opp switch below may answer.
    // r[impl program.livelit.gesture]
    // r[impl page.host-pacts.dispatch]
    const RESP: &str = "__lit_respond";
    let ev = drag::lit_ev_source(fields, None);
    if let Ok(mut run) = env_vm_tail(source, &format!("\nlet {RESP} = {name}.respond({ev})\n"), true) {
        if pact_key(&run.0, "Respond", "respond").is_some() {
            if let Ok(via) = env_vm_tail(source, &format!("\nlet {RESP} = Respond::respond({name}, {ev})\n"), true) {
                run = via;
            }
        }
        let (mut tvm, _, prints) = run;
        // literal form: a value shared inside the answer spells out per alias
        let v = match tvm.local_inspect_literal(RESP, 1_000_000) {
            Some(v) => v,
            None => {
                let why = prints.iter().map(|p| p.text.lines().next().unwrap_or("")).find(|t| !t.is_empty());
                return Err(format!("`{name}.respond` failed: {}", why.unwrap_or("no value")));
            }
        };
        // each field's unit, so `x = 10.0px` goes back and the card compiles
        let units = field_units(&mut tvm, RESP);
        let mut out = respond_out(name, rhs, span, literal, bake, &v, &units)?;
        out.fx = game::session_take_out(&tvm);
        return Ok(out);
    }

    // No `respond` to call. A top-level fault doesn't stop what follows:
    // bindings the entry did reach still answer, and one it didn't
    // honestly reports "no respond" below.
    let (mut vm, _body, _entry_fault) = env_vm(source, true)?;

    // A pattern binding: the grid edits its string in place.
    if let (Some(on), Some(spec)) = (on, with_probe_budget(&mut vm, |vm| pat_spec(vm, name, None))) {
        if let Some(new) = pat_step(&spec, on) {
            let lit = repr_str(&spec);
            let hits: Vec<usize> = rhs.match_indices(&lit).map(|(i, _)| i).collect();
            return match hits.as_slice() {
                [i] => Ok(RespondOut {
                    text: repr_str(&new).trim_matches('"').to_string(),
                    span: (span.0 + i + 1, span.0 + i + lit.len() - 1),
                    fx: Vec::new(),
                }),
                [] => Err(format!(
                    "`{name}`'s pattern string isn't written in its `let` — edit it where it is"
                )),
                _ => Err(format!(
                    "`{name}`'s `let` spells that pattern string more than once — edit it by hand"
                )),
            };
        }
    }

    let fields: Vec<(&str, ArgVal)> = fields
        .iter()
        .map(|(k, v)| (k.as_str(), v.clone()))
        .collect();
    let out = with_probe_budget(&mut vm, |vm| {
        vm.resolve_for_call(name, "respond", &fields).or_else(|| {
            // an opp with no `respond` of its own: a click on its switch flips it
            let flip = fields
                .iter()
                .any(|(k, v)| *k == "on" && matches!(v, ArgVal::Str(s) if s == "opp"));
            if !flip || opp_ends(vm, name, None).is_none() {
                return None;
            }
            if let Some(Inspect::Bool(b)) = vm.local_inspect(name) {
                return Some(Inspect::Bool(!b));
            }
            match vm.resolve_for_scene(name, "inv") {
                Some(lina::vm::SceneResult::Drawn(v)) => Some(v),
                _ => None,
            }
        })
    });
    let v = out.ok_or_else(|| format!("`{name}` has no `respond(self, ev)` to call"))?;
    respond_out(name, rhs, span, literal, bake, &v, &FieldUnits::new())
}

/// `respond`'s answer as the literal to write over the `let`'s RHS, or
/// the refusal for a computed binding without a bake.
fn respond_out(name: &str, rhs: &str, span: (usize, usize), literal: bool, bake: bool, v: &Inspect, units: &FieldUnits) -> Result<RespondOut, String> {
    let text = repr_units(v, units)
        .ok_or_else(|| format!("`{name}.respond` returned a value with no literal form: {v:?}"))?;
    if !literal && !bake {
        let shown: String = rhs.chars().take(40).collect();
        let shown = if shown.len() < rhs.len() {
            format!("{shown}…")
        } else {
            shown
        };
        return Err(format!(
            "`{name}` is computed (`{shown}`) — a click would bake it to data; shift-click to flatten it"
        ));
    }
    Ok(RespondOut { text, span, fx: Vec::new() })
}

/// `name`'s `let` RHS as a `[start, end)` byte span in `source` plus
/// whether that RHS is already a literal, the text `respond_source`
/// may replace outright. `None` unless a top-level `let name = …`
/// statement binds `name` directly; a destructure, a `const`, or a
/// binding inside a fn isn't a rewrite target. The AST walk is exact,
/// `let x = f() else d` hands back just `f()`, and a `: Ty` annotation
/// costs nothing.
pub(crate) fn let_rhs(source: &str, name: &str) -> Option<((usize, usize), bool)> {
    let (ast, _) =
        parse::Parser::new_extending(parse::lex::Lexer::new(source, 0, "<respond>".into()))
            .into_ast();
    let env = ConstEnv::of(&ast);
    for stmt in ast.stmts() {
        let parse::StmtKind::Let(let_) = stmt.kind() else {
            continue;
        };
        let parse::components::PatKind::Ident(ident) = let_.left.kind() else {
            continue;
        };
        if ident.lexeme == name {
            let span = let_.right.location().span;
            return Some((
                (span.start, span.end),
                is_literal_expr(&let_.right, &env, 0),
            ));
        }
    }
    None
}

/// The names top-level `let NAME = …` statements bind, straight off the AST, the
/// bindings a page shows pictures for. The entry frame also holds the locals of
/// top-level blocks and loops (`let flags = { let armenia = …; … }` binds
/// `armenia` in the same frame); those are working names, not the page's values.
/// r[impl program.picture]
fn top_let_names(source: &str) -> std::collections::HashSet<String> {
    let (ast, _) =
        parse::Parser::new_extending(parse::lex::Lexer::new(source, 0, "<env>".into())).into_ast();
    ast.stmts()
        .iter()
        .filter_map(|stmt| match stmt.kind() {
            parse::StmtKind::Let(let_) => match let_.left.kind() {
                parse::components::PatKind::Ident(ident) => Some(ident.lexeme.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// The program's top-level `fn`s and `const`s by name, what
/// [`is_literal_expr`] looks through to call a name constant-evaluable.
struct ConstEnv<'a> {
    fns: std::collections::HashMap<&'a str, &'a parse::Expr>,
    consts: std::collections::HashMap<&'a str, &'a parse::Expr>,
}

impl<'a> ConstEnv<'a> {
    fn of(ast: &'a parse::Ast) -> Self {
        let mut fns = std::collections::HashMap::new();
        let mut consts = std::collections::HashMap::new();
        for stmt in ast.stmts() {
            let parse::StmtKind::Item(item) = stmt.kind() else {
                continue;
            };
            match item.kind() {
                parse::ItemKind::Function(f) => {
                    fns.insert(f.name.lexeme.as_str(), &f.body);
                }
                parse::ItemKind::Const(c) => {
                    if let parse::components::PatKind::Ident(id) = c.left.kind() {
                        consts.insert(id.lexeme.as_str(), &c.right);
                    }
                }
                _ => {}
            }
        }
        Self { fns, consts }
    }
}

/// How many named definitions a data check follows before it gives up
/// (`fn a() { b() }`, `fn b() { c() }`, …, or a cycle).
const CONST_DEPTH: usize = 8;

/// Whether `e` is data as written: a scalar, a container or struct
/// literal of literals, a negated number, a variant path
/// (`Suit::Spades`), a tagged literal (`pat"…"`), a constructor call
/// whose arguments are all data (`odds("evil", "good", 5.0, 95.0)` is a
/// dial spelled through its constructor, respelling it as the struct
/// it builds loses only sugar), or a name that is constant-evaluable
/// as written: a `const`, or a call of a `fn` whose body is itself data
/// by this rule with data arguments (`kmap(demo_bits())` where
/// `demo_bits` returns a literal table, baking it loses only the
/// name). A call that computes (`deal(deck(), 5)`: `deck()` builds its
/// cards through `deck_art("")`) is computed: replacing it with its
/// value would throw the program away. The constructor exemption is
/// for the right-hand side as written; a fn body reached through a
/// name gets no such benefit of the doubt.
fn is_literal_expr(e: &parse::Expr, env: &ConstEnv, depth: usize) -> bool {
    use parse::{Access, ExprKind, Literal};
    let data = |x: &parse::Expr| is_literal_expr(x, env, depth);
    match e.kind() {
        ExprKind::Literal(l) => match l {
            Literal::Array(xs) | Literal::Tuple(xs) => xs.iter().all(data),
            Literal::Record(fs) => fs.iter().all(|(_, v)| data(v)),
            Literal::Struct(st) => st.fields.iter().all(|(_, v)| data(v)),
            _ => true,
        },
        ExprKind::Unary(u) => matches!(u.right.kind(), ExprKind::Literal(_)),
        ExprKind::Access(Access::DoubleColon { .. }) => true,
        ExprKind::Grouping(g) => data(&g.inner),
        ExprKind::Ident(id) => {
            depth < CONST_DEPTH
                && env
                    .consts
                    .get(id.lexeme.as_str())
                    .is_some_and(|v| is_literal_expr(v, env, depth + 1))
        }
        ExprKind::Call(c) => {
            if !c.arguments.iter().all(|a| data(&a.value)) {
                return false;
            }
            // the constructor exemption (a call on data is data) holds
            // for the `let`'s own right-hand side only; a name it reaches
            // through must be a constant as written, or `deck()` whose
            // body is `deck_art("")` would read as data
            if !c.arguments.is_empty() && depth == 0 {
                return true;
            }
            depth < CONST_DEPTH
                && c.left
                    .as_ident()
                    .and_then(|id| env.fns.get(id.lexeme.as_str()))
                    .is_some_and(|body| const_body(body, env, depth + 1))
        }
        _ => false,
    }
}

/// A fn body that is data as written: a block of no statements yielding
/// data, or a bare data expression.
fn const_body(body: &parse::Expr, env: &ConstEnv, depth: usize) -> bool {
    match body.kind() {
        parse::ExprKind::Block(b) => {
            b.body.is_empty()
                && b.yielded_expr
                    .as_ref()
                    .is_some_and(|y| is_literal_expr(y, env, depth))
        }
        _ => is_literal_expr(body, env, depth),
    }
}

/// Each struct field's declared unit, keyed `(type, field)`: what a
/// write-back needs to spell `x = 10.0px` where [`Inspect`] holds a bare
/// float. Read off the heap graph of `local` (the graph's fields carry
/// their declared dimension through `?` and `[..]`), so it covers the
/// types that value holds.
pub type FieldUnits = std::collections::HashMap<(String, String), shared::units::Dim>;

// r[impl program.livelit.literal.units]
pub(crate) fn field_units(vm: &mut lina::Vm, local: &str) -> FieldUnits {
    let mut out = FieldUnits::new();
    for obj in vm.locals_graph(Some(&[local])).objs {
        if let lina::vm::Obj::Instance { type_name, fields, .. } = obj {
            for f in fields {
                if let Some(d) = f.dim.filter(|d| !d.is_none() && *d != shared::units::INDEX) {
                    out.insert((type_name.clone(), f.name), d);
                }
            }
        }
    }
    out
}

/// The unit suffix a literal of dimension `d` takes: its coherent name
/// with the axis left off (an untagged literal adopts its slot's axis),
/// when that name lexes as a suffix (`px`, `sheet`, `px/s`, `m^2`).
fn unit_suffix(d: shared::units::Dim) -> Option<String> {
    let name = d.bare().name();
    let part = |p: &str| {
        let (u, e) = p.split_once('^').unwrap_or((p, ""));
        !u.is_empty()
            && u.chars().all(|c| c.is_ascii_alphabetic())
            && e.trim_start_matches('-').chars().all(|c| c.is_ascii_digit())
    };
    name.split('/').all(part).then_some(name)
}

/// A value as a Mimas literal, the text `respond` writes back into a
/// `let`'s RHS. `None` is an honest refusal: fns, closures, cycles,
/// raised values, native payloads (dataframes, tensors), non-finite
/// floats, and dicts whose keys can't spell as idents, the binding
/// stays computed rather than baking a lie.
pub fn repr(v: &Inspect) -> Option<String> {
    repr_units(v, &FieldUnits::new())
}

/// [`repr`] with each field's unit from `units` ([`field_units`]): a
/// float in a `px` field writes as `10.0px`, so the card compiles again.
/// Struct fields write as `name = value`, the corpus style
/// (`mimas.struct.shorthand` spells `Goal { ids = ids }`); a dict's
/// entries keep `key: value`, the dict literal's own form. A float is
/// the shortest decimal that reads back to the same value.
pub fn repr_units(v: &Inspect, units: &FieldUnits) -> Option<String> {
    repr_in(v, units, None)
}

fn repr_in(v: &Inspect, units: &FieldUnits, dim: Option<shared::units::Dim>) -> Option<String> {
    match v {
        Inspect::Null => Some("null".into()),
        Inspect::Bool(b) => Some(b.to_string()),
        Inspect::Int(i) => Some(i.to_string()),
        // a `dec` written back as `0.30` would read as a float outside a `dec` slot
        Inspect::Dec(_) => None,
        Inspect::Float(f) if f.is_finite() => {
            // always spell with a point. `1` would bake as an `int`;
            // `{:?}` is Rust's shortest round-trip form
            let s = format!("{f:?}");
            let s = if s.contains(['.', 'e', 'E']) { s } else { format!("{s}.0") };
            Some(match dim.and_then(unit_suffix) {
                Some(u) => format!("{s}{u}"),
                None => s,
            })
        }
        Inspect::Float(_) => None,
        Inspect::Str(s) => Some(repr_str(s)),
        // a list field's unit is each item's
        Inspect::Array(items) => Some(format!(
            "[{}]",
            items
                .iter()
                .map(|i| repr_in(i, units, dim))
                .collect::<Option<Vec<_>>>()?
                .join(", ")
        )),
        Inspect::Ints(items) => Some(format!(
            "[{}]",
            items
                .iter()
                .map(|&x| repr_in(&Inspect::Int(x), units, dim))
                .collect::<Option<Vec<_>>>()?
                .join(", ")
        )),
        Inspect::Floats(items) => Some(format!(
            "[{}]",
            items
                .iter()
                .map(|&x| repr_in(&Inspect::Float(x), units, dim))
                .collect::<Option<Vec<_>>>()?
                .join(", ")
        )),
        Inspect::Dict(entries) => {
            if entries.is_empty() {
                return Some("dict::new()".into());
            }
            let parts: Option<Vec<String>> = entries
                .iter()
                .map(|(k, v)| {
                    let v = repr_in(v, units, dim)?;
                    is_ident(k).then(|| format!("{k}: {v}"))
                })
                .collect();
            Some(format!("{{ {} }}", parts?.join(", ")))
        }
        Inspect::Instance {
            type_name, fields, ..
        } => {
            if type_name == "Pat" {
                if let Some(lit) = pat_literal(fields) {
                    return Some(lit);
                }
            }
            let is_tuple = !fields.is_empty()
                && fields
                    .iter()
                    .enumerate()
                    .all(|(i, (n, _))| n == &i.to_string());
            let parts: Option<Vec<String>> = fields
                .iter()
                .map(|(n, v)| {
                    let d = units.get(&(type_name.clone(), n.clone())).copied();
                    let v = repr_in(v, units, d)?;
                    (is_tuple || is_ident(n)).then(|| if is_tuple { v } else { format!("{n} = {v}") })
                })
                .collect();
            let parts = parts?;
            Some(if is_tuple {
                format!("{}({})", type_name, parts.join(", "))
            } else if parts.is_empty() && type_name.contains("::") {
                // a unit variant spells as its bare path
                type_name.clone()
            } else {
                format!("{} {{ {} }}", type_name, parts.join(", "))
            })
        }
        Inspect::Table { .. }
        | Inspect::Fn(_)
        | Inspect::Raised(_)
        | Inspect::Other
        | Inspect::Cycle => None,
    }
}

// r[impl pat.literal.roundtrip]
/// A `Pat` as the tagged literal it came from, `pat"…"`, when its haps
/// are exactly that string's expansion (no combinator touched a time, a
/// token or a control field). Anything else has no short spelling and
/// falls through to the struct literal, haps and all.
fn pat_literal(fields: &[(String, Inspect)]) -> Option<String> {
    let field = |n: &str| fields.iter().find(|(k, _)| k == n).map(|(_, v)| v);
    let Some(Inspect::Str(spec)) = field("spec") else {
        return None;
    };
    let Some(Inspect::Float(period)) = field("period") else {
        return None;
    };
    let Some(Inspect::Array(haps)) = field("haps") else {
        return None;
    };
    let (per, want) = crate::pat::expand_str(spec).ok()?;
    if per as f64 != *period || want.len() != haps.len() {
        return None;
    }
    for (h, w) in haps.iter().zip(&want) {
        let Inspect::Instance { fields, .. } = h else {
            return None;
        };
        let f = |n: &str| fields.iter().find(|(k, _)| k == n).map(|(_, v)| v);
        let num = |n: &str| match f(n) {
            Some(Inspect::Float(x)) => Some(*x),
            Some(Inspect::Int(x)) => Some(*x as f64),
            _ => None,
        };
        let text = |n: &str| match f(n) {
            Some(Inspect::Str(x)) => Some(x.as_str()),
            _ => None,
        };
        let same = num("t") == Some(w.start)
            && num("len") == Some(w.len)
            && text("tok") == Some(w.tok.as_str())
            && text("tag") == Some("")
            && text("col") == Some("")
            && ["attack", "decay", "sustain", "release", "room"]
                .iter()
                .all(|n| num(n) == Some(0.0));
        if !same {
            return None;
        }
    }
    Some(format!("pat{}", repr_str(spec)))
}

/// `s` as a Mimas string literal, the inverse of the lexer's escapes.
pub(crate) fn repr_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => {
                out.push_str(&format!("\\u{{{:x}}}", c as u32))
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Mimas ident shape, dict keys and field names literal only as idents.
fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_alphabetic() || c == '_' => chars.all(|c| c.is_alphanumeric() || c == '_'),
        _ => false,
    }
}
/// Branches and loops are a language-level refusal, not a host rewrite.
pub fn dataflow_overlay(source: &str, name: &str) -> Result<String, String> {
    Ok(dataflow_with_counts(source, name)?.0)
}

pub fn dataflow_counts_overlay(source: &str, name: &str) -> Result<String, String> {
    Ok(dataflow_with_counts(source, name)?.1)
}

pub fn dataflow_with_counts(source: &str, name: &str) -> Result<(String, String), String> {
    let g = dataflow_graph(source, name)?;
    Ok((format_dataflow(&g), dataflow_counts(&g)))
}

fn dataflow_graph(source: &str, name: &str) -> Result<lina::vm::DataflowGraph, String> {
    lina::Vm::function_dataflow(&[("page", source)], lina::library::std, name)
        .map_err(|e| e.to_string())
}

fn dataflow_counts(g: &lina::vm::DataflowGraph) -> String {
    format!(
        "fn        {}\nnodes     {}\nwires     {}",
        g.function_name,
        g.nodes.len(),
        g.edges.len()
    )
}

// ── Live draws ─────────────────────────────────────────────────────────────
//
// A page's `live`/`live_*` fns return image trees the host composites onto a
// Darkly vector layer, the "live voids" of the literate environment. A node
// is a struct (or enum variant) whose *type name* is the kind, the last
// `::` segment, lowercased, or a dict carrying `kind = "…"`:
//
//   struct Rect { x: float, y: float, w: float, h: float, fill: str }
//   fn live() -> Rect { Rect { x = 10.0, y = 20.0, w = 100.0, h = 50.0, fill = "#2e8" } }
//
//   enum Img {
//       Rect { x: float, y: float, w: float, h: float, fill: str },
//       Text { x: float, y: float, text: str, size: float, fill: str },
//   }
//
// Kinds: `rect`, `ellipse`/`circle`, `line` (x2/y2 endpoints), `path`/`poly`
// (`points` = [[x,y],…], `closed` draws a polygon), `text`
// (text/size), `prose`/`typst`/`doc` (`text` is Typst markup, `w` is the
// wrap width, the host rasterizes it to an image object),
// `group`/`at`-carrying nodes with `children`. Any node may
// carry `at = [dx, dy]` to translate itself and its children; a bare array
// is a group (homogeneous, so nest through a shared `Img` enum to mix
// kinds, the seeded `img` page ships one, `use "img";`, along with the
// `Draw` pact the debugger's hover-draw calls). Colors:
// "#rgb"/"#rrggbb"/"#rrggbbaa" strings, [r,g,b,(a)] arrays
// (0..1 floats; >1 means 0..255), or 0xrrggbb ints.

/// A bitmap's bytes, shared: a prim clones in many places (the scoped
/// retain, the inspector's node list, a frame's replay), and a clone
/// here copies a pointer. The bytes never change after the walk made
/// them. `Debug` prints the length only, so a prim dump stays a line.
#[derive(Clone, PartialEq, Default)]
pub struct Pixels(pub std::sync::Arc<[u8]>);

impl std::fmt::Debug for Pixels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pixels({} bytes)", self.0.len())
    }
}

impl From<Vec<u8>> for Pixels {
    fn from(v: Vec<u8>) -> Self {
        Pixels(v.into())
    }
}

impl std::ops::Deref for Pixels {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        &self.0
    }
}

impl serde::Serialize for Pixels {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        self.0.as_ref().serialize(s)
    }
}

impl<'de> serde::Deserialize<'de> for Pixels {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Vec::<u8>::deserialize(d).map(Pixels::from)
    }
}

/// The most pixels one `Img::Raster` may hold (2048 x 2048). A packed
/// inspect snapshot is one machine word a pixel; with the VM's own store,
/// the RGBA bytes and their feed copy, the transient cost stays in the
/// same tens of megabytes the boxed 1024 x 1024 cap already allowed.
pub const MAX_RASTER_PIXELS: usize = 1 << 22;

/// A vector hatch inside a filled shape. `angle` is radians, clockwise in
/// the scene's y-down plane; `spacing` and `width` are plane units. Absent
/// colour falls back to the shape's stroke, then fill; `dash` is
/// `(dash, gap)`, and `cross` adds a second pass at +90°.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HatchFill {
    pub angle: f64,
    pub spacing: f64,
    pub width: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 4]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dash: Option<(f64, f64)>,
    #[serde(default)]
    pub cross: bool,
}

/// A 2D primitive the `live` layer can draw. Plane-space coordinates, sRGB
/// `[u8; 4]` colors, the same vocabulary Darkly vector objects speak.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum DrawPrim {
    Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        fill: Option<[u8; 4]>,
        stroke: Option<([u8; 4], f64)>,
        /// Vector texture inside the fill; absent is the solid fill.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hatch: Option<HatchFill>,
    },
    Ellipse {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        fill: Option<[u8; 4]>,
        stroke: Option<([u8; 4], f64)>,
        /// Vector texture inside the fill; absent is the solid fill.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hatch: Option<HatchFill>,
    },
    Line {
        x: f64,
        y: f64,
        x2: f64,
        y2: f64,
        stroke: Option<([u8; 4], f64)>,
        /// `(dash, gap)` lengths for a dashed stroke; `None` is solid.
        #[serde(default)]
        dash: Option<(f64, f64)>,
        /// Arrowhead length at `(x2, y2)`; `0.0` is a plain line.
        #[serde(default)]
        head: f64,
    },
    /// Polyline through `points`; `closed` makes it a polygon.
    Path {
        points: Vec<(f64, f64)>,
        closed: bool,
        fill: Option<[u8; 4]>,
        stroke: Option<([u8; 4], f64)>,
        /// `(dash, gap)` lengths for a dashed stroke; `None` is solid.
        #[serde(default)]
        dash: Option<(f64, f64)>,
        /// Vector texture inside the fill; absent is the solid fill.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hatch: Option<HatchFill>,
    },
    Text {
        x: f64,
        y: f64,
        text: String,
        size: f64,
        fill: Option<[u8; 4]>,
        /// Horizontal anchor: `None`/`"left"` anchors at `x`, `"center"`
        /// centres the run on `x`, `"right"` ends it there.
        align: Option<String>,
        /// CSS-like type weight, 100 thin through 900 black. Absent is
        /// the renderer's regular weight (400); values clamp, never fault.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        weight: Option<f64>,
        /// CSS font-family list (`"Iosevka, monospace"`). Absent is the
        /// renderer's monospace default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        family: Option<String>,
        /// CSS font-stretch width as a percentage (75 condensed, 100
        /// normal, 125 expanded). Absent is normal width.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stretch: Option<f64>,
    },
    /// A typeset block: `markup` is Typst source, `w` the wrap width in page
    /// units (absent = natural width). Renderers rasterize it, the eval
    /// layer never sees pixels.
    Prose {
        x: f64,
        y: f64,
        w: Option<f64>,
        markup: String,
        /// Opacity 0..1, absent means opaque. A deck fades a typeset
        /// block in like any other mobject (`game::prose`'s last arg).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        alpha: Option<f64>,
    },
    /// A dataframe a `show_*` returned, as rows. `markup` is its Typst form for hosts that
    /// draw bitmaps; a host with real tables (the paged document) uses the cards directly and
    /// skips typesetting altogether.
    Table {
        markup: String,
        w: Option<f64>,
        cols: Vec<String>,
        rows: Vec<Vec<String>>,
        dropped: usize,
    },
    /// A named host-side asset, a page's rendered content (its `live_*`
    /// draws plus ink strokes) rasterized to a bitmap, drawn as a sprite.
    /// `angle` rotates about the rect centre (radians); a `w`/`h` ≤ 0
    /// falls back to the asset's natural size.
    Sprite {
        name: String,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        angle: f64,
    },
    /// The asset repeated to fill the rect; `tile` is each repeat's
    /// world-unit width, height follows the asset's aspect.
    Tile {
        name: String,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        tile: f64,
    },
    /// A bitmap the program computed, drawn over the rect `(x, y, w, h)`
    /// (top-left, y down). `rgba` holds `px_w * px_h` straight-alpha
    /// pixels, top row first, the order a canvas reads. `smooth` asks
    /// for bilinear sampling; off, each pixel is a crisp square.
    /// `Img::Raster` emits it.
    // r[impl page.scene.raster]
    Raster {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        px_w: u32,
        px_h: u32,
        rgba: Pixels,
        #[serde(default)]
        smooth: bool,
    },
    /// A node kind the walker doesn't draw itself, `kind` names it and
    /// `text` is its payload, forwarded verbatim for a host to render
    /// its own way (e.g. `uchart`, whose text is the chart's JSON).
    Opaque { kind: String, text: String },
    /// Camera control emitted by `game::cam`: the host centres world
    /// point (x, y) at `zoom`× for every prim after it in the frame,
    /// `zoom <= 0` restores the default field-fit camera (that's what
    /// `game::cam_reset` emits). Draws nothing itself.
    Cam { x: f64, y: f64, zoom: f64 },
    /// An affordance, not a shape: an autodiagram's collapsed pointer stub.
    /// `key` is the root-relative path of the edge it toggles (`w.steps[3].a`),
    /// `open` its current state, a host that can click it re-asks for the
    /// diagram with the key added or dropped. Draws nothing.
    Expand {
        x: f64,
        y: f64,
        key: String,
        open: bool,
    },
    /// An affine bracket, not a shape: apply `m` (`[a, b, c, d, e, f]` as
    /// `x' = a·x + c·y + e`, `y' = b·x + d·y + f`, the canvas order) to the
    /// next `n` prims, which were emitted in the bracket's local space.
    /// An `Img::Pose` node or `game::push_tf` emits one; nested brackets
    /// compose. Draws nothing itself; a host hit-tests a point inside by
    /// mapping it back through the inverse.
    Tf {
        m: [f64; 6],
        /// How many prims right after this one the transform covers,
        /// same convention as `Poke`'s `n`.
        #[serde(default)]
        n: usize,
    },
    /// An offscreen layer: the next `n` prims draw into a layer of their
    /// own, composited once at `alpha` (0..1), so overlapping children
    /// fade as one picture with no seam. An `Img::Group` with `alpha` < 1
    /// or a `game::push_alpha` bracket emits one; at alpha 1 nothing does.
    // r[impl page.scene.layer]
    Layer {
        alpha: f64,
        #[serde(default)]
        n: usize,
    },
    /// A fixed view: the next `n` prims draw through the rect `(x, y, w,
    /// h)` (top-left, y down), clipped at its edges, and a picture that
    /// holds one takes that rect as its frame instead of fitting its
    /// content. `Img::View` emits it.
    // r[impl program.picture.view]
    View {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        #[serde(default)]
        n: usize,
    },
    /// An affordance, not a shape: a `Poke` image node's hit region, the
    /// rect covering the children it wrapped, `on` the key the value's
    /// `respond` hears about. Draws nothing; a host hit-tests pointer
    /// events against these (last match wins, so a nested region beats
    /// its ancestor) and calls the binding's `respond(self, ev)`.
    Poke {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        on: String,
        /// How many prims right after this one are the region's children,
        /// what a drag lifts when the region floats. `0` when untracked (a
        /// grid or switch region pushed after its drawing).
        #[serde(default)]
        n: usize,
    },
}

/// One-shot host effects a game emits during a frame (sounds, particle
/// bursts) drained once via [`game::Game::take_out`]. Unlike
/// [`DrawPrim`]s these are edge events: the host plays/spawns them a
/// single time rather than re-rendering them on every repaint, and tape
/// replay re-emits them from the same inputs.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum GameOut {
    /// A ZzFX param array, the host synthesizes and plays it. `room`
    /// is the wet-bus send 0..1 (0 = dry).
    Sfx { params: Vec<f64>, room: f64 },
    /// A named recorded sample, an `audio` card on the game's page
    /// (or the shared `samples` bank page). `rate` is a playback-rate
    /// multiplier (pitch shift), `amp` a 0..1 gain, `room` the wet
    /// send 0..1.
    Sample {
        name: String,
        rate: f64,
        amp: f64,
        room: f64,
    },
    /// A pitched sample from a named bank page: the page named `page`
    /// holds `audio` cards named by note (`a3`, `ds4`, `c4`…); the host
    /// plays the card nearest `midi`, rate-shifted to the target pitch.
    /// `room` is the wet-bus send 0..1.
    SampleNote {
        page: String,
        midi: i64,
        amp: f64,
        room: f64,
    },
    /// Spawn a particle burst. The host owns the sim, positions are
    /// analytic in the frame count, so replay re-derives identical
    /// particles without RNG state crossing the boundary.
    Burst(Burst),
    /// Ask the host to open `page` and start its game in this session's
    /// place — `[[links]]` a program can follow itself. `ctx` is an
    /// opaque payload the new session reads back via `game::context()`
    /// (`std::parse::to_json` keeps it structured); the caller chooses
    /// whether to carry state across or arrive clean.
    Link { page: String, ctx: Option<String> },
    /// Ask the host to walk its page trail back one entry, the back
    /// button as a game primitive, so pages don't have to write out
    /// their own backpointers.
    Back,
    /// `game::raw_keys(on)`, this session claims the whole keyboard:
    /// the host's game-shell `g`/`f` shortcuts stand down and every key
    /// reaches the game as input (a piano page needs `g` to be a note).
    /// Esc stays the host's universal exit hatch.
    RawKeys { on: bool },
    /// `game::pointer_lock(on)`, this session wants the pointer
    /// captured: the host requests pointer lock on the next press in
    /// the display and feeds `dx`/`dy` motion through `game::input()`.
    PointerLock { on: bool },
    /// `scene::pose(x, y, z, yaw, pitch)`, the local player's pose for
    /// the page's ephemeral presence: the host publishes it to peers,
    /// who read it back through `scene::peers()`. Never durable.
    ScenePose { pose: Vec<f64> },
    /// `game::achieve(name)`, the player earned `name`. The host turns
    /// it into a trophy claim anyone can check by replaying the
    /// session's tape against its code ([`game::replay_claims`]).
    Achieve { name: String },
    /// `game::score(board, value)`, a result on leaderboard `board`
    /// (higher ranks first), checked the same way.
    Score { board: String, value: f64 },
    /// `game::sponsor(secs, slot)`, a word from our sponsors: the host
    /// shows a sponsor break for `secs` over the running game, filled
    /// by the market's best match for this page, `slot` naming a
    /// placement ('podium', 'halftime'). An edge ask like `Sfx` —
    /// the game doesn't wait on it, and a viewer with ads off never
    /// sees it. Nothing matches → the host drops it silently.
    Sponsor { secs: f64, slot: Option<String> },
    // r[impl pat.glow]
    /// A pattern hap came due in `p.fire(prev, now)`: `spec` is the
    /// string the pattern expanded from and `[at, end)` the char span of
    /// the token that fired. The host boxes that token in whichever card
    /// holds the literal, the now-playing glow, exact instead of a
    /// nearest-midi guess. Diagnostic, like a `warn` line.
    HapDue { spec: String, at: i64, end: i64 },
    // ----- `use host`, chrome commands for driver sessions -----
    //
    // A driver session (the `tour` slot) survives navigation and has no
    // canvas of its own, so these steer the host itself instead of
    // staging pixels. From an ordinary session they're honest but
    // self-limiting: `Go` swaps the page, and the swap's teardown ends
    // the session that asked for it.
    /// `host::say(text)`, narration line on the tour overlay; the
    /// previous line stays until the next `say` replaces it.
    Say { text: String },
    /// `host::run(id)`, run the app command `id` (`page.find`,
    /// `tool.move`) as a script would: a sensitive one refuses.
    Command { id: String },
    /// `host::press(key)`, one synthetic keypress (`"g"`, `"tab"`,
    /// `"escape"`, `" "`, …) routed through the host's real key
    /// dispatch, so every shortcut means exactly what a user's press
    /// means in the current context.
    Press { key: String },
    /// `host::go(page)`, open `page` like a `[[link]]` walk, without
    /// the session hand-off `Link` implies. For a driver session the
    /// driver keeps running across the swap.
    Go { page: String },
    /// `host::focus(index)`, focus the current page's `index`th card
    /// (0-based, as `host::cards()` counts them) the way vim's `Enter`
    /// does: caret at start, edit mode armed.
    Focus { index: i64 },
    /// `host::spot(index)`, draw the attention ring around card
    /// `index`; −1 (or a `spot` on a missing card) clears it. `sel`,
    /// when set, additionally rings the element it selects inside the
    /// card (a DOM selector. `.kindsel` for the kind chip).
    Spot { card: i64, sel: Option<String> },
    /// `host::insert(text)`, type `text` into the focused card's
    /// editor at the caret, as a real edit transaction, undo,
    /// diagnostics and the live pass all see it.
    Insert { text: String },
    /// `host::set_card(index, text)` — replace card `index`'s whole
    /// text (0-based, as `host::cards()` counts). The driver's reset:
    /// a scratch card it types into on every run doesn't accumulate
    /// copies of the demo.
    SetCard { index: i64, text: String },
    /// `game::save(slot, text)`. Keep `text` on the game's own page
    /// under the name `slot`: the host writes it to the page's `save`
    /// card of that name, and makes the card when there is none. The
    /// next session reads it back with `game::load(slot)`.
    // r[impl game.save]
    Save { slot: String, text: String },
    /// `host::set_const(page, name, value)`, rewrite the numeric
    /// literal of `const name = <num>` on `page` (any page by name, not
    /// just the open one). The unit suffix and the rest of the line
    /// survive, so a drag handle can write `20ft` → `18ft` without
    /// knowing the const's unit. Pages that `use` the edited page pick
    /// the new value up on their next compile, a cross-page parameter
    /// write through the document itself.
    SetConst {
        page: String,
        name: String,
        value: f64,
    },
    /// `host::choices(labels)`, show a row of clickable options under
    /// the narration bar; clicking option `i` feeds the driver the same
    /// event a real `"1+i"` keypress would. Emit per frame while the
    /// choice stands, stop and the buttons go away.
    Choices { labels: Vec<String> },
    /// `host::portal_screen`/`host::portal_canvas(name, x, y, w, h, mode)`, draw page `name`
    /// inside a portal the host renders over the chrome: a bake of its
    /// cards, ink and live draw. Transient like [`Choices`], re-emit
    /// each frame while it stands; stop and it retracts, so a beat that
    /// moves on leaves no portal behind and session end clears all.
    Portal {
        name: String,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        anchor: PortalAnchor,
        mode: PortalMode,
    },
    /// `host::unportal(name)`, retract a portal ahead of the frame
    /// that would stop emitting it.
    Unportal { name: String },
    /// `host::watch_pages()`, opt this session into workspace
    /// introspection: `input.host.pages` (the readable roster) and
    /// `input.host.reads` (fulfilled `host::read` replies) start
    /// flowing on the next frame. Sessions that never ask pay nothing.
    WantPages,
    /// `host::watch_ink()`, opt this session into page-ink delivery:
    /// `input.host.ink` lists the page's strokes every frame from the
    /// next one on. Sessions that never ask pay nothing.
    WantInk,
    /// `host::mic()`, opt this session into mic delivery: the host
    /// starts the capture (the grant prompt is the browser's own) and
    /// `input.host.mic` carries the detected pitch every frame from
    /// the next one on. Emitted per `host::mic()` call, the host
    /// dedupes.
    // r[impl game.mic.ask]
    WantMic,
    /// `host::media()`, this session reads the page's media clocks:
    /// the playback heads of the video/audio cards on screen. The
    /// feed itself is always filled (reading an element's clock costs
    /// nothing, no sensor or grant to start); the effect exists so the
    /// host knows the session consumes device-local state and, like a
    /// pose or midi reader, must play its own run rather than lockstep
    /// a merged feed. Emitted per `host::media()` call, the host
    /// dedupes.
    // r[impl game.media.ask]
    WantMedia,
    /// `host::pose()`, opt this session into body tracking: the host
    /// starts the camera and a pose model (the grant prompt is the
    /// browser's own) and `input.host.pose` carries the joints it sees
    /// from then on. Emitted per `host::pose()` call, the host
    /// dedupes.
    // r[impl game.pose.ask]
    WantPose,
    /// `host::tags()`, opt this session into printed-tag tracking: the
    /// host starts the camera and a tag detector (the grant prompt is
    /// the browser's own) and `input.host.tags` carries the ids and
    /// corners it sees from then on. Emitted per `host::tags()` call,
    /// the host dedupes.
    // r[impl game.tags.ask]
    WantTags,
    /// `host::markers()`, opt this session into generic marker input:
    /// the host publishes raw ids and corners and the page owns all
    /// semantics. Emitted per `host::markers()` call, the host dedupes.
    WantMarkers,
    /// `midi::ports()`, opt this session into MIDI state and input:
    /// `input.host.midi` carries the browser-mediated port snapshot
    /// from then on, and input frames arrive as `Ev::Midi`. The ask
    /// itself never opens the browser permission prompt; only a
    /// reader's click on a device object does that.
    // r[impl device.midi.state]
    WantMidi,
    /// `midi::send(port, bytes)`, one byte frame for an output port.
    /// The bytes ride the bulk feed under `bin` where a host supports
    /// it; they are never encoded into a JSON string. The host makes
    /// the send auditable through the port's health.
    // r[impl device.midi.send]
    MidiSend { port: String, bytes: Vec<u8> },
    /// `paperbot::state()`, opt this session into the permissioned local
    /// companion snapshot. The ask never opens the WebSocket; only a
    /// reader's click on a document-visible device object does that.
    // r[impl device.paperbot.state]
    WantPaperbot,
    /// `paperbot::lease()`, request or renew this page's host-scoped
    /// control lease. The host dedupes and attaches the writer identity.
    // r[impl device.paperbot.lease]
    PaperbotLease,
    /// `paperbot::release()`, release this page's lease if it holds one.
    PaperbotRelease,
    /// `paperbot::estop(on)`, assert or request clearance of the endpoint
    /// estop. Asserting is deliberately not lease-gated.
    PaperbotEstop { on: bool },
    /// `paperbot::cmd(seq, v, ttl)`, one actuator-intent ask. The host
    /// attaches writer, current lease id, actuator and wall-clock deadline;
    /// the endpoint validates all of them again before motion.
    // r[impl device.paperbot.command]
    PaperbotCmd { seq: i64, v: f64, ttl: f64 },
    /// `host::read(name)`, fetch page `name`'s source; the reply rides
    /// back in `input.host.reads` as `{name, src, found}` on a later
    /// frame. Re-emitted every frame the caller keeps polling, the
    /// host dedupes in-flight fetches.
    ReadPage { name: String },
    /// `host::request_read(patterns)`, ask the user, once, to let this
    /// page read the pages matching `patterns` (`*` matches any run of
    /// characters: `"ta/*"`, `"*/hw1"`). Reads of the session's own page
    /// and its `use` includes need no grant; any other `host::read` asks
    /// for that one name. Grants are remembered per page.
    RequestRead { patterns: Vec<String> },
    /// `host::reads_clear()`, drop every delivered read reply so the
    /// next `host::read` re-fetches: a re-grade pass sees fresh
    /// sources, not the snapshot from the last one.
    ClearReads,
    // ----- `io`, keyed off-VM requests, replies on input.host.ios -----
    // r[impl game.io]
    // A host that drives no session loop (`host/app` today) consumes
    // none of these: the asks emit, no replies ever land, and every
    // `io::` call reads `null` forever — the spec's "cannot run a
    // request kind" case, same as `host::read` there.
    /// `io::fetch(key, url)`, a GET the host runs off-VM; the reply
    /// rides `input.host.ios` keyed `key`. Emitted per frame while the
    /// caller polls, the host dedupes in-flight keys.
    IoFetch { key: String, url: String },
    /// `io::wait(key, secs)`, a deadline ask: the host posts a bare
    /// `ok` reply `secs` after the first ask lands, the cheap
    /// poll-a-pause that doesn't burn frames on a spin loop.
    IoWait { key: String, secs: f64 },
    /// `io::clear(key)` drops the reply under `key`, `io::clear_all()`
    /// sends `None`: the next ask under the key re-fires.
    IoClear { key: Option<String> },
    // ----- `js`, calls into the page's `js` cards, replies on ios -----
    /// `js::call(key, card, fn, arg)`, invoke export `fn` of the `js`
    /// card named `card` off-VM; the reply rides `input.host.ios`
    /// keyed `key` with `kind` `"call"` (`io::reap` sees it too, the
    /// lanes are shared). `arg` is the caller's wire form — JSON text
    /// for structured payloads.
    JsCall {
        key: String,
        card: String,
        func: String,
        arg: String,
    },
}

/// Where a [`GameOut::Portal`] pins its rect, `"screen"` fixes it to
/// the viewport in CSS px (the `view_w`/`view_h` the host feeds back);
/// `"canvas"` reads the rect as plane units on the open page and rides
/// its pan/zoom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortalAnchor {
    Screen,
    Canvas,
}

/// What a [`GameOut::Portal`] does with the pointer, `interactive`
/// keeps its hit regions live (page links inside walk, URLs open) and
/// swallows clicks inside its rect; `readonly` is an inert raster:
/// clicks fall through to the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortalMode {
    Interactive,
    Readonly,
}

/// `game::burst` parameters, `n` points spraying in every direction at
/// `speed` units/s, `size` units across, falling under `gravity` (toward
/// +y, down-screen in the game's own convention) and fading over `life`
/// seconds. `colors` are sRGB quads the particles cycle.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Burst {
    pub x: f64,
    pub y: f64,
    pub count: f64,
    pub speed: f64,
    pub size: f64,
    pub life: f64,
    pub gravity: f64,
    pub colors: Vec<[u8; 4]>,
}

/// A [`DrawPrim`] plus a compact label for the node that produced it,
/// the object→value end of the click story (which `live*` node drew this
/// shape, e.g. `Wheel { spokes: 8, r: 40 }`).
#[derive(Debug, Clone, PartialEq)]
pub struct LivePrim {
    pub prim: DrawPrim,
    pub node: String,
}

/// One `live*` fn's rendered output, or the error it raised.
#[derive(Debug, Clone)]
pub struct LiveScene {
    pub name: String,
    pub prims: Vec<LivePrim>,
    pub error: Option<String>,
}

/// A `print`/`dbg` line, attributed to its call site in the compiled
/// (`<compile>`) source, `line`/`col` are the same 1-based coordinates a
/// diagnostic reports, so a host can mark the call's own span (`len`
/// bytes) rather than a whole line.
#[derive(Debug)]
pub struct PrintLine {
    pub line: usize,
    pub col: usize,
    pub len: usize,
    pub text: String,
    /// A non-fatal diagnostic rather than program output, the call ran,
    /// whatever it skipped is described in `text`, and a host should mark
    /// the span as a warning rather than a printed line.
    pub warn: bool,
}

/// The value of a bare top-level expression, at its line, what a notebook
/// cell shows under itself. Mimas compiles every top-level expression
/// statement to hand its value to `echo`, which records only while the
/// live pass asks (`Echoes::on`). `text` is the display form (quoted
/// strings, `Name { .. }`); `value` the structure for a richer view. A host
/// shows a code card's last one as the card's result. r[impl lina.echo]
#[derive(Debug)]
pub struct EchoLine {
    pub line: usize,
    pub col: usize,
    pub len: usize,
    pub text: String,
    pub value: Inspect,
    /// `Some(name)` when the echo is a top-level `let name = …`'s bound
    /// value rather than a bare expression's. A host shows every one of
    /// these beside its `let` (not just a card's last), and the live pass
    /// keeps only the ones that read well as text: a number, a string, a
    /// short list of them. A binding with a picture shows the picture.
    /// r[impl lina.echo.let]
    pub binding: Option<String>,
}

/// The name a top-level `let NAME` statement binds, read off the source at
/// the statement's start — how a `let` echo is told from a bare expression's.
fn let_binding_at(body: &str, at: usize) -> Option<String> {
    let rest = body.get(at..)?.strip_prefix("let")?;
    let rest = rest.trim_start_matches([' ', '\t']);
    let name: String = rest
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    (!name.is_empty() && name.chars().next().is_some_and(|c| !c.is_ascii_digit())).then_some(name)
}

/// Whether a `let`'s echoed value reads as one line of text beside the `let`:
/// a number (unit included, `dec` too), a string, or a flat list of scalars, the host
/// cuts a long one short with `…`. Structs, grids, tables and bools have
/// pictures of their own (`env_draws`, the opp switch). A huge text (a CSV
/// held in a string) isn't worth shipping every pass.
fn let_echo_inline(value: &Inspect, text: &str) -> bool {
    let scalar = |v: &Inspect| {
        matches!(
            v,
            Inspect::Int(_) | Inspect::Float(_) | Inspect::Dec(_) | Inspect::Str(_) | Inspect::Bool(_)
        )
    };
    text.len() <= 2000
        && match value {
            // a `dec` is a number too: `let price = #1.10usd/lb` shows its value
            Inspect::Int(_) | Inspect::Float(_) | Inspect::Dec(_) | Inspect::Str(_) => true,
            Inspect::Array(xs) => !xs.is_empty() && xs.iter().all(scalar),
            Inspect::Ints(xs) => !xs.is_empty(),
            Inspect::Floats(xs) => !xs.is_empty(),
            _ => false,
        }
}

/// The most list items a value may hold and still echo whole on a live
/// pass (`Echoes::max_items`): 64 by 64 pixels.
const ECHO_MAX_ITEMS: usize = 4096;

/// Compile `source` and call every top-level `live`/`live_*` fn, walking each
/// result into [`DrawPrim`]s. Compile errors surface per-scene as `Err` text
/// on the page would be noise, one shared error instead.
pub fn live_draws(source: &str) -> Result<Vec<LiveScene>, String> {
    live_draws_full(source).map(|(scenes, _)| scenes)
}

/// [`live_draws`], plus every `print`/`dbg` line the run emitted with its
/// call site, a rich host hovers the statement and shows the lines; the
/// plain `Out` text is untouched either way.
/// The live pass's echoes alone — every top-level expression statement's
/// value at its line (tests and probes). r[impl lina.echo]
pub fn live_echoes(source: &str) -> Result<Vec<EchoLine>, String> {
    live_page(source, false, None).map(|out| out.echoes)
}

pub fn live_draws_full(source: &str) -> Result<(Vec<LiveScene>, Vec<PrintLine>), String> {
    live_page(source, false, None).map(|out| (out.scenes, out.prints))
}

/// [`live_draws_full`], plus the compile's lint warnings and the
/// program's inferred effect footprint, everything a host marks on
/// cards or badges a page with, from the same solve. `env_open` is the
/// collapsed-pointer expand set for `env_draws`, path keys (`w.steps[3].a`)
/// a host toggled open; `None` draws every diagram collapsed.
pub fn live_draws_diag(
    source: &str,
    want_env: bool,
    env_open: Option<&std::collections::HashSet<String>>,
) -> Result<LiveOut, String> {
    live_page(source, want_env, env_open)
}

/// [`live_draws_full`], plus a snapshot of the page's top-level bindings, a
/// prose card splices them in as `#m.name`. The bindings only exist once the
/// entry chunk runs, so the env pass runs *after* the live calls (they keep
/// the cold-vm semantics they've always had): `game::quitting()` is pre-set
/// so a `while !game::quitting()` loop exits on its first check, the usual
/// op budget bounds a `while true {}` page, and a trailing `panic` sentinel
/// stops a page that would otherwise finish, an entry frame that *returns*
/// pops its registers and takes the bindings with it, while a faulted frame
/// stays on the stack.
pub fn live_draws_env(
    source: &str,
) -> Result<(Vec<LiveScene>, Vec<PrintLine>, Vec<(String, Inspect)>), String> {
    live_page(source, true, None).map(|out| (out.scenes, out.prints, out.env))
}

/// Evaluate a binding without resuming after a top-level fault.
pub fn eval_binding(source: &str, name: &str) -> Result<(Option<Inspect>, Vec<PrintLine>), String> {
    let body = format!("{source}{ENV_SENTINEL}");
    let (mut vm, fault) = env_run(&body, true, ENV_SENTINEL.len())?;
    if let Some((fault, _)) = fault {
        return Err(fault.text);
    }
    let value = vm.frames().into_iter().next().and_then(|frame| {
        frame
            .locals_inspect
            .into_iter()
            .find(|(n, _)| n == name)
            .map(|(_, value)| value)
    });
    Ok((value, take_print_lines(&vm, &body, &LineTable::new(&body))))
}

/// What [`live_page`] returns: the scenes/prints/env a host always had,
/// plus the compile's `warnings` and effect `fx` it used to lose.
pub struct LiveOut {
    pub scenes: Vec<LiveScene>,
    pub prints: Vec<PrintLine>,
    /// Every top-level expression statement's value, by line.
    pub echoes: Vec<EchoLine>,
    pub env: Vec<(String, Inspect)>,
    /// A picture for each env binding holding a heap value (array, dict, struct):
    /// the value's own `.draw` scene when its type implements one, else
    /// boxes-and-arrows, see [`autodiagram`]. For hovers and pinned pictures.
    /// Empty unless `want_env`.
    pub env_draws: Vec<(String, Vec<LivePrim>)>,
    /// The `env_draws` worth showing unasked: a `draw` impl is an explicit
    /// opt-in; otherwise ones holding a struct. A bare array or dict reads
    /// fine as its value text.
    pub env_draw_auto: Vec<String>,
    pub warnings: Vec<crate::diag::ProgDiag>,
    pub fx: Vec<String>,
    /// Each value that fills a struct field without naming it (`V(0, -1)`,
    /// a tuple in a struct's slot), with the field: the editor shows the
    /// long form, `V(x = 0, y = -1)`. `(line, col16, field)`.
    pub field_names: Vec<(usize, usize, String)>,
    /// For each binding in `env_draws` whose `draw` called `jit::raster`:
    /// the index in its prims of the `Raster` that shows each call's
    /// pixels, in call order, or -1 for a call no prim shows. A host that
    /// paints a picture while its rays run reads the last pass's answer
    /// to place the next pass's pixels. Empty on a page with no such call.
    pub raster_slots: Vec<(String, Vec<i64>)>,
    /// Wall-clock ms each env binding's picture build cost, attributed at
    /// the binding boundary. Arrangement ledgers compare this with the
    /// compute tolerance a livelet declares; the phase total alone cannot
    /// say which picture spent it.
    pub env_draw_costs: Vec<(String, f64)>,
}

/// Where each `jit::raster` call of one `draw` landed: for each call, the
/// index of the `Raster` prim that holds exactly its pixels, or -1.
/// `None` when no call's pixels reached a prim.
// r[impl page.jit.progressive.slot]
fn raster_slots(prims: &[LivePrim], calls: &[crate::jit::RasterCall]) -> Option<Vec<i64>> {
    fn shows(prim: &DrawPrim, c: &crate::jit::RasterCall) -> bool {
        let DrawPrim::Raster { px_w, px_h, rgba, .. } = prim else {
            return false;
        };
        if *px_w as i64 != c.cols || *px_h as i64 != c.rows || rgba.len() != c.pixels.len() * 4 {
            return false;
        }
        // the bytes `raster_pixels` makes of this list: top row first
        let (cols, rows) = (c.cols as usize, c.rows as usize);
        c.pixels.iter().enumerate().all(|(i, p)| {
            let at = ((rows - 1 - i / cols) * cols + i % cols) * 4;
            rgba[at..at + 4] == raster_rgba(*p)
        })
    }
    let mut taken = vec![false; prims.len()];
    let slots: Vec<i64> = calls
        .iter()
        .map(|c| {
            let hit = prims.iter().enumerate().position(|(i, p)| !taken[i] && shows(&p.prim, c));
            match hit {
                Some(i) => {
                    taken[i] = true;
                    i as i64
                }
                None => -1,
            }
        })
        .collect();
    slots.iter().any(|s| *s >= 0).then_some(slots)
}

/// What the last live pass on this thread cost, in ms, by phase. A clock
/// read for benchmarks: no report carries it, so two passes over one text
/// still answer the same JSON.
#[derive(Clone, Copy, Default, Debug, serde::Serialize)]
pub struct LiveCost {
    /// the page's compile; near 0 when the program was kept from a pass before
    pub compile: f64,
    /// the top level's run
    pub run: f64,
    /// the pictures of the top-level bindings: their `draw` calls, with the rays
    pub pictures: f64,
    /// the `live_*` and `show_*` calls
    pub scenes: f64,
    /// the host's encoding of the report; the host sets it ([`note_live_encode`])
    pub encode: f64,
}

thread_local! {
    static LIVE_COST: std::cell::Cell<LiveCost> = const { std::cell::Cell::new(LiveCost { compile: 0.0, run: 0.0, pictures: 0.0, scenes: 0.0, encode: 0.0 }) };
}

/// The cost of the last live pass on this thread.
pub fn last_live_cost() -> LiveCost {
    LIVE_COST.get()
}

/// The host's share of the last live pass: the ms it took to encode the report.
pub fn note_live_encode(ms: f64) {
    crate::metrics::time_ms("live.encode", ms);
    LIVE_COST.set(LiveCost { encode: ms, ..LIVE_COST.get() });
}

fn ms_since(t: web_time::Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// A clock for a host that times its own share of a pass: ms since the
/// first call on this thread. (`std::time::Instant` panics on wasm32.)
pub fn clock_ms() -> f64 {
    thread_local! {
        static ORIGIN: web_time::Instant = web_time::Instant::now();
    }
    ORIGIN.with(|o| ms_since(*o))
}

const ENV_SENTINEL: &str = "\npanic(\"lit-env-sentinel\")\n";

/// The live-env entry discipline shared by `live_page`/`respond_source`:
/// `compile_page` over `source` (+ the `lit-env-sentinel` tail when
/// `want_env`, it marks where page code ends so the env pass exits
/// cleanly), then the check-path top-level run. Returns the run vm, the
/// body it ran, and a non-sentinel entry fault mapped to a [`PrintLine`]
/// (a sentinel exit is success, not a fault).
fn env_vm(source: &str, want_env: bool) -> Result<(lina::Vm, String, Vec<PrintLine>), String> {
    env_vm_tail(source, "", want_env)
}

pub(crate) fn env_vm_tail(
    source: &str,
    tail: &str,
    want_env: bool,
) -> Result<(lina::Vm, String, Vec<PrintLine>), String> {
    let mut body = source.to_string();
    body.push_str(tail);
    if want_env {
        body.push_str(ENV_SENTINEL);
    }
    let (vm, fault) = env_run(&body, want_env, ENV_SENTINEL.len())?;
    let Some((print, at)) = fault else {
        return Ok((vm, body, Vec::new()));
    };
    // r[impl program.fault.isolate]
    // A faulting top-level statement stops only what reads its names:
    // blank it and its dependents, run again, and keep the faults. Any
    // surprise (a fault outside a statement, a blanked name still read
    // somewhere, a compile that fails) keeps this first run instead.
    let mut prints = vec![print];
    let mut cur = body.clone();
    let mut at = at;
    for _ in 0..isolate::MAX_RETRIES {
        let stmts = isolate::top_stmts(&cur);
        let Some(failed) = at.iter().find_map(|a| isolate::running_at(&stmts, *a)) else {
            break;
        };
        let deps = isolate::dependents(&stmts, failed);
        let table = LineTable::new(&cur);
        for (j, name) in deps.iter().filter(|(j, _)| !stmts[*j].func) {
            let s = &stmts[*j];
            let (line, col, _) = table.line_col16(&cur, s.start, 1);
            prints.push(PrintLine {
                line,
                col,
                len: 1,
                text: format!("not run: it needs `{name}`, whose `let` failed"),
                warn: true,
            });
        }
        let mut next = isolate::blank(&cur, stmts[failed].start, stmts[failed].end);
        for (j, _) in deps.iter().rev() {
            next = isolate::blank(&next, stmts[*j].start, stmts[*j].end);
        }
        let Ok((vm2, fault2)) = env_run(&next, want_env, ENV_SENTINEL.len()) else {
            break;
        };
        match fault2 {
            None => return Ok((vm2, next, prints)),
            Some((p, a)) => {
                prints.push(p);
                cur = next;
                at = a;
            }
        }
    }
    // fall back: the first run, its one fault
    prints.truncate(1);
    Ok((vm, body, prints))
}

/// Where a faulted top level stopped, as byte offsets to try in order:
/// the fault's own location (right when the entry itself faulted), then
/// the entry frame's (a call's site, when the fault is in a `fn`).
/// [`isolate::running_at`] takes the first that falls in a statement.
fn entry_at(vm: &mut lina::Vm, e: Option<&lina::vm::Error>) -> Vec<usize> {
    let own = e
        .and_then(|e| e.downcast_ref::<lina::vm::LocatedRtErr>())
        .map(|l| l.at.offset());
    let frame = vm
        .frames()
        .first()
        .filter(|f| !f.loc.is_synthetic())
        .map(|f| f.loc.span.start());
    own.into_iter().chain(frame).collect()
}

/// One compile + entry run of `body` for [`env_vm_tail`]: the vm and a
/// non-sentinel fault as its [`PrintLine`] plus the byte offset the entry
/// frame was at (the top-level statement that was running).
fn env_run(
    body: &str,
    want_env: bool,
    sentinel_len: usize,
) -> Result<(lina::Vm, Option<(PrintLine, Vec<usize>)>), String> {
    let t = web_time::Instant::now();
    let mut vm = compile_page(body, eval_mem_budget(), false).map_err(|e| e.to_string())?;
    let compiled = ms_since(t);
    crate::metrics::time_ms("live.compile", compiled);
    // The live pass is the one reader of echoes, a bare expression's
    // value at its line. Off, `echo` does nothing.
    vm.fixture::<lina::vm::fixtures::Echoes>().on.set(true);
    // A value past this many items is bulk data (a raster's pixels, a
    // run of samples): its echo is a stub, and the VM neither formats
    // nor snapshots it. A `let` echo that long was never kept (it is no
    // one line of text), so only a bare expression's reads differently.
    // r[impl lina.echo.heavy]
    vm.fixture::<lina::vm::fixtures::Echoes>().max_items.set(ECHO_MAX_ITEMS);
    let t = web_time::Instant::now();
    let fault = run_top_level_for_checks(&mut vm);
    let run_ms = ms_since(t);
    crate::metrics::time_ms("live.run", run_ms);
    let c = LIVE_COST.get();
    LIVE_COST.set(LiveCost { compile: c.compile + compiled, run: c.run + run_ms, ..c });
    let Some(e) = fault else {
        return Ok((vm, None));
    };
    // The env sentinel *is* the clean exit, match on text too, since
    // a `panic` surfaces as `Custom` and might carry no locatable span.
    let sentinel = want_env
        && (e.to_string().contains("lit-env-sentinel")
            || e.downcast_ref::<lina::vm::LocatedRtErr>()
                .is_some_and(|l| l.at.offset() >= body.len() - sentinel_len));
    if sentinel {
        return Ok((vm, None));
    }
    let (line, col, len) = e
        .downcast_ref::<lina::vm::LocatedRtErr>()
        .map(|l| {
            let (line, col, len) = LineTable::new(body).line_col16(body, l.at.offset(), l.at.len());
            (line, col, len.max(1))
        })
        .unwrap_or((1, 1, 1));
    let at = entry_at(&mut vm, Some(&e));
    let print = PrintLine {
        line,
        col,
        len,
        text: e.to_string(),
        warn: true,
    };
    Ok((vm, Some((print, at))))
}

fn take_print_lines(vm: &lina::Vm, body: &str, table: &LineTable) -> Vec<PrintLine> {
    vm.fixture::<Prints>()
        .take()
        .into_iter()
        .filter_map(|(loc, kind, text)| {
            if loc.is_synthetic() {
                return None;
            }
            let (line, col, len) = table.line_col16(body, loc.span.start(), loc.span.len());
            Some(PrintLine {
                line,
                col,
                len,
                text,
                warn: kind == lina::vm::fixtures::PrintKind::Warn,
            })
        })
        .collect()
}

fn live_page(
    source: &str,
    want_env: bool,
    env_open: Option<&std::collections::HashSet<String>>,
) -> Result<LiveOut, String> {
    // Loose statements are code too: the entry run lands a card's
    // top-level `print`s on their lines and marks a faulting statement,
    // without waiting for a play press.
    LIVE_COST.set(LiveCost::default());
    crate::metrics::count("live.passes", 1);
    let (mut vm, body, entry_fault) = env_vm(source, want_env)?;
    let compile_warnings = crate::diag::warnings_of(&vm);
    let compile_fx: Vec<String> = crate::diag::fx_of(&vm)
        .iter()
        .map(|s| s.to_string())
        .collect();
    let names: Vec<String> = vm
        .item_names()
        .into_iter()
        .filter(|n| crate::manifest::is_live_name(n))
        .collect();
    // Snapshot the bindings *before* the live calls run, so the env pane
    // shows the top level's state, not whatever a `live_*` call mutated.
    // (`call_fn_read` no longer clobbers regs[0], mimas saves and
    // restores the caller's slot 0 around each call, vm.rs.)
    let env = if want_env {
        // taken, not cloned: a binding that holds a raster's pixels is a
        // long list, and a second copy of it is all a clone would add
        vm.frames()
            .into_iter()
            .next()
            .map(|f| f.locals_inspect)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut env_draw_auto = Vec::new();
    let empty_open = std::collections::HashSet::new();
    let env_open = env_open.unwrap_or(&empty_open);
    let top_lets = if want_env {
        top_let_names(&body)
    } else {
        Default::default()
    };
    let pictures_at = web_time::Instant::now();
    let mut slots_out: Vec<(String, Vec<i64>)> = Vec::new();
    let mut draw_costs: Vec<(String, f64)> = Vec::new();
    let env_draws: Vec<(String, Vec<LivePrim>)> = env
        .iter()
        .filter(|(n, _)| top_lets.contains(n))
        .filter(|(_, v)| matches!(v, Inspect::Array(_) | Inspect::Ints(_) | Inspect::Floats(_) | Inspect::Dict(_) | Inspect::Instance { .. } | Inspect::Bool(_) | Inspect::Table { .. }))
        .filter_map(|(n, v)| {
            // a dataframe binding typesets as the table a `show_*` returning
            // it always drew, unasked, like a drawable value
            // r[impl program.picture.table]
            if let Inspect::Table { cols, rows, dropped } = v {
                let t = TableView {
                    cols: cols.clone(),
                    rows: rows.iter().map(|r| r.iter().map(|c| match c { Inspect::Str(s) => s.clone(), c => value_text(c) }).collect()).collect(),
                    dropped: *dropped,
                };
                env_draw_auto.push(n.clone());
                let prim = DrawPrim::Table {
                    markup: df_markup(&t),
                    w: Some((t.cols.len() as f64 * 175.0).max(280.0)),
                    cols: t.cols,
                    rows: t.rows,
                    dropped: t.dropped,
                };
                return Some((n.clone(), vec![LivePrim { prim, node: n.clone() }]));
            }
            // `v` is this binding's snapshot from a moment ago: the
            // picture reads it and does not snapshot the value again
            // r[impl page.jit.progressive.slot]
            crate::jit::begin_owner(n);
            let picture_at = web_time::Instant::now();
            let (prims, auto) = binding_picture(&mut vm, n, env_open, Some(v));
            draw_costs.push((n.clone(), ms_since(picture_at)));
            let calls = crate::jit::end_owner();
            if let Some(slots) = raster_slots(&prims, &calls) {
                slots_out.push((n.clone(), slots));
            }
            if prims.is_empty() {
                return None;
            }
            // a grid (a list of lists) can't echo on one line: its diagram
            // is how the `let` shows its value
            let grid = matches!(v, Inspect::Array(rows) if !rows.is_empty() && rows.iter().all(|r| matches!(r, Inspect::Array(_))));
            if auto || grid {
                env_draw_auto.push(n.clone());
            }
            Some((n.clone(), prims))
        })
        .collect();
    let pictures_ms = ms_since(pictures_at);
    crate::metrics::time_ms("live.pictures", pictures_ms);
    LIVE_COST.set(LiveCost { pictures: pictures_ms, ..LIVE_COST.get() });
    let scenes_at = web_time::Instant::now();
    let mut scenes = Vec::new();
    let mut extra_warns: Vec<PrintLine> = Vec::new();
    // A `game::` prim the top level pushed has no frame to land in. On a
    // game page (entry fns, a frame loop, `impl Game`) that is normal and
    // stays quiet; anywhere else it is a drop, so it says so (H4).
    // r[impl page.scene.toplevel]
    let top_prims = game::session_take_prims(&vm);
    if !top_prims.is_empty() {
        let game_page = crate::manifest::manifest(source)
            .map(|m| !m.entries.is_empty() || m.yields || m.game_impl)
            .unwrap_or(true);
        if !game_page {
            let at = body.find("game::").unwrap_or(0);
            let line = body[..at].matches('\n').count() + 1;
            let col = at - body[..at].rfind('\n').map_or(0, |i| i + 1) + 1;
            extra_warns.push(PrintLine {
                line,
                col,
                len: 6,
                text: format!(
                    "the top level drew {} `game::` prim{} with no frame to draw into: this page is not a game; draw from a `live_*` fn or return an `Img`",
                    top_prims.len(),
                    if top_prims.len() == 1 { "" } else { "s" }
                ),
                warn: true,
            });
        }
    }
    let graph_names = vm.graph_names();
    for name in names {
        vm.set_op_budget(CHECK_OP_BUDGET);
        // H4: a `live_*` fn may draw with the `game::` prims as well as
        // return a picture. Whatever they pushed during the call joins
        // the scene instead of piling up unseen.
        // r[impl page.scene.live-prims]
        game::session_take_prims(&vm);
        // `call_fn_read` surfaces a `raise`d return as a Raised *value*,
        // not an Err, check for it, or a `raise`d scene silently typesets
        // an error card instead of reporting itself. The payload is any
        // `Val`; the returned `Inspect` renders it for the error note.
        match vm.call_fn_read(&name, |v| {
            if let lina::vm::Val::Raised(_) = v {
                return Err(());
            }
            let graph = graph_names.graph([(String::new(), *v)]);
            Ok((df_table_of(v), graph))
        }) {
            Ok((insp, Err(()))) => scenes.push(LiveScene {
                name,
                prims: Vec::new(),
                error: Some(raised_note(&insp)),
            }),
            Ok((value, Ok((table, graph)))) => {
                // The immediate prims the call pushed go under the
                // picture it returned (H4: a shared `draw_hud()` helper
                // works from a game's `draw` and from a live card alike).
                // r[impl page.scene.live-prims]
                let mut prims: Vec<LivePrim> = game::session_take_prims(&vm)
                    .into_iter()
                    .map(|prim| LivePrim { prim, node: name.clone() })
                    .collect();
                let unknown = walk_image_noting(&value, &mut prims);
                // a `show_*` fn shows any value (table, markup) below; a
                // `live*` fn's value is a picture, so an undrawable node
                // in it is a diagnostic, named with the fn (H4)
                // r[impl page.scene.unknown]
                if !is_show_name(&name) && !unknown.is_empty() {
                    let (line, col) = fn_site(&body, &name);
                    extra_warns.push(PrintLine {
                        line,
                        col,
                        len: name.len() + 3,
                        text: format!(
                            "`{name}` returned {} the scene does not draw, so it shows nothing: return `Img` nodes (rect, text, group, …)",
                            unknown.iter().map(|k| format!("a `{k}` node")).collect::<Vec<_>>().join(", ")
                        ),
                        warn: true,
                    });
                }

                // no `draw`: the value's own shape is the picture, drawn
                // all-open (`None`); a `show_*` scene has no click affordance
                if prims.is_empty() && table.is_none() && is_show_name(&name) {
                    prims = autodiagram::diagram(&graph, &name, None);
                }
                // `show_*` shows any value: a drawing draws, rows typeset
                // as a table, anything else prints. The host anchors it
                // beside the card that defines the fn.
                if prims.is_empty() && is_show_name(&name) {
                    let markup = match &table {
                        Some(t) => df_markup(t),
                        None => show_markup(&value),
                    };
                    let prim = match &table {
                        Some(t) => DrawPrim::Table {
                            markup,
                            // wide frames get room per column, or the headers pile up
                            w: Some((t.cols.len() as f64 * 175.0).max(280.0)),
                            cols: t.cols.clone(),
                            rows: t.rows.clone(),
                            dropped: t.dropped,
                        },
                        None => DrawPrim::Prose {
                            x: 0.0,
                            y: 0.0,
                            w: None,
                            markup,
                            alpha: None,
                        },
                    };
                    prims.push(LivePrim {
                        prim,
                        node: name.clone(),
                    });
                }
                scenes.push(LiveScene {
                    name,
                    prims,
                    error: None,
                });
            }
            Err(e) => scenes.push(LiveScene {
                name,
                prims: Vec::new(),
                error: Some(first_line(&e.to_string(), "runtime")),
            }),
        }
    }
    let scenes_ms = ms_since(scenes_at);
    crate::metrics::time_ms("live.scenes", scenes_ms);
    LIVE_COST.set(LiveCost { scenes: scenes_ms, ..LIVE_COST.get() });
    let table = LineTable::new(&body);
    let mut prints = take_print_lines(&vm, &body, &table);
    prints.extend(entry_fault);
    prints.extend(extra_warns);
    let mut echoes: Vec<EchoLine> = Vec::new();
    for (loc, text, value) in vm.fixture::<lina::vm::fixtures::Echoes>().take() {
        if loc.is_synthetic() {
            continue;
        }
        let binding = let_binding_at(&body, loc.span.start());
        if binding.is_some() && !let_echo_inline(&value, &text) {
            continue;
        }
        let (line, col, len) = table.line_col16(&body, loc.span.start(), loc.span.len());
        // a `let` run again (a top-level loop) shows its last value
        if binding.is_some() {
            echoes.retain(|e| !(e.binding.is_some() && e.line == line && e.col == col));
        }
        echoes.push(EchoLine {
            line,
            col,
            len,
            text,
            value,
            binding,
        });
    }
    // r[impl app.field-names]
    let field_names = vm
        .field_hints()
        .iter()
        .filter(|(loc, _)| !loc.is_synthetic() && loc.span.start() < body.len())
        .map(|(loc, name)| {
            let (line, col, _) = table.line_col16(&body, loc.span.start(), 1);
            (line, col, name.clone())
        })
        .collect();
    Ok(LiveOut {
        scenes,
        prints,
        echoes,
        env,
        env_draws,
        env_draw_auto,
        warnings: compile_warnings,
        fx: compile_fx,
        field_names,
        raster_slots: slots_out,
        env_draw_costs: draw_costs,
    })
}

/// An affine map on source-space coordinates: `x' = x·kx + bx`,
/// `y' = y·ky + by`. A negative `ky` is the page→game y-flip.
/// `at`-translates accumulate in *source* space before the map applies.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Map {
    pub kx: f64,
    pub ky: f64,
    pub bx: f64,
    pub by: f64,
}

impl Map {
    pub(crate) fn pt(&self, x: f64, y: f64) -> (f64, f64) {
        (x * self.kx + self.bx, y * self.ky + self.by)
    }
    /// Horizontal extent under the map.
    fn w(&self, w: f64) -> f64 {
        w * self.kx.abs()
    }
    /// Vertical extent under the map.
    fn h(&self, h: f64) -> f64 {
        h * self.ky.abs()
    }
    /// Scalars that mean "size", stroke widths, font sizes.
    fn s(&self, s: f64) -> f64 {
        s * self.kx.abs().max(self.ky.abs())
    }
    /// The map as a 2×3 affine `[a, b, c, d, e, f]` (canvas order).
    fn affine(&self) -> [f64; 6] {
        [self.kx, 0.0, 0.0, self.ky, self.bx, self.by]
    }
}

/// `p ∘ q` for 2×3 affines: apply `q` to a point first, then `p`.
pub(crate) fn mat_mul(p: [f64; 6], q: [f64; 6]) -> [f64; 6] {
    [
        p[0] * q[0] + p[2] * q[1],
        p[1] * q[0] + p[3] * q[1],
        p[0] * q[2] + p[2] * q[3],
        p[1] * q[2] + p[3] * q[3],
        p[0] * q[4] + p[2] * q[5] + p[4],
        p[1] * q[4] + p[3] * q[5] + p[5],
    ]
}

/// `T·R·S` for a node transform: `spin` about the origin (radians,
/// `Sprite.angle`'s unit), `zoom` uniform, `at` the origin's parent-space
/// position. Local point `p` lands at `at + R(spin)·zoom·p`.
pub(crate) fn trs_affine(x: f64, y: f64, spin: f64, zoom: f64) -> [f64; 6] {
    let (s, c) = spin.sin_cos();
    [zoom * c, zoom * s, -zoom * s, zoom * c, x, y]
}

/// Point under a 2×3 affine.
pub(crate) fn mat_pt(m: [f64; 6], x: f64, y: f64) -> (f64, f64) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// Recursion ceiling for the eval-side `Inspect` walks (`walk_m`,
/// `fmt_inspect`, `value_text`). The capture is cycle-safe but inherits
/// however deep the program nested its values, and these renderers run
/// on the native stack the op budget can't see, past the cap a node
/// abbreviates as `…` (a scene drops its deeper children).
const MAX_INSPECT_DEPTH: usize = 256;

pub(crate) fn walk_image(v: &Inspect, dx: f64, dy: f64, out: &mut Vec<LivePrim>) {
    walk_image_m(
        v,
        &Map {
            kx: 1.0,
            ky: 1.0,
            bx: dx,
            by: dy,
        },
        out,
    );
}

/// [`walk_image`] under a [`Map`], `game::draw_in` maps page-space scenes
/// into a game-field rect with the y-flip this exists for.
pub(crate) fn walk_image_m(v: &Inspect, m: &Map, out: &mut Vec<LivePrim>) {
    walk_m(v, m, 0.0, 0.0, 0, out);
}

fn walk_m(v: &Inspect, m: &Map, ax: f64, ay: f64, depth: usize, out: &mut Vec<LivePrim>) {
    if depth > MAX_INSPECT_DEPTH {
        return;
    }
    match v {
        Inspect::Array(items) => {
            for item in items {
                walk_m(item, m, ax, ay, depth + 1, out);
            }
        }
        Inspect::Dict(fields) => {
            let kind = field(fields, "kind").and_then(str_of).unwrap_or("group");
            walk_node(fields, kind, m, ax, ay, depth, node_label("~", fields), out);
        }
        Inspect::Instance {
            type_name, fields, ..
        } => {
            let kind = field(fields, "kind")
                .and_then(str_of)
                .map(str::to_string)
                .unwrap_or_else(|| {
                    type_name
                        .rsplit("::")
                        .next()
                        .unwrap_or(type_name)
                        .to_lowercase()
                });
            let name = type_name.rsplit("::").next().unwrap_or(type_name);
            walk_node(
                fields,
                &kind,
                m,
                ax,
                ay,
                depth,
                node_label(name, fields),
                out,
            );
        }
        _ => {}
    }
}

/// The identity [`Map`], the walk's state inside a `Tf` bracket (the
/// bracket's own matrix carries everything).
const IDENTITY_MAP: Map = Map {
    kx: 1.0,
    ky: 1.0,
    bx: 0.0,
    by: 0.0,
};

/// One named-field node (dict or instance) once `kind` is known; `node` is
/// the producing node's label, carried onto every prim it emits. The
/// node's `at`/`spin`/`zoom` are its frame for the subtree: translate
/// accumulates in source space (`ax`/`ay`), `zoom` folds into the map,
/// `spin` can't bake, it emits a `Tf` bracket holding the accumulated
/// map ∘ T·R·S and the subtree walks in local space under identity.
fn walk_node(
    fields: &[(String, Inspect)],
    kind: &str,
    m: &Map,
    ax: f64,
    ay: f64,
    depth: usize,
    node: String,
    out: &mut Vec<LivePrim>,
) {
    // A faded group draws into a layer of its own (H4, the owner's
    // choice over multiplying alpha down): a `Layer` head covering the
    // group's prims. At alpha 1 the walk emits nothing extra.
    if kind == "group" {
        let alpha = field(fields, "alpha").and_then(num).unwrap_or(1.0);
        if alpha < 1.0 {
            let mut inner = Vec::new();
            walk_node_framed(fields, kind, m, ax, ay, depth, node.clone(), &mut inner);
            out.push(LivePrim { prim: DrawPrim::Layer { alpha: alpha.max(0.0), n: inner.len() }, node });
            out.extend(inner);
            return;
        }
    }
    walk_node_framed(fields, kind, m, ax, ay, depth, node, out);
}

/// [`walk_node`] after the layer question: the node's frame (`at`,
/// `spin`, `zoom`), then its kind.
#[allow(clippy::too_many_arguments)]
fn walk_node_framed(
    fields: &[(String, Inspect)],
    kind: &str,
    m: &Map,
    ax: f64,
    ay: f64,
    depth: usize,
    node: String,
    out: &mut Vec<LivePrim>,
) {
    let (ax, ay) = match field(fields, "at") {
        Some(Inspect::Array(at)) => (
            ax + at.first().and_then(num).unwrap_or(0.0),
            ay + at.get(1).and_then(num).unwrap_or(0.0),
        ),
        _ => (ax, ay),
    };
    // r[impl game.scene.tf.pose]
    let spin = num_field(fields, "spin");
    let zoom = field(fields, "zoom").and_then(num).unwrap_or(1.0);
    if spin != 0.0 {
        let mm = mat_mul(m.affine(), trs_affine(ax, ay, spin, zoom));
        let mut inner = Vec::new();
        node_body(
            fields,
            kind,
            &IDENTITY_MAP,
            0.0,
            0.0,
            depth,
            node.clone(),
            &mut inner,
        );
        out.push(LivePrim {
            prim: DrawPrim::Tf { m: mm, n: inner.len() },
            node,
        });
        out.extend(inner);
        return;
    }
    if zoom != 1.0 {
        let (bx, by) = m.pt(ax, ay);
        let m2 = Map {
            kx: m.kx * zoom,
            ky: m.ky * zoom,
            bx,
            by,
        };
        node_body(fields, kind, &m2, 0.0, 0.0, depth, node, out);
        return;
    }
    node_body(fields, kind, m, ax, ay, depth, node, out);
}

/// The kind dispatch of [`walk_node`], after the node's frame applied.
/// `ax`/`ay` accumulate `at` offsets in source space.
fn node_body(
    fields: &[(String, Inspect)],
    kind: &str,
    m: &Map,
    ax: f64,
    ay: f64,
    depth: usize,
    node: String,
    out: &mut Vec<LivePrim>,
) {
    let mut push = |prim| {
        out.push(LivePrim {
            prim,
            node: node.clone(),
        })
    };
    match kind {
        "rect" => {
            let (x, y) = m.pt(num_field(fields, "x") + ax, num_field(fields, "y") + ay);
            push(DrawPrim::Rect {
                x,
                y,
                w: m.w(num_field(fields, "w")),
                h: m.h(num_field(fields, "h")),
                fill: field(fields, "fill").and_then(color_of),
                stroke: stroke_of(fields).map(|(c, w)| (c, m.s(w))),
                hatch: hatch_of(fields, m),
            });
        }
        "ellipse" | "circle" => {
            let (x, y) = m.pt(num_field(fields, "x") + ax, num_field(fields, "y") + ay);
            push(DrawPrim::Ellipse {
                x,
                y,
                w: m.w(num_field(fields, "w")),
                h: m.h(num_field(fields, "h")),
                fill: field(fields, "fill").and_then(color_of),
                stroke: stroke_of(fields).map(|(c, w)| (c, m.s(w))),
                hatch: hatch_of(fields, m),
            });
        }
        // `arrow` is a line with a head; `dashed` a path with a dash
        // pattern -- the `Img` variants that spell the optional fields
        // (`head`, `dash`/`gap`) a plain `line`/`path` dict may also carry
        "line" | "arrow" => {
            let (x, y) = m.pt(num_field(fields, "x") + ax, num_field(fields, "y") + ay);
            let (x2, y2) = m.pt(num_field(fields, "x2") + ax, num_field(fields, "y2") + ay);
            push(DrawPrim::Line {
                x,
                y,
                x2,
                y2,
                stroke: stroke_of(fields).map(|(c, w)| (c, m.s(w))),
                dash: dash_of(fields).map(|(d, g)| (m.s(d), m.s(g))),
                head: m.s(num_field(fields, "head")),
            });
        }
        "path" | "poly" | "dashed" => {
            let points: Vec<(f64, f64)> = field(fields, "points")
                .and_then(|v| match v {
                    Inspect::Array(items) => Some(
                        items
                            .iter()
                            .filter_map(|p| match p {
                                Inspect::Array(xy) if xy.len() >= 2 => {
                                    Some(m.pt(num(&xy[0])? + ax, num(&xy[1])? + ay))
                                }
                                _ => None,
                            })
                            .collect(),
                    ),
                    _ => None,
                })
                .unwrap_or_default();
            if !points.is_empty() {
                push(DrawPrim::Path {
                    points,
                    closed: field(fields, "closed").and_then(bool_of).unwrap_or(false),
                    fill: field(fields, "fill").and_then(color_of),
                    stroke: stroke_of(fields).map(|(c, w)| (c, m.s(w))),
                    dash: dash_of(fields).map(|(d, g)| (m.s(d), m.s(g))),
                    hatch: hatch_of(fields, m),
                });
            }
        }
        "text" | "ctext" => {
            let (x, y) = m.pt(num_field(fields, "x") + ax, num_field(fields, "y") + ay);
            push(DrawPrim::Text {
                x,
                y,
                text: field(fields, "text")
                    .and_then(str_of)
                    .unwrap_or_default()
                    .to_string(),
                size: m.s(num_field(fields, "size")),
                fill: field(fields, "fill").and_then(color_of),
                // `ctext` is `text` centred on x, the `Img::Ctext` spelling of
                // the dict form's `align = "center"`.
                align: if kind == "ctext" {
                    Some("center".to_string())
                } else {
                    field(fields, "align").and_then(str_of).map(str::to_string)
                },
                weight: text_weight(fields),
                family: text_family(fields),
                stretch: text_stretch(fields),
            });
        }
        "prose" | "typst" | "doc" => {
            let markup = field(fields, "text")
                .or_else(|| field(fields, "markup"))
                .and_then(str_of)
                .unwrap_or_default()
                .to_string();
            if !markup.is_empty() {
                let (x, y) = m.pt(num_field(fields, "x") + ax, num_field(fields, "y") + ay);
                push(DrawPrim::Prose {
                    x,
                    y,
                    w: field(fields, "w").and_then(num).map(|w| m.w(w)),
                    markup,
                    alpha: field(fields, "alpha").and_then(num),
                });
            }
        }
        // One inline Typst equation, the `prose` bake with `text` wrapped in
        // `$..$`, so a figure label doesn't spend a paragraph node on `x_i`.
        // `size` scales through Typst's text size; absent it follows the page.
        "math" => {
            let eq = field(fields, "text").and_then(str_of).unwrap_or_default();
            if !eq.is_empty() {
                let (x, y) = m.pt(num_field(fields, "x") + ax, num_field(fields, "y") + ay);
                let size = num_field(fields, "size");
                let markup = if size > 0.0 {
                    format!("#text(size: {}pt)[$ {} $]", m.s(size), eq)
                } else {
                    format!("$ {} $", eq)
                };
                push(DrawPrim::Prose {
                    x,
                    y,
                    w: None,
                    markup,
                    alpha: None,
                });
            }
        }
        "sprite" => {
            let (x, y) = m.pt(num_field(fields, "x") + ax, num_field(fields, "y") + ay);
            // `name` carries the sheet-frame ref, "deck#7" slices a
            // `grid 13x4` sprite card at asset resolution, same as a
            // `game::sprite("deck#7")` call.
            push(DrawPrim::Sprite {
                name: field(fields, "name")
                    .and_then(str_of)
                    .unwrap_or_default()
                    .to_string(),
                x,
                y,
                w: m.w(num_field(fields, "w")),
                h: m.h(num_field(fields, "h")),
                angle: num_field(fields, "angle"),
            });
        }
        "tile" => {
            let (x, y) = m.pt(num_field(fields, "x") + ax, num_field(fields, "y") + ay);
            push(DrawPrim::Tile {
                name: field(fields, "name")
                    .and_then(str_of)
                    .unwrap_or_default()
                    .to_string(),
                x,
                y,
                w: m.w(num_field(fields, "w")),
                h: m.h(num_field(fields, "h")),
                tile: m.w(num_field(fields, "tile")),
            });
        }
        "raster" => {
            let (x, y) = m.pt(num_field(fields, "x") + ax, num_field(fields, "y") + ay);
            match raster_pixels(fields) {
                Ok((px_w, px_h, rgba)) => {
                    // `w`/`h` <= 0 is the natural size, one bitmap pixel a
                    // scene px; one axis set keeps the aspect (`Sprite`'s rule)
                    // r[impl page.scene.raster.size]
                    let (w, h) = (num_field(fields, "w"), num_field(fields, "h"));
                    let (bw, bh) = (px_w as f64, px_h as f64);
                    let (w, h) = match (w > 0.0, h > 0.0) {
                        (true, true) => (w, h),
                        (true, false) => (w, w * bh / bw),
                        (false, true) => (h * bw / bh, h),
                        (false, false) => (bw, bh),
                    };
                    push(DrawPrim::Raster {
                        x,
                        y,
                        w: m.w(w),
                        h: m.h(h),
                        px_w,
                        px_h,
                        rgba,
                        smooth: field(fields, "smooth").and_then(bool_of).unwrap_or(false),
                    });
                }
                // a bitmap that cannot be read says why, where it would be
                // (the prose bake's rule for a Typst error)
                Err(why) => push(DrawPrim::Text {
                    x,
                    y,
                    text: format!("raster: {why}"),
                    size: m.s(11.0),
                    fill: Some([200, 80, 80, 255]),
                    align: None,
                    weight: None,
                    family: None,
                    stretch: None,
                }),
            }
        }
        "lowink" => {
            // A semantic bracket: walk the children normally, then turn
            // their flood-filled vector shapes into wireframe+hatch. The
            // transform is central here, so a kit never enumerates texture
            // lines by hand. Bookkeeping prims (`Tf`, `Layer`, `Poke`,
            // `View`) carry no fill and pass through with counts intact.
            let mut inner = Vec::new();
            if let Some(children) = field(fields, "children") {
                walk_m(children, m, ax, ay, depth + 1, &mut inner);
            }
            let scale = m.s(1.0).abs().max(0.1);
            for lp in &mut inner {
                lowink_prim(&mut lp.prim, scale);
            }
            out.extend(inner);
        }
        "poke" => {
            // Interactive region: the children draw as usual, and the
            // rect covering them becomes a `Poke` prim, the host hit-tests
            // pointer events against it and calls the binding's `respond`.
            // Emitted *before* the children so nested regions (which emit
            // later, deeper in the walk) win a last-match hit test.
            let on = field(fields, "on")
                .and_then(str_of)
                .unwrap_or_default()
                .to_string();
            let mut inner = Vec::new();
            if let Some(children) = field(fields, "children") {
                walk_m(children, m, ax, ay, depth + 1, &mut inner);
            }
            let b = bounds_of(&inner);
            if b[0] <= b[2] && b[1] <= b[3] && !on.is_empty() {
                push(DrawPrim::Poke {
                    x: b[0],
                    y: b[1],
                    w: b[2] - b[0],
                    h: b[3] - b[1],
                    on,
                    n: inner.len(),
                });
            }
            out.extend(inner);
        }
        // `Img::View`: a fixed viewport over the children, clipped at its
        // edges; the picture's frame is the view, not the content's bounds
        "view" => {
            let (x, y) = m.pt(num_field(fields, "x") + ax, num_field(fields, "y") + ay);
            let mut inner = Vec::new();
            if let Some(children) = field(fields, "children") {
                walk_m(children, m, ax, ay, depth + 1, &mut inner);
            }
            push(DrawPrim::View { x, y, w: m.w(num_field(fields, "w")), h: m.h(num_field(fields, "h")), n: inner.len() });
            out.extend(inner);
        }
        // `Img::Qr`, the same runs `game::qr` draws (H4: one code, two tracks)
        "qr" => {
            let data = field(fields, "data").and_then(str_of).unwrap_or_default().to_string();
            let fill = field(fields, "fill").and_then(color_of);
            let (x0, y0) = (num_field(fields, "x") + ax, num_field(fields, "y") + ay);
            game::qr_rects(&data, x0, y0, num_field(fields, "w"), |x, y, w, h| {
                let (x, y) = m.pt(x, y);
                push(DrawPrim::Rect { x, y, w: m.w(w), h: m.h(h), fill, stroke: None, hatch: None });
            });
        }
        // `Img::Cam`, the camera a scene asks for (`game::cam`'s node form).
        "cam" => {
            push(DrawPrim::Cam {
                x: num_field(fields, "x") + ax,
                y: num_field(fields, "y") + ay,
                zoom: field(fields, "zoom").and_then(num).unwrap_or(1.0),
            });
        }
        "table" => {
            // A named-field table (the kits' `table_view`): `cols`/`rows`
            // ride as data so a host with real tables skips the bitmap
            // bake entirely; `text`/`markup` stays the canvas fallback.
            let strs = |v: Option<&Inspect>| -> Vec<String> {
                match v {
                    Some(Inspect::Array(items)) => items
                        .iter()
                        .filter_map(|i| str_of(i).map(String::from))
                        .collect(),
                    _ => Vec::new(),
                }
            };
            let rows = match field(fields, "rows") {
                Some(Inspect::Array(rs)) => rs.iter().map(|r| strs(Some(r))).collect(),
                _ => Vec::new(),
            };
            let markup = field(fields, "text")
                .or_else(|| field(fields, "markup"))
                .and_then(str_of)
                .unwrap_or_default()
                .to_string();
            push(DrawPrim::Table {
                markup,
                w: field(fields, "w").and_then(num).map(|w| m.w(w)),
                cols: strs(field(fields, "cols")),
                rows,
                dropped: num_field(fields, "dropped") as usize,
            });
        }
        _ => {
            // A non-empty `text` on an unrecognized kind is a host-owned
            // prim, forward it (`kind` names the renderer). Children
            // still recurse, so a "group" loses nothing.
            let text = field(fields, "text").and_then(str_of).filter(|s| !s.is_empty());
            if let Some(text) = text {
                push(DrawPrim::Opaque {
                    kind: kind.to_string(),
                    text: text.to_string(),
                });
            }
            let children = field(fields, "children");
            if let Some(children) = children {
                walk_m(children, m, ax, ay, depth + 1, out);
            }
            // A node that draws nothing and holds nothing: the live pass
            // reports it instead of dropping it in silence (H4).
            if text.is_none() && children.is_none() && kind != "group" && kind != "pose" {
                note_unknown_kind(kind);
            }
        }
    }
}

thread_local! {
    /// Node kinds the walk met and could not draw, while the live pass
    /// asks (`Some`); `None` the rest of the time, so a game's per-frame
    /// `game::draw` walk records nothing.
    static UNKNOWN_KINDS: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

fn note_unknown_kind(kind: &str) {
    UNKNOWN_KINDS.with(|u| {
        if let Some(v) = u.borrow_mut().as_mut() {
            if !v.iter().any(|k| k == kind) {
                v.push(kind.to_string());
            }
        }
    });
}

/// Walk `value` as a picture and also answer the node kinds it held that
/// draw nothing (H4: a silent drop becomes a diagnostic).
fn walk_image_noting(value: &Inspect, out: &mut Vec<LivePrim>) -> Vec<String> {
    UNKNOWN_KINDS.with(|u| *u.borrow_mut() = Some(Vec::new()));
    walk_image(value, 0.0, 0.0, out);
    UNKNOWN_KINDS.with(|u| u.borrow_mut().take()).unwrap_or_default()
}

/// The 1-based line and column of `fn name(` in `body`, where a live fn's
/// diagnostic sits; `(1, 1)` when it is not found.
fn fn_site(body: &str, name: &str) -> (usize, usize) {
    let pat = format!("fn {name}(");
    match body.find(&pat) {
        Some(at) => {
            let line = body[..at].matches('\n').count() + 1;
            let col = at - body[..at].rfind('\n').map_or(0, |i| i + 1) + 1;
            (line, col)
        }
        None => (1, 1),
    }
}

/// `retain` for `n`-scoped prims: a dropped prim takes one slot out of
/// every covering `Tf`/`Poke` count. A dropped bracket head's children
/// re-home into the parent's range — they were already counted in it —
/// so the rule is just "each dropped prim decrements each open count".
fn retain_scoped(prims: &mut Vec<LivePrim>, mut keep: impl FnMut(&LivePrim) -> bool) {
    // Open brackets: prims left in range + the head's kept index.
    let mut scopes: Vec<(usize, usize)> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while j < prims.len() {
        let keep_it = keep(&prims[j]);
        // j consumes one slot of every range it's inside; a drop also
        // takes one out of the surviving count (the head's `n` lives
        // at its already-written index, before `i`).
        for (left, h) in &mut scopes {
            *left = left.saturating_sub(1);
            if !keep_it {
                match &mut prims[*h].prim {
                    DrawPrim::Tf { n, .. } | DrawPrim::Poke { n, .. } | DrawPrim::Layer { n, .. } | DrawPrim::View { n, .. } => *n -= 1,
                    _ => {}
                }
            }
        }
        scopes.retain(|(left, _)| *left > 0);
        if keep_it {
            match prims[j].prim {
                DrawPrim::Tf { n, .. } | DrawPrim::Poke { n, .. } | DrawPrim::Layer { n, .. } | DrawPrim::View { n, .. } if n > 0 => scopes.push((n, i)),
                _ => {}
            }
            if i != j {
                prims[i] = prims[j].clone();
            }
            i += 1;
        }
        j += 1;
    }
    prims.truncate(i);
}

/// `[x0, y0, x1, y1]` covering a flat prim run, `Tf` brackets composed:
/// each prim's bounds grow under the affine the covering `Tf`s give it.
/// `n` scopes a bracket; a `Tf` itself draws nothing.
fn bounds_of(prims: &[LivePrim]) -> [f64; 4] {
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    // (exclusive end index, accumulated matrix) — deepest last.
    let mut tfs: Vec<(usize, [f64; 6])> = Vec::new();
    // a view's children measure as its rect: skip them
    let mut skip_to = 0;
    for (i, lp) in prims.iter().enumerate() {
        while tfs.last().is_some_and(|(end, _)| i >= *end) {
            tfs.pop();
        }
        if i < skip_to {
            continue;
        }
        let cur = tfs.last().map(|(_, m)| *m).unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        match &lp.prim {
            DrawPrim::Tf { m, n } => tfs.push((i + n + 1, mat_mul(cur, *m))),
            DrawPrim::View { n, .. } => {
                prim_grow(&mut b, &lp.prim, &cur);
                skip_to = i + n + 1;
            }
            p => prim_grow(&mut b, p, &cur),
        }
    }
    b
}

/// Union one prim's drawn bounds into `b` (`[x0, y0, x1, y1]`), the
/// per-prim half of [`bounds_of`], shared with the `poke` node's region
/// measure. `m` is the covering `Tf` stack's composed affine; the prim's
/// rect is grown in its four transformed corners. Text/prose heights are
/// estimates; the fit only needs to be close.
pub(crate) fn prim_grow(b: &mut [f64; 4], p: &DrawPrim, m: &[f64; 6]) {
    let mut grow = |x0: f64, y0: f64, x1: f64, y1: f64| {
        for (x, y) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)] {
            let (x, y) = mat_pt(*m, x, y);
            b[0] = b[0].min(x);
            b[1] = b[1].min(y);
            b[2] = b[2].max(x);
            b[3] = b[3].max(y);
        }
    };
    match p {
        DrawPrim::Rect { x, y, w, h, .. }
        | DrawPrim::Ellipse { x, y, w, h, .. }
        | DrawPrim::Sprite { x, y, w, h, .. }
        | DrawPrim::Tile { x, y, w, h, .. }
        | DrawPrim::Raster { x, y, w, h, .. }
        | DrawPrim::View { x, y, w, h, .. } => grow(*x, *y, x + w, y + h),
        DrawPrim::Line { x, y, x2, y2, .. } => grow(x.min(*x2), y.min(*y2), x.max(*x2), y.max(*y2)),
        DrawPrim::Path { points, .. } => {
            for (x, y) in points {
                grow(*x, *y, *x, *y)
            }
        }
        DrawPrim::Text {
            x, y, text, size, ..
        // `y` is the lower edge of the text box: the glyphs sit above it
        } => grow(*x, y - size, x + text.len() as f64 * size * 0.6, *y),
        DrawPrim::Prose {
            x, y, w, markup, ..
        } => {
            let lines = markup.lines().count().max(1) as f64;
            grow(*x, *y, x + w.unwrap_or(200.0), y + lines * 22.0 + 12.0)
        }
        DrawPrim::Table { w, rows, .. } => grow(
            0.0,
            0.0,
            w.unwrap_or(280.0),
            (rows.len() as f64 + 1.0) * 28.0,
        ),
        // Host-drawn payloads, camera control and click affordances own
        // no geometry the layer can measure. `Poke`'s rect covers its
        // children, so they already contribute everything it could;
        // `Tf` never reaches here, [`bounds_of`] opens it as a bracket.
        DrawPrim::Opaque { .. }
        | DrawPrim::Cam { .. }
        | DrawPrim::Expand { .. }
        | DrawPrim::Tf { .. }
        | DrawPrim::Layer { .. }
        | DrawPrim::Poke { .. } => {}
    }
}

/// `[x, y, w, h]` covering everything a walked value would draw, the
/// answer `game::bounds` hands a present shim so it can fit any page's
/// scene into the field.
pub(crate) fn walk_bounds(v: &Inspect) -> [f64; 4] {
    let mut prims = Vec::new();
    walk_image(v, 0.0, 0.0, &mut prims);
    let b = bounds_of(&prims);
    if b[0] > b[2] {
        [0.0, 0.0, 0.0, 0.0]
    } else {
        [b[0], b[1], b[2] - b[0], b[3] - b[1]]
    }
}

/// `Name { f: v, … }`, one node's fields, scalars inlined, capped so a
/// fat node can't flood the status line.
fn node_label(name: &str, fields: &[(String, Inspect)]) -> String {
    let inner = fields
        .iter()
        .map(|(k, v)| format!("{k}: {}", inspect_inline(v)))
        .collect::<Vec<_>>()
        .join(", ");
    let mut label = format!("{name} {{{inner}}}");
    if label.len() > 120 {
        let mut end = 117;
        while !label.is_char_boundary(end) {
            end -= 1;
        }
        label.truncate(end);
        label.push_str("…}");
    }
    label
}

/// One-line form of an `Inspect` scalar; containers abbreviate.
fn inspect_inline(v: &Inspect) -> String {
    match v {
        Inspect::Null => "null".into(),
        Inspect::Bool(b) => b.to_string(),
        Inspect::Int(i) => i.to_string(),
        Inspect::Float(f) => shared::float_text(*f),
        Inspect::Dec(d) => d.clone(),
        Inspect::Str(s) => format!("{s:?}"),
        Inspect::Array(a) => format!("[{}]", a.len()),
        Inspect::Ints(a) => format!("[{}]", a.len()),
        Inspect::Floats(a) => format!("[{}]", a.len()),
        Inspect::Dict(_) => "{…}".into(),
        Inspect::Instance {
            type_name, fields, ..
        } => {
            if type_name == "Template" {
                if let Some(rendered) = render_template_inspect(fields, inspect_inline) {
                    return format!("t{rendered:?}");
                }
            }
            format!(
                "{}{{…}}",
                type_name.rsplit("::").next().unwrap_or(type_name)
            )
        }
        Inspect::Fn(_) => "fn".into(),
        Inspect::Raised(e) => format!("raise {}", inspect_inline(e)),
        Inspect::Table { cols, rows, .. } => format!("<table {}×{}>", cols.len(), rows.len()),
        Inspect::Other | Inspect::Cycle => "?".into(),
    }
}

/// A `show_*` fn name, a plain identifier, so a check's generated body
/// (named after its text, e.g. `show_x() is 3`) never matches.
fn is_show_name(n: &str) -> bool {
    n.starts_with("show_") && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Typst for a `show_*` value that isn't a drawing: an array of structs
/// is a table (one row per element, one column per field), anything
/// else its written form as a raw block.
pub fn show_markup(v: &Inspect) -> String {
    let lit = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
    if let Inspect::Array(rows) = v {
        let cols = match rows.first() {
            Some(Inspect::Instance { fields, .. }) => {
                fields.iter().map(|(k, _)| k.clone()).collect::<Vec<_>>()
            }
            _ => Vec::new(),
        };
        let uniform = !cols.is_empty()
            && rows.iter().all(|r| {
                matches!(r, Inspect::Instance { fields, .. }
                    if fields.len() == cols.len()
                        && fields.iter().zip(&cols).all(|((k, _), c)| k == c))
            });
        if uniform {
            let mut cards: Vec<String> =
                cols.iter().map(|c| format!("strong({})", lit(c))).collect();
            for r in rows {
                if let Inspect::Instance { fields, .. } = r {
                    for (_, card) in fields {
                        let text = match card {
                            Inspect::Str(s) => s.clone(),
                            other => value_text(other),
                        };
                        cards.push(lit(&text));
                    }
                }
            }
            return format!(
                "#set text(size: 20pt)\n#table(columns: {}, inset: 8pt, stroke: 0.6pt + gray, {})",
                cols.len(),
                cards.join(", ")
            );
        }
    }
    format!(
        "#set text(size: 20pt)\n#raw({}, block: true)",
        lit(&value_text(v))
    )
}

/// A `DataFrame` flattened to display cards, mirrors `lina::vm::TableData`
/// (which only exists under `mimas/dataframe`) so the `show_*` table path
/// compiles either way; without the feature no frame ever arrives.
pub(crate) struct TableView {
    pub cols: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub dropped: usize,
}

#[cfg(feature = "pl")]
fn df_table_of(v: &lina::vm::Val) -> Option<TableView> {
    v.as_dataframe().map(|d| {
        let t = lina::vm::table_data(&d, 40);
        TableView {
            cols: t.cols,
            rows: t.rows,
            dropped: t.dropped,
        }
    })
}

#[cfg(not(feature = "pl"))]
fn df_table_of(_: &lina::vm::Val) -> Option<TableView> {
    None
}

/// Typst for a `show_*` on a bare `DataFrame`, the same `#table` shape
/// `show_markup` gives uniform struct rows, plus a `… N more rows` footer
/// when the cap cut the frame short.
fn df_markup(t: &TableView) -> String {
    let lit = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
    let mut cards: Vec<String> = t
        .cols
        .iter()
        .map(|c| format!("strong({})", lit(c)))
        .collect();
    // r[impl app.meaning.sign.table]
    // A row of negative weight is a removal: the whole row takes the
    // meaning palette's sign color (host/web/src/meaning.ts) and its
    // weight goes bold. The `-1` still says it; the color only makes it
    // faster to read. `mpneg` picks the light or dark token by the ink
    // the host typesets with, so a theme flip (which re-bakes on the
    // new ink) keeps it legible.
    let w_col = t.cols.iter().position(|c| c == "w");
    let negative = |s: &str| s.starts_with('-') && s[1..].replace('_', "").parse::<f64>().is_ok_and(|v| v > 0.0);
    let mut any_neg = false;
    for r in &t.rows {
        let neg = w_col.and_then(|i| r.get(i)).is_some_and(|w| negative(w));
        any_neg |= neg;
        cards.extend(r.iter().enumerate().map(|(i, c)| match neg {
            true if Some(i) == w_col => format!("mpneg(strong({}))", lit(c)),
            true => format!("mpneg({})", lit(c)),
            false => lit(c),
        }));
    }
    let footer = if t.dropped > 0 {
        format!("\n#align(center)[… {} more rows]", t.dropped)
    } else {
        String::new()
    };
    let mpneg = if any_neg {
        "#let mpneg(s) = context { let (r, g, b, ..) = text.fill.rgb().components(); \
         text(fill: if r + g + b < 150% { rgb(\"#c4162a\") } else { rgb(\"#ff7b7b\") }, s) }\n"
    } else {
        ""
    };
    format!(
        "#set text(size: 20pt)\n{mpneg}#table(columns: {}, inset: 8pt, stroke: 0.6pt + gray, {}){}",
        t.cols.len().max(1),
        cards.join(", "),
        footer
    )
}

/// A value as source-like text, what a `show_*` fn prints and table cards
/// hold: `3`, `2.5`, `"hi"`, `[1, 2]`, `P { a = 1 }`.
pub fn value_text(v: &Inspect) -> String {
    value_text_at(v, 0)
}

fn value_text_at(v: &Inspect, depth: usize) -> String {
    if depth > MAX_INSPECT_DEPTH {
        return "…".into();
    }
    match v {
        Inspect::Null => "none".into(),
        Inspect::Bool(b) => b.to_string(),
        Inspect::Int(i) => i.to_string(),
        Inspect::Float(f) => shared::float_text(*f),
        Inspect::Dec(d) => d.clone(),
        Inspect::Str(s) => format!("{s:?}"),
        Inspect::Array(a) => {
            format!(
                "[{}]",
                a.iter()
                    .map(|v| value_text_at(v, depth + 1))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        }
        Inspect::Ints(a) => format!(
            "[{}]",
            a.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(", ")
        ),
        Inspect::Floats(a) => format!(
            "[{}]",
            a.iter()
                .map(|x| shared::float_text(*x))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Inspect::Dict(kv) => format!(
            "{{{}}}",
            kv.iter()
                .map(|(k, v)| format!("{k:?}: {}", value_text_at(v, depth + 1)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Inspect::Instance {
            type_name, fields, ..
        } => {
            if type_name == "Template" {
                if let Some(rendered) =
                    render_template_inspect(fields, |x| value_text_at(x, depth + 1))
                {
                    return format!("t{rendered:?}");
                }
            }
            if fields.is_empty() {
                type_name.clone()
            } else {
                format!(
                    "{type_name} {{ {} }}",
                    fields
                        .iter()
                        .map(|(k, v)| format!("{k} = {}", value_text_at(v, depth + 1)))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
        }
        Inspect::Fn(_) => "fn".into(),
        Inspect::Raised(e) => format!("raise {}", value_text_at(e, depth + 1)),
        Inspect::Table { cols, rows, .. } => format!("<table {}×{}>", cols.len(), rows.len()),
        Inspect::Other | Inspect::Cycle => "…".into(),
    }
}

fn field<'a>(fields: &'a [(String, Inspect)], name: &str) -> Option<&'a Inspect> {
    fields.iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

fn str_of(v: &Inspect) -> Option<&str> {
    match v {
        Inspect::Str(s) => Some(s),
        _ => None,
    }
}

fn num(v: &Inspect) -> Option<f64> {
    match v {
        Inspect::Int(i) => Some(*i as f64),
        Inspect::Float(f) => Some(*f),
        _ => None,
    }
}

fn bool_of(v: &Inspect) -> Option<bool> {
    match v {
        Inspect::Bool(b) => Some(*b),
        _ => None,
    }
}

fn num_field(fields: &[(String, Inspect)], name: &str) -> f64 {
    field(fields, name).and_then(num).unwrap_or(0.0)
}

/// Optional font metadata on a text node. The scene language has no
/// optional fields, so the normal values (400, empty family, width 100)
/// mean "absent": they are what the renderer already used. Numbers clamp
/// into the CSS range instead of faulting a drawing program.
fn text_weight(fields: &[(String, Inspect)]) -> Option<f64> {
    let w = field(fields, "weight").and_then(num)?;
    if !w.is_finite() {
        return None;
    }
    let w = w.round().clamp(100.0, 900.0);
    (w != 400.0).then_some(w)
}

fn text_family(fields: &[(String, Inspect)]) -> Option<String> {
    field(fields, "family")
        .or_else(|| field(fields, "font_family"))
        .and_then(str_of)
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .map(str::to_string)
}

fn text_stretch(fields: &[(String, Inspect)]) -> Option<f64> {
    let w = field(fields, "stretch")
        .or_else(|| field(fields, "width"))
        .and_then(num)?;
    if !w.is_finite() {
        return None;
    }
    let w = ((w * 10.0).round() / 10.0).clamp(50.0, 200.0);
    (w != 100.0).then_some(w)
}

fn stroke_of(fields: &[(String, Inspect)]) -> Option<([u8; 4], f64)> {
    let color = field(fields, "stroke").and_then(color_of)?;
    let w = num_field(fields, "stroke_w");
    Some((color, if w > 0.0 { w } else { 1.0 }))
}

/// `dash = 4.0px, gap = 3.0px` → a dash pattern; a `dash` with no (or a
/// zero) `gap` repeats the dash length as the gap. No positive `dash`
/// means solid.
fn dash_of(fields: &[(String, Inspect)]) -> Option<(f64, f64)> {
    let d = num_field(fields, "dash");
    if d <= 0.0 {
        return None;
    }
    let g = num_field(fields, "gap");
    Some((d, if g > 0.0 { g } else { d }))
}

fn inspect_fields(v: &Inspect) -> Option<&[(String, Inspect)]> {
    match v {
        Inspect::Dict(fields) | Inspect::Instance { fields, .. } => Some(fields),
        _ => None,
    }
}

/// Read first-class hatch metadata. The typed `Img` vocabulary spells the
/// fields flat (`hatch = "diagonal"`, `hatch_spacing`, ...); hosts and
/// dictionaries may equivalently nest them (`hatch = { angle, spacing }`).
/// Orientation words give the print-graph meanings; a nonzero
/// `hatch_angle` overrides them. Lengths scale with the scene map.
fn hatch_of(fields: &[(String, Inspect)], m: &Map) -> Option<HatchFill> {
    let mut present = false;
    let mut angle = std::f64::consts::FRAC_PI_4;
    let mut spacing = 6.0;
    let mut width = 1.0;
    let mut color = None;
    let mut dash = None;
    let mut cross = false;

    if let Some(hv) = field(fields, "hatch") {
        match hv {
            Inspect::Str(name) => {
                let name = name.trim().to_ascii_lowercase();
                if !name.is_empty() && name != "none" && name != "solid" {
                    present = true;
                    angle = match name.as_str() {
                        "horizontal" | "h" => 0.0,
                        "vertical" | "v" => std::f64::consts::FRAC_PI_2,
                        "back" | "back-diagonal" | "backward" => -std::f64::consts::FRAC_PI_4,
                        "cross" => {
                            cross = true;
                            std::f64::consts::FRAC_PI_4
                        }
                        _ => std::f64::consts::FRAC_PI_4,
                    };
                }
            }
            Inspect::Bool(on) => present = *on,
            Inspect::Int(a) => {
                present = true;
                angle = *a as f64;
            }
            Inspect::Float(a) => {
                present = true;
                angle = *a;
            }
            Inspect::Dict(_) | Inspect::Instance { .. } => {
                present = true;
                if let Some(hf) = inspect_fields(hv) {
                    if let Some(a) = field(hf, "angle").and_then(num) {
                        angle = a;
                    }
                    if let Some(v) = field(hf, "spacing").and_then(num) {
                        spacing = v;
                    }
                    if let Some(v) = field(hf, "width").and_then(num) {
                        width = v;
                    }
                    color = field(hf, "color").and_then(color_of);
                    if let Some((d, g)) = dash_of(hf) {
                        dash = Some((d, g));
                    }
                    cross = field(hf, "cross").and_then(bool_of).unwrap_or(cross);
                }
            }
            _ => {}
        }
    }
    if !present {
        return None;
    }

    // Flat fields override the nested form. Because the typed enum always
    // carries its defaults, only a nonzero angle is an override; zero-angle
    // horizontal is already the `hatch = "horizontal"` spelling.
    let a = num_field(fields, "hatch_angle");
    if a != 0.0 && a.is_finite() {
        angle = a;
    }
    let v = num_field(fields, "hatch_spacing");
    if v > 0.0 {
        spacing = v;
    }
    let v = num_field(fields, "hatch_width");
    if v > 0.0 {
        width = v;
    }
    if let Some(c) = field(fields, "hatch_color").and_then(color_of) {
        color = Some(c);
    }
    let d = num_field(fields, "hatch_dash");
    if d > 0.0 {
        let g = num_field(fields, "hatch_gap");
        dash = Some((d, if g > 0.0 { g } else { d }));
    }
    if field(fields, "hatch_cross").and_then(bool_of).unwrap_or(false) {
        cross = true;
    }
    if !angle.is_finite() {
        angle = std::f64::consts::FRAC_PI_4;
    }
    Some(HatchFill {
        angle,
        spacing: m.s(spacing.max(0.5)),
        width: m.s(width.max(0.1)),
        color,
        dash: dash.map(|(d, g)| (m.s(d), m.s(g))),
        cross,
    })
}

/// The deterministic texture one solid colour becomes in low ink. Equal
/// colours get equal marks; unlike colours spread over angle, spacing and
/// dash so state survives the colour-to-texture translation. The same
/// hash lives in `host/web/src/app/hatch.ts` for browser-side transforms.
fn lowink_hatch(c: [u8; 4], scale: f64) -> HatchFill {
    let q = (c[0] as usize * 3 + c[1] as usize * 5 + c[2] as usize * 7 + c[3] as usize * 11) % 997;
    let angle = [
        std::f64::consts::FRAC_PI_4,
        0.0,
        std::f64::consts::FRAC_PI_2,
        -std::f64::consts::FRAC_PI_4,
        std::f64::consts::FRAC_PI_6,
        std::f64::consts::FRAC_PI_6 * 5.0,
    ][q % 6];
    let spacing = [5.0, 7.0, 4.0, 6.0, 4.5, 7.5][(q / 6) % 6] * scale;
    let dash = match q % 3 {
        1 => Some((4.0 * scale, 2.0 * scale)),
        2 => Some((1.5 * scale, 2.0 * scale)),
        _ => None,
    };
    HatchFill { angle, spacing, width: scale.max(0.1), color: Some(c), dash, cross: false }
}

fn lowink_shape(
    fill: &mut Option<[u8; 4]>,
    stroke: &mut Option<([u8; 4], f64)>,
    hatch: &mut Option<HatchFill>,
    scale: f64,
) {
    let Some(c) = *fill else { return };
    if c[3] < 8 {
        return;
    }
    match hatch {
        Some(h) if h.color.is_none() => h.color = Some(c),
        None => *hatch = Some(lowink_hatch(c, scale)),
        _ => {}
    }
    if stroke.is_none() {
        *stroke = Some((c, scale.max(0.5)));
    }
    *fill = None;
}

/// Remove flood fills from one vector shape and replace them with a
/// wireframe plus deterministic texture. Open strokes, text, bitmaps and
/// host payloads already are low-ink and pass through unchanged.
pub(crate) fn lowink_prim(p: &mut DrawPrim, scale: f64) {
    match p {
        DrawPrim::Rect { fill, stroke, hatch, .. }
        | DrawPrim::Ellipse { fill, stroke, hatch, .. }
        | DrawPrim::Path { fill, stroke, hatch, .. } => lowink_shape(fill, stroke, hatch, scale),
        _ => {}
    }
}

fn hatch_poly(p: &DrawPrim) -> Option<Vec<(f64, f64)>> {
    match p {
        DrawPrim::Rect { x, y, w, h, .. } => Some(vec![(*x, *y), (x + w, *y), (x + w, y + h), (*x, y + h)]),
        DrawPrim::Ellipse { x, y, w, h, .. } => {
            let (cx, cy) = (x + w / 2.0, y + h / 2.0);
            let (rx, ry) = ((w / 2.0).abs(), (h / 2.0).abs());
            Some(
                (0..96)
                    .map(|i| {
                        let a = i as f64 / 96.0 * std::f64::consts::TAU;
                        (cx + a.cos() * rx, cy + a.sin() * ry)
                    })
                    .collect(),
            )
        }
        DrawPrim::Path { points, .. } if points.len() >= 3 => Some(points.clone()),
        _ => None,
    }
}

/// Deterministic hatch scanlines clipped to a simple polygon. Endpoint
/// intersections are inclusive and then deduplicated: the strict half-open
/// scanline rule loses whole stripes when floating error places both of an
/// ellipse's crossings a hair outside its edge parameters.
fn clipped_hatch_segments(
    poly: &[(f64, f64)],
    angle: f64,
    spacing: f64,
) -> Vec<((f64, f64), (f64, f64))> {
    if poly.len() < 3 || spacing <= 0.0 {
        return Vec::new();
    }
    let (ux, uy) = (angle.cos(), angle.sin());
    let (nx, ny) = (-uy, ux);
    let c_of = |(x, y): (f64, f64)| x * nx + y * ny;
    let c0 = poly.iter().copied().map(c_of).fold(f64::INFINITY, f64::min);
    let c1 = poly.iter().copied().map(c_of).fold(f64::NEG_INFINITY, f64::max);
    let mut out = Vec::new();
    let mut c = ((c0 - 1e-7) / spacing).ceil() * spacing;
    while c <= c1 + 1e-7 {
        let mut hit = Vec::new();
        for i in 0..poly.len() {
            let a = poly[i];
            let b = poly[(i + 1) % poly.len()];
            let (ca, cb) = (c_of(a), c_of(b));
            if c < ca.min(cb) - 1e-9 || c > ca.max(cb) + 1e-9 {
                continue;
            }
            let den = cb - ca;
            if den.abs() < 1e-12 {
                continue;
            }
            let t = ((c - ca) / den).clamp(0.0, 1.0);
            let p = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            hit.push((p.0 * ux + p.1 * uy, p));
        }
        hit.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut ded: Vec<(f64, (f64, f64))> = Vec::new();
        for q in hit {
            let dup = ded.last().is_some_and(|last| {
                let dx = q.1.0 - last.1.0;
                let dy = q.1.1 - last.1.1;
                dx * dx + dy * dy <= 1e-10
            });
            if !dup {
                ded.push(q);
            }
        }
        for pair in ded.chunks_exact(2) {
            if pair[1].0 - pair[0].0 > 1e-4 {
                out.push((pair[0].1, pair[1].1));
            }
        }
        c += spacing;
    }
    out
}

/// Expand hatch metadata to ordinary vector lines for a host whose shape
/// primitive has no clip+pattern operation. The base shape keeps its fill
/// as the hatch background; lines carry the hatch width, dash and colour
/// (`color`, else stroke, else fill). Everything stays in scene units, so
/// a host affine scales the geometry rather than pixels.
pub fn expand_hatch_prim(p: &DrawPrim) -> Vec<DrawPrim> {
    let (base, hatch) = match p {
        DrawPrim::Rect { hatch: Some(h), .. } | DrawPrim::Ellipse { hatch: Some(h), .. } | DrawPrim::Path { hatch: Some(h), .. } => {
            let mut base = p.clone();
            match &mut base {
                DrawPrim::Rect { hatch, .. } | DrawPrim::Ellipse { hatch, .. } | DrawPrim::Path { hatch, .. } => *hatch = None,
                _ => {}
            }
            (base, *h)
        }
        _ => return vec![p.clone()],
    };
    let Some(poly) = hatch_poly(p) else { return vec![base] };
    let (fill, stroke) = match &base {
        DrawPrim::Rect { fill, stroke, .. } | DrawPrim::Ellipse { fill, stroke, .. } | DrawPrim::Path { fill, stroke, .. } => (*fill, *stroke),
        _ => (None, None),
    };
    let color = hatch.color.or_else(|| stroke.map(|(c, _)| c)).or(fill);
    let painted = fill.is_some() || stroke.is_some();
    let mut out = Vec::new();
    if painted {
        out.push(base.clone());
    }
    let Some(color) = color else { return out };
    let angles = if hatch.cross { vec![hatch.angle, hatch.angle + std::f64::consts::FRAC_PI_2] } else { vec![hatch.angle] };
    for angle in angles {
        for (a, b) in clipped_hatch_segments(&poly, angle, hatch.spacing.max(0.5)) {
            out.push(DrawPrim::Line {
                x: a.0,
                y: a.1,
                x2: b.0,
                y2: b.1,
                stroke: Some((color, hatch.width.max(0.1))),
                dash: hatch.dash,
                head: 0.0,
            });
        }
    }
    out
}

/// `"#rgb"`/`"#rrggbb"`/`"#rrggbbaa"`, `[r,g,b,(a)]` floats-or-bytes, or an
/// `0xrrggbb` int → sRGB `[u8; 4]`.
/// The scene walk's colour reader: the shapes `ColorArg` takes for the
/// natives (hex strings, `0xrrggbb`, `[r, g, b(, a)]`, a `Color`), so a
/// node and a native accept the same colours (H4).
/// One raster pixel to straight RGBA. The int is `0xTTRRGGBB`: the low
/// three bytes are the colour, the way a scene's int colours read, and
/// the byte above them is the transparency. A plain `0xRRGGBB` is
/// opaque, and `-1` (every bit set) is clear.
pub fn raster_rgba(p: i64) -> [u8; 4] {
    [(p >> 16) as u8, (p >> 8) as u8, p as u8, 255 - (p >> 24) as u8]
}

/// An `Img::Raster` node's `cols` and `pixels` as `(px_w, px_h, rgba)`.
/// `pixels` is row-major with row 0 at the BOTTOM, like every scene
/// coordinate; the bytes come out top row first, the order a canvas
/// reads. `Err` names what is wrong with the two fields.
// r[impl page.scene.raster.rows]
// r[impl page.scene.raster.pixel]
// r[impl page.scene.raster.malformed]
fn raster_pixels(fields: &[(String, Inspect)]) -> Result<(u32, u32, Pixels), String> {
    let cols = match field(fields, "cols") {
        Some(Inspect::Int(c)) if *c > 0 => *c as usize,
        _ => return Err("cols must be a whole number above 0".into()),
    };
    let shape = |len: usize| -> Result<(usize, usize), String> {
        if len == 0 {
            return Err("pixels is empty".into());
        }
        if len % cols != 0 {
            return Err(format!("{len} pixels is not whole rows of {cols}"));
        }
        if len > MAX_RASTER_PIXELS {
            return Err(format!("{len} pixels is over the limit of {MAX_RASTER_PIXELS}"));
        }
        Ok((len / cols, len))
    };
    // The packed list is the hot shape: read one i64 per pixel and write
    // its four bytes. Nothing in the walk boxes an element.
    if let Some(Inspect::Ints(px)) = field(fields, "pixels") {
        let (rows, len) = shape(px.len())?;
        let mut rgba = vec![0u8; len * 4];
        for (r, row) in px.chunks(cols).enumerate() {
            // source row `r` counts up from the bottom
            let out = ((rows - 1 - r) * cols) * 4;
            for (c, p) in row.iter().enumerate() {
                rgba[out + c * 4..out + c * 4 + 4].copy_from_slice(&raster_rgba(*p));
            }
        }
        return Ok((cols as u32, rows as u32, rgba.into()));
    }
    // A long homogeneous float list reports the same fault the boxed
    // walk did, after the same shape checks and at the same first index.
    if let Some(Inspect::Floats(px)) = field(fields, "pixels") {
        shape(px.len())?;
        return Err("pixel 0 is not an int".into());
    }
    let Some(Inspect::Array(px)) = field(fields, "pixels") else {
        return Err("pixels must be a list of int".into());
    };
    let (rows, _) = shape(px.len())?;
    let mut rgba = vec![0u8; px.len() * 4];
    for (i, p) in px.iter().enumerate() {
        let Inspect::Int(p) = p else {
            return Err(format!("pixel {i} is not an int"));
        };
        let (r, c) = (i / cols, i % cols);
        let at = ((rows - 1 - r) * cols + c) * 4;
        rgba[at..at + 4].copy_from_slice(&raster_rgba(*p));
    }
    Ok((cols as u32, rows as u32, rgba.into()))
}

fn color_of(v: &Inspect) -> Option<[u8; 4]> {
    match v {
        Inspect::Instance { type_name, fields, .. } if type_name.rsplit("::").next() == Some("Color") => {
            let ch = |k: &str| field(fields, k).and_then(num);
            let c = |x: f64| (x * 255.0).round().clamp(0.0, 255.0) as u8;
            Some([c(ch("r")?), c(ch("g")?), c(ch("b")?), c(ch("a").unwrap_or(1.0))])
        }
        Inspect::Str(s) => parse_hex_color(s),
        Inspect::Int(i) => Some([(*i >> 16) as u8, (*i >> 8) as u8, *i as u8, 255]),
        Inspect::Array(xs) => {
            let vals: Vec<f64> = xs.iter().filter_map(num).collect();
            if vals.len() < 3 {
                return None;
            }
            let scale = if vals.iter().any(|v| *v > 1.0) {
                1.0
            } else {
                255.0
            };
            let c = |i: usize| (vals[i] * scale).round().clamp(0.0, 255.0) as u8;
            Some([c(0), c(1), c(2), vals.get(3).map(|_| c(3)).unwrap_or(255)])
        }
        _ => None,
    }
}

/// A hex colour: `#rgb`, `#rrggbb`, `#rrggbbaa`, or the bare 6- or
/// 8-digit forms (`"4ec9f5"`, what the world pages write). A bare 3-digit
/// string is not taken: too many words would read as colours.
// r[impl page.scene.color]
pub(crate) fn parse_hex_color(s: &str) -> Option<[u8; 4]> {
    let hex = match s.strip_prefix('#') {
        Some(h) => h,
        None if (s.len() == 6 || s.len() == 8) && s.bytes().all(|b| b.is_ascii_hexdigit()) => s,
        None => return None,
    };
    let byte = |i: usize| u8::from_str_radix(hex.get(i..i + 2)?, 16).ok();
    match hex.len() {
        3 => {
            let nib = |i: usize| {
                u8::from_str_radix(hex.get(i..i + 1)?, 16)
                    .ok()
                    .map(|v| v * 17)
            };
            Some([nib(0)?, nib(1)?, nib(2)?, 255])
        }
        6 => Some([byte(0)?, byte(2)?, byte(4)?, 255]),
        8 => Some([byte(0)?, byte(2)?, byte(4)?, byte(6)?]),
        _ => None,
    }
}

fn format_dataflow(g: &lina::vm::DataflowGraph) -> String {
    use lina::vm::NodeKind;
    let mut lines = vec![format!(
        "{}  {} nodes  {} wires",
        g.function_name,
        g.nodes.len(),
        g.edges.len()
    )];
    for (i, n) in g.nodes.iter().enumerate() {
        let kind = match n.kind {
            NodeKind::In => "in",
            NodeKind::Out => "out",
            NodeKind::Op => "op",
        };
        lines.push(format!("  [{kind}] {i}  {}", n.label));
    }
    for e in &g.edges {
        match e.port {
            Some(port) => lines.push(format!("  {} -> {}  {port}", e.from, e.to)),
            None => lines.push(format!("  {} -> {}", e.from, e.to)),
        }
    }
    lines.join("\n")
}

/// Load Mimas source from a `.mim` file or a saved literate page.
pub fn source_from_path(path: impl AsRef<std::path::Path>) -> Result<String, String> {
    literate_page::Page::source_from_path(path).map_err(|e| e.to_string())
}

/// Shared page-universe for the shipped-source test sweeps
/// (`shipped_pages_lint_clean`, `seeded_games_compile_and_step`): one
/// dir walk, one feature gate, one include-graph walk, every sweep
/// derives its filter from these instead of re-deciding which pages
/// exist or which build inside eval.
#[cfg(test)]
pub(crate) mod shipped {
    /// Seeded dirs, in stable order.
    pub(crate) const DIRS: &[&str] = &["games", "lessons", "story", "mel"];

    /// `../web`, the shipped sources root.
    pub(crate) fn root() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web")
    }

    /// stem→path over every shipped dir, plus the flat list.
    pub(crate) fn pages() -> (
        std::collections::HashMap<String, std::path::PathBuf>,
        Vec<std::path::PathBuf>,
    ) {
        let mut pages = std::collections::HashMap::new();
        let mut all = Vec::new();
        for dir in DIRS {
            for entry in std::fs::read_dir(root().join(dir)).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().and_then(|e| e.to_str()) != Some("lina") {
                    continue;
                }
                pages.insert(
                    path.file_stem().unwrap().to_string_lossy().to_lowercase(),
                    path.clone(),
                );
                all.push(path);
            }
        }
        // Browser kits can supply a quoted import without becoming
        // standalone pages in the corpus sweeps.
        for entry in std::fs::read_dir(root().join("memex")).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap();
            if name.to_string_lossy().ends_with("-kit.lina") {
                let stem = path.file_stem().unwrap().to_string_lossy().to_lowercase();
                pages.entry(stem).or_insert(path);
            }
        }
        (pages, all)
    }

    #[test]
    fn resolve_docindex_kit_from_lesson() {
        let (pages, all) = pages();
        let from = root().join("lessons/docindex-editor.memex");
        let kit = root().join("memex/docindex-kit.lina");
        assert!(!all.contains(&kit));
        assert_eq!(resolve_use(&from, "docindex-kit", &pages).unwrap(), Some(kit));
    }

    /// Whether this build can compile a shipped page: `brawl` needs its
    /// generated levels chunk (`tests/brawl.rs` owns it), and a page on
    /// a feature-off library fails resolve.
    pub(crate) fn builds_here(path: &std::path::Path, src: &str) -> bool {
        if path.file_stem().is_some_and(|s| s == "brawl") {
            return false;
        }
        if !cfg!(feature = "squish") && src.contains("use squish") {
            return false;
        }
        if !cfg!(feature = "cad") && src.contains("use cad") {
            return false;
        }
        if !cfg!(feature = "tensor") && src.contains("Tensor") {
            return false;
        }
        true
    }

    /// Library modules the sweeps' install closures provide, a bare
    /// `use name` for anything else that *is* a page is the host's
    /// splice spelling (sheets-test's own comment documents it): the
    /// page's source comes in and the use line drops.
    /// `paperbot` is the host's device module (`paperbot::state()`), and
    /// a game page shares its name: paperbotlink's `use paperbot;` reads
    /// the module, never the page.
    const LIBS: &[&str] = &[
        "std", "game", "sim", "world", "squish", "tensor", "cpp", "cad", "paperbot",
    ];

    /// Bare `use name;` lines that name a shipped page (not a library).
    pub(crate) fn bare_use_page(
        src: &str,
        pages: &std::collections::HashMap<String, std::path::PathBuf>,
    ) -> Vec<String> {
        let mut out = Vec::new();
        let mut in_island = false;
        for line in src.lines() {
            if parse::lex::line_in_island(line, &mut in_island) {
                continue;
            }
            let Some(rest) = line
                .trim()
                .strip_prefix("use")
                .filter(|r| r.starts_with([' ', '\t']))
            else {
                continue;
            };
            let rest = rest.trim();
            if rest.starts_with('"') || rest.contains([':', '{']) {
                continue;
            }
            if let Some((name, tail)) = rest.split_once(';') {
                let tail = tail.trim_start();
                if !(tail.is_empty() || tail.starts_with("//")) {
                    continue;
                }
                let name = name.trim();
                if !name.is_empty()
                    && !LIBS.contains(&name)
                    && pages.contains_key(&name.to_lowercase())
                {
                    out.push(name.to_string());
                }
            }
        }
        out
    }

    /// The shipped stem a `use "…"` spec names: `./orm-kit`,
    /// `orm-kit.lina` and `../memex/venti` read as `orm-kit` and `venti`.
    pub(crate) fn stem_of(spec: &str) -> String {
        let stem = parse::imports::page_stem(spec);
        stem.rsplit('/').next().unwrap_or(stem).to_lowercase()
    }

    /// The file a `use "spec"` line in `from` names, by the CLI's rule
    /// (`parse::imports::ImportTarget`): a path or a `.memex` name looks
    /// next to the includer, and a bare name looks there and then in
    /// the shipped stem map, the app's global page list. A path or a
    /// `page:` name that names no file is the `Err`. A bare name that
    /// names no page is `None`: it is the host's (a library module).
    pub(crate) fn resolve_use(
        from: &std::path::Path,
        spec: &str,
        pages: &std::collections::HashMap<String, std::path::PathBuf>,
    ) -> Result<Option<std::path::PathBuf>, String> {
        let target = parse::imports::ImportTarget::new(spec);
        if !target.named {
            let dir = from.parent().unwrap_or(std::path::Path::new("."));
            for file in &target.files {
                let path = dir.join(file);
                if path.is_file() {
                    return Ok(Some(path));
                }
            }
        }
        if !target.local {
            if let Some(p) = pages.get(&stem_of(spec)) {
                return Ok(Some(p.clone()));
            }
        }
        if target.local || target.named {
            return Err(format!(
                "{}: `use \"{spec}\"` names no file",
                from.display()
            ));
        }
        Ok(None)
    }

    /// The text a page gives as a member: a `.lina` file whole, or the
    /// code cards of a `.memex` page. The code comes from the CLI's walk
    /// (`solve::file_uses`), whose entry page keeps all of its code.
    pub(crate) fn member_source(path: &std::path::Path) -> Result<String, String> {
        let raw = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        if path.extension().and_then(|e| e.to_str()) != Some("memex") {
            return Ok(raw);
        }
        solve::file_uses::include_files(path, raw)
            .map_err(|e| e.to_string())?
            .pop()
            .map(|f| f.source)
            .ok_or_else(|| format!("{}: no code", path.display()))
    }

    /// A page's include closure in run order for the lint sweep: each
    /// page after the pages it uses (depth-first, post-order), the page
    /// itself left out. `from` is the page's file and `own` the text to
    /// walk. The walk keys each page by its file, so `use "schema-kit"`
    /// and `use "./schema-kit"` load one copy. A member takes its file
    /// stem as its name. The files in `skip` never load. `use "…"` lines resolve
    /// by [`resolve_use`], bare `use page;` lines by [`bare_use_page`].
    /// Every name that resolves to no file is in the `Err`.
    pub(crate) fn closure(
        from: &std::path::Path,
        own: &str,
        skip: &[std::path::PathBuf],
        pages: &std::collections::HashMap<String, std::path::PathBuf>,
    ) -> Result<Vec<(String, String)>, Vec<String>> {
        struct Walk<'p> {
            pages: &'p std::collections::HashMap<String, std::path::PathBuf>,
            seen: std::collections::HashSet<std::path::PathBuf>,
            out: Vec<(String, String)>,
            missing: Vec<String>,
        }
        impl Walk<'_> {
            fn uses(&mut self, from: &std::path::Path, src: &str) {
                for spec in crate::include_names(src) {
                    match resolve_use(from, &spec, self.pages) {
                        Ok(Some(path)) => self.visit(&path),
                        Ok(None) => {}
                        Err(e) => self.missing.push(e),
                    }
                }
                for name in bare_use_page(src, self.pages) {
                    let path = self.pages[&name.to_lowercase()].clone();
                    self.visit(&path);
                }
            }
            fn visit(&mut self, path: &std::path::Path) {
                let key = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
                if !self.seen.insert(key) {
                    return;
                }
                let src = match member_source(path) {
                    Ok(src) => src,
                    Err(e) => {
                        self.missing.push(e);
                        return;
                    }
                };
                self.uses(path, &src);
                let name = path.file_stem().unwrap().to_string_lossy().to_lowercase();
                self.out.push((name, src));
            }
        }
        let mut walk = Walk {
            pages,
            seen: std::iter::once(from)
                .chain(skip.iter().map(std::path::PathBuf::as_path))
                .map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()))
                .collect(),
            out: Vec::new(),
            missing: Vec::new(),
        };
        walk.uses(from, own);
        if walk.missing.is_empty() {
            Ok(walk.out)
        } else {
            Err(walk.missing)
        }
    }

    /// The include resolver the sweeps' splice closures reach for,
    /// stem → source across every shipped dir (the same names the
    /// app's global page list sees).
    pub(crate) fn resolver() -> impl Fn(&str) -> Option<String> {
        let (pages, _all) = pages();
        move |inc: &str| {
            pages
                .get(&inc.to_lowercase())
                .and_then(|p| std::fs::read_to_string(p).ok())
        }
    }

    /// Stems reachable through some page's includes, a page only ever
    /// compiled as an include (a kit body referencing its consumer's
    /// names, like racerviz-kit's `G_GOLD`) can't stand alone; every
    /// consumer compiles it in context. Transitive, and `bare_use_page`
    /// lines count as includes.
    pub(crate) fn consumed_stems(
        all: &[std::path::PathBuf],
        pages: &std::collections::HashMap<String, std::path::PathBuf>,
    ) -> std::collections::HashSet<String> {
        let mut consumed = std::collections::HashSet::new();
        for path in all {
            let src = std::fs::read_to_string(path).unwrap();
            let mut queue = crate::include_names(&src);
            queue.extend(bare_use_page(&src, pages));
            let mut seen = std::collections::HashSet::new();
            while let Some(name) = queue.pop() {
                // `./orm-kit` consumes the page `orm-kit`
                let name = stem_of(&name);
                if !seen.insert(name.clone()) {
                    continue;
                }
                consumed.insert(name.clone());
                if let Some(p) = pages.get(&name) {
                    let inc = std::fs::read_to_string(p).unwrap();
                    queue.extend(crate::include_names(&inc));
                    queue.extend(bare_use_page(&inc, pages));
                }
            }
        }
        consumed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: &str = r#"fn square(n: int) -> int {
    n * n
}

check square(0) == 0
check square(4) == 16
"#;

    #[test]
    fn passing_checks_run() {
        let report = run_source(SQUARE);
        assert!(report.ok(), "{}", report.summary());
        assert_eq!(report.check_count(), 2);
        assert!(report.results.iter().all(|r| r.ok));
        assert!(
            report.counts_overlay().contains("passed    2"),
            "{}",
            report.counts_overlay()
        );
    }

    /// `use "page";` with a trailing comment still counts, the host's
    /// INCLUDE_LINE never required end-of-line, and pages do annotate
    /// their includes. More code after the `;` still disqualifies it.
    #[test]
    fn include_names_allows_trailing_comment() {
        let src = "use game;\n\
                   use \"img\";   // the scene vocabulary\n\
                   use \"game-kit\";//tight\n\
                   use \"nope\"; extra()\n\
                   fn f() -> int { 1 }\n";
        assert_eq!(include_names(src), ["img", "game-kit"]);
    }

    /// A `use` inside a ``` prose island is island text, not an
    /// include: the lexer swallows islands before parsing, so the
    /// splicer must too. stage-kit's own example `    use "game-kit";`
    /// used to splice img's kit mid-prose and invert the rest.
    #[test]
    fn a_use_inside_a_prose_island_is_not_an_include() {
        let src = "use \"real\";\n\
                   ```\n\
                   an example `use \"fake\";` line\n\
                   ```\n\
                   use \"second\";\n\
                   fn f() -> int { 1 }\n";
        assert_eq!(include_names(src), ["real", "second"]);
        let sites = include_sites(src);
        assert_eq!(sites.len(), 2);
        assert!(sites[0].head);
        assert!(sites[1].head, "a use after code still imports");
    }

    /// A `use "…";` inside a ```` ``` ```` prose island is doc text, not
    /// an include. stage-kit's doc block carries indented example `use`s;
    /// read as sites they cut the page mid-island and the unclosed fence
    /// swallowed the first spliced page's head — `img`'s prose then
    /// lexed as code. A real `use` after the island is an import.
    #[test]
    fn include_lines_in_prose_islands_are_not_includes() {
        let src = "```\n\
                   doc block\n\
                   \x20   use \"phantom\";\n\
                   ```\n\
                   use \"real\";\n";
        assert_eq!(include_names(src), ["real"]);
        let sites = include_sites(src);
        assert_eq!(
            sites
                .iter()
                .map(|s| (s.name.as_str(), s.head))
                .collect::<Vec<_>>(),
            [("real", true)]
        );
        let own = format!("{src}let x = 1;\n");
        let spliced = splice_includes(&own, |n| (n == "real").then(|| "let r = 1;\n".to_string()))
            .unwrap();
        assert!(spliced.contains("//# page: real"), "{spliced}");
    }

    /// A `Dial` draws itself beside its `let` (opp-kit's `Draw`: a bar
    /// split between the two ends) and its needle drags, `respond` maps
    /// the pointer to a share and rewrites the weights in the source.
    #[test]
    fn dial_draws_beside_its_let_and_drags() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
        let own = std::fs::read_to_string(dir.join("opps.lina")).unwrap();
        let src = splice_includes(&own, crate::shipped::resolver()).unwrap();
        let out = live_page(&src, true, None).unwrap_or_else(|e| panic!("{e:?}"));
        let prims = &out
            .env_draws
            .iter()
            .find(|(n, _)| n == "verdict")
            .unwrap_or_else(|| {
                panic!(
                    "no picture for verdict: {:?}",
                    out.env_draws.iter().map(|(n, _)| n).collect::<Vec<_>>()
                )
            })
            .1;
        assert!(
            prims
                .iter()
                .filter(|p| matches!(p.prim, DrawPrim::Rect { .. }))
                .count()
                >= 3,
            "{prims:?}"
        );
        // a quarter of the way along the 280px bar (which starts at x = 8)
        let ev: Vec<(String, ArgVal)> = [
            ("on", ArgVal::Str("dial".into())),
            ("kind", ArgVal::Str("drag".into())),
            ("x", ArgVal::Float(8.0 + 280.0 * 0.25)),
            ("y", ArgVal::Float(30.0)),
            ("dx", ArgVal::Float(0.0)),
            ("dy", ArgVal::Float(0.0)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let r = respond_source(&src, "verdict", &ev).unwrap();
        assert_eq!(
            &src[r.span.0..r.span.1],
            "odds(\"evil\", \"good\", 5.0, 95.0)"
        );
        assert!(
            r.text.contains("wlo = 75") && r.text.contains("whi = 25"),
            "{}",
            r.text
        );
    }

    /// An opp binding with no `draw` draws as a two-position switch (both
    /// ends, the current one lit) and a click flips it through `inv`.
    // r[verify program.opp-switch]
    #[test]
    fn opp_draws_as_a_switch_and_flips() {
        let src = "opp Sky { Sun, Moon }\nlet sky = Sky::Moon;\nlet size = BigSmall::Big;\nlet when = DayNight::Night;\nlet on = true;\n";
        let out = live_page(src, true, None).unwrap_or_else(|e| panic!("{e:?}"));
        // r[verify lina.opp.glyph]
        // the prelude's ends read by their glyphs; a user opp without them by name
        let labels = |name: &str| -> Vec<String> {
            out.env_draws
                .iter()
                .find(|(n, _)| n == name)
                .unwrap()
                .1
                .iter()
                .filter_map(|p| match &p.prim {
                    DrawPrim::Text { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(labels("when"), vec!["🌞", "🌙"]);
        assert_eq!(labels("sky"), vec!["Moon", "Sun"]);
        // a bool is the first opp: ✗ | ✓, and a click flips the literal
        assert_eq!(labels("on"), vec!["✗", "✓"]);
        for name in ["sky", "size", "when", "on"] {
            let prims = &out
                .env_draws
                .iter()
                .find(|(n, _)| n == name)
                .unwrap_or_else(|| {
                    panic!(
                        "no switch for {name}: {:?}",
                        out.env_draws.iter().map(|(n, _)| n).collect::<Vec<_>>()
                    )
                })
                .1;
            let texts: Vec<&str> = prims
                .iter()
                .filter_map(|p| match &p.prim {
                    DrawPrim::Text { text, .. } => Some(text.as_str()),
                    _ => None,
                })
                .collect();
            assert_eq!(texts.len(), 2, "{name}: {texts:?}");
            assert!(prims
                .iter()
                .any(|p| matches!(&p.prim, DrawPrim::Poke { on, .. } if on == "opp")));
        }
        let ev: Vec<(String, ArgVal)> = [
            ("on", ArgVal::Str("opp".into())),
            ("kind", ArgVal::Str("down".into())),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        let r = respond_source(src, "sky", &ev).unwrap();
        assert_eq!(&src[r.span.0..r.span.1], "Sky::Moon");
        assert_eq!(r.text, "Sky::Sun");
        let r = respond_source(src, "on", &ev).unwrap();
        assert_eq!(&src[r.span.0..r.span.1], "true");
        assert_eq!(r.text, "false");
        // a plain value is no switch
        let r = respond_source("let n = 3;\n", "n", &ev);
        assert!(r.is_err(), "{r:?}");
    }

    /// An `embed` puts its page in place: the harness page a submission
    /// ends with sees the submission's names and its top level runs
    /// there, and a kit it uses that the page already imported is not
    /// spliced twice.
    // r[verify include.embed.place]
    // r[verify include.embed.whole]
    #[test]
    fn an_embed_runs_in_place() {
        let page = "use \"kit\";\nconst WHO = \"fay\";\nfn g() -> int { 1 }\nembed \"run\";\ncheck tail == \"fay:1\"\n";
        let kit = "fn kit_name() -> str { \"k\" }\n";
        let run = "use \"kit\";\nlet tail = f\"{WHO}:{g()}\";\n";
        let resolve = |n: &str| match n {
            "kit" => Some(kit.to_string()),
            "run" => Some(run.to_string()),
            _ => None,
        };
        let sites = include_sites(page);
        assert_eq!(
            sites
                .iter()
                .map(|s| (s.name.as_str(), s.head))
                .collect::<Vec<_>>(),
            [("kit", true), ("run", false)]
        );
        let src = splice_includes(page, resolve).unwrap();
        assert!(src.contains("let tail = "), "an embedded page is not sliced: {src}");
        let kit_at = src.find("//# page: kit").unwrap();
        let who_at = src.find("const WHO").unwrap();
        let run_at = src.find("//# page: run").unwrap();
        let check_at = src.find("check tail").unwrap();
        assert!(
            kit_at < who_at && who_at < run_at && run_at < check_at,
            "{src}"
        );
        assert_eq!(
            src.matches("//# page: kit").count(),
            1,
            "kit spliced once: {src}"
        );
        let r = run_source(&src);
        assert!(r.compile_error.is_none(), "{:?}", r.compile_error);
        assert!(r.top_level_error.is_none(), "{:?}", r.top_level_error);
        assert!(
            !r.results.is_empty() && r.results.iter().all(|c| c.ok),
            "{:?}",
            r.results.iter().map(|c| &c.message).collect::<Vec<_>>()
        );
    }

    /// A `use` is an import wherever it sits: a late `use` splices ahead
    /// of the page and brings definitions only. The used page's
    /// statement that reads the page's `WHO` does not run.
    // r[verify include.import.hoist]
    // r[verify use.defs.effects]
    #[test]
    fn a_late_use_imports_definitions_only() {
        let page = "const WHO = \"fay\";\nuse \"run\";\ncheck k() == 2\n";
        let run = "fn k() -> int { 2 }\nlet tail = f\"{WHO}\";\nprint(tail)\n";
        let src = splice_includes(page, |n| (n == "run").then(|| run.to_string())).unwrap();
        assert!(
            src.find("//# page: run").unwrap() < src.find("const WHO").unwrap(),
            "{src}"
        );
        assert!(!src.contains("let tail"), "{src}");
        assert!(!src.contains("print(tail)"), "{src}");
        let r = run_source(&src);
        assert!(r.compile_error.is_none(), "{:?}", r.compile_error);
        assert_eq!(r.results.len(), 1);
        assert!(r.results[0].ok);
    }

    /// includes after the page (the old splice) left a kit's `let` unset
    /// while the page's top level already called the kit. `XS` read null.
    #[test]
    fn includes_run_before_the_page() {
        let page = "use \"kit\";\nlet seen = g();\ncheck seen == 1\n";
        let kit = "use \"base\";\nlet XS = [B, 2];\nfn g() -> int { XS[0] }\n";
        let base = "let B = 1;\n";
        let resolve = |n: &str| match n {
            "kit" => Some(kit.to_string()),
            "base" => Some(base.to_string()),
            _ => None,
        };
        let names: Vec<String> = include_order(page, resolve)
            .unwrap()
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        assert_eq!(names, ["base", "kit"], "dependencies first");
        let src = splice_includes(page, resolve).unwrap();
        assert!(src.ends_with(page), "the page runs last: {src}");
        assert_eq!(own_start(&src, page), src.len() - page.len());
        let r = run_source(&src);
        assert!(r.compile_error.is_none(), "{:?}", r.compile_error);
        assert!(r.top_level_error.is_none(), "{:?}", r.top_level_error);
        assert!(
            !r.results.is_empty() && r.results.iter().all(|c| c.ok),
            "{:?}",
            r.results.iter().map(|c| &c.message).collect::<Vec<_>>()
        );
    }

    /// generic struct fields share the receiver's `T`, so `r.x + r.w` checks as `T + T`.
    /// `Rect<px>` spells (the unit rides the dims pass -- the type arg itself is `float`).
    /// a `/` or float-literal mix widens to `float`, which is the honest `mid_x` return
    /// even for `Rect<int>` -- midpoints are fractional.
    #[test]
    fn generic_rect_field_arithmetic() {
        let report = run_source(
            "struct Rect<T> { x: T, y: T, w: T, h: T }\n\
             impl Rect {\n\
                 fn right(self) -> T { self.x + self.w }\n\
                 fn mid_x(self) -> float { self.x + self.w / 2.0 }\n\
                 fn contains(self, x: T, y: T) -> bool {\n\
                     x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h\n\
                 }\n\
             }\n\
             let r = Rect { x = 1.0px, y = 2.0px, w = 30.0px, h = 40.0px };\n\
             let _ = r.right();\n\
             let _ = r.mid_x();\n\
             r.contains(10.0px, 30.0px)\n",
        );
        assert_eq!(report.compile_error, None);
    }

    /// The card-eval quota: a `check` body that busy-loops burns
    /// [`CHECK_OP_BUDGET`] and comes back as a per-check runtime error,
    /// the eval worker answers a shared page instead of hanging on it.
    /// Sister paths use their own budgets (`live_*` scenes, probes,
    /// frames, steps); this one pins the `runChecks` path.
    #[test]
    fn check_busy_loop_is_a_runtime_error_not_a_hang() {
        let src = "fn spin() -> int { let i = 0; while true { i = i + 1; } i }\n\
                   check spin() == 1\n\
                   check 1 == 1\n";
        let report = run_source(src);
        assert_eq!(report.results.len(), 2);
        assert!(!report.results[0].ok);
        assert!(
            report.results[0].message.starts_with("runtime"),
            "expected the fuel fault as a runtime error, got {}",
            report.results[0].message
        );
        // a faulted check drops its VM; the next check still runs clean
        assert!(report.results[1].ok, "{}", report.summary());
    }

    #[test]
    fn a_faulting_check_does_not_reset_the_world() {
        // checks share one world in source order; a fault in one used to
        // recompile and re-run the top level, so later checks saw the
        // earlier checks' mutations vanish
        let src = r#"let xs = [1]
fn grow() -> int { xs.push(9); xs.len() }
fn boom() -> int { panic("boom") }
check grow() == 2
check boom() == 1
check xs.len() == 2
"#;
        let r = run_source(src);
        assert!(r.results[0].ok, "{}", r.overlay());
        assert!(!r.results[1].ok, "{}", r.overlay());
        assert!(r.results[2].ok, "{}", r.overlay());
    }

    #[test]
    fn top_level_fault_is_reported() {
        let src = "let a = 1\npanic(\"boom\")\nfn f() -> int { 1 }\ncheck f() == 1\n";
        let r = run_source(src);
        assert!(r.top_level_error.is_some(), "{r:?}");
        assert!(r.results[0].ok, "{}", r.overlay());
    }

    #[test]
    fn a_report_run_has_one_op_budget_for_everything() {
        let src = "fn spin() -> bool { while true { } true }
check spin()
check spin()
check spin()
check spin()
";
        let limits = CheckLimits {
            per_check_ops: 1_000_000,
            total_ops: 2_500_000,
            mem: 64 << 20,
        };
        let r = run_filtered_with(src, None, None, &no_pages(), limits);
        assert_eq!(r.results.len(), 4);
        // a failing check re-runs for its tape (check.tape), charged to
        // the same budget: the first spins 1M, its tape another, the
        // second spends the last 0.5M; the rest skip
        assert!(
            r.results[..2]
                .iter()
                .all(|c| c.message.contains("ran too long")),
            "{}",
            r.overlay()
        );
        assert!(r.results[2].message.contains("skipped"), "{}", r.overlay());
        assert!(r.results[3].message.contains("skipped"), "{}", r.overlay());
    }

    #[test]
    fn a_check_that_grows_memory_without_end_fails_cleanly() {
        let src = "fn big() -> bool {
  let s = \"xxxxxxxx\";
  let i = 0;
  while i < 40 { s = s + s; i += 1; }
  true
}
check big()
";
        let limits = CheckLimits {
            per_check_ops: CHECK_OP_BUDGET,
            total_ops: u64::MAX,
            mem: 16 << 20,
        };
        let r = run_filtered_with(src, None, None, &no_pages(), limits);
        assert!(!r.results[0].ok);
        assert!(r.results[0].message.contains("MB"), "{}", r.overlay());
    }

    #[test]
    fn line_table_matches_a_scan() {
        let src = "a\nbb\n\nccc\n";
        let t = LineTable::new(src);
        for off in 0..=src.len() {
            let scan = src[..off].matches('\n').count();
            assert_eq!(t.line_of(off), scan, "offset {off}");
        }
        assert_eq!(t.line_of(src.len() + 10), 4);
    }

    #[test]
    fn line_col_counts_utf16_units() {
        // CodeMirror columns are UTF-16 units: `é` is one, `😀` is two
        let src = "let é = 1;\nlet s = \"😀\"; print(s);\n";
        let t = LineTable::new(src);
        let at = src.find("print").unwrap();
        let (line, col, len) = t.line_col16(src, at, "print".len());
        // `let s = "` is 9 units, the emoji 2, `"; ` 3, byte columns say 17
        assert_eq!((line, col, len), (2, 15, 5));
        let at = src.find('1').unwrap();
        assert_eq!(t.line_col16(src, at, 1), (1, 9, 1));
        // a span over the emoji is two units long, not four bytes
        let at = src.find('😀').unwrap();
        assert_eq!(t.line_col16(src, at, '😀'.len_utf8()).2, 2);
    }

    #[test]
    fn run_to_lines_stops_on_the_breakpoint_line() {
        let src = "let a = 1;\nlet b = a + 1;\nlet c = b + 1;\nlet d = c + 1;\n";
        let mut s = Session::compile(src).unwrap();
        let r = s.run_to_lines(&[3], 10_000).unwrap();
        assert_eq!(r.hit, Some(3), "{r:?}");
        let r = s.run_to_lines(&[], 10_000).unwrap();
        assert!(r.finished, "{r:?}");
    }

    #[test]
    fn run_source_named_keeps_checks_that_call_the_fn() {
        let src = r#"fn square(n: int) -> int { n * n }
fn twice(n: int) -> int { square(n) + square(n) }
check square(2) == 4
check twice(2) == 8
"#;
        let square = run_source_named(src, "square");
        assert_eq!(square.results.len(), 1);
        assert!(square.results[0].ok, "{}", square.summary());
        assert!(square.results[0].check.left.contains("square"));
        let twice = run_source_named(src, "twice");
        assert_eq!(twice.results.len(), 1);
        assert!(twice.results[0].ok, "{}", twice.summary());
        let none = run_source_named(src, "cube");
        assert!(none.is_empty());
    }

    #[test]
    fn failing_check_is_listed_not_a_blanket_runtime_error() {
        let src = r#"fn square(n: int) -> int {
    n * n
}

check square(4) == 0
check square(0) == 0
"#;
        let report = run_source(src);
        assert!(!report.ok());
        assert_eq!(report.results.len(), 2);
        assert_eq!(report.failed(), 1);
        assert_eq!(report.passed(), 1);
        assert!(!report.results[0].ok);
        assert!(report.results[1].ok, "{:?}", report.results[1]);
        assert!(report.summary().contains("FAIL"));
        assert!(report.overlay().contains("✕"));
        assert!(report.overlay().contains("·  "));
        assert!(report.overlay().contains("runtime") || report.overlay().contains("—"));
        let lines = report.overlay_lines();
        assert_eq!(lines.len(), 2);
        assert!(!lines[0].1);
        assert!(lines[1].1);
        assert_eq!(report.first_fail_line(), Some(5));
        assert_eq!(report.first_fail().map(|f| f.check.line), Some(5));
        assert!(
            report
                .first_fail()
                .unwrap()
                .counts_overlay()
                .contains("ok        false"),
            "{}",
            report.first_fail().unwrap().counts_overlay()
        );
        assert_eq!(report.fail_lines(), vec![5]);
        let one = run_source_at(src, Some(5));
        assert_eq!(one.results.len(), 1);
        assert!(!one.results[0].ok);
        let none = run_source_at(src, Some(2));
        assert!(none.compile_error.is_none());
        assert!(none.results.is_empty());
    }

    #[test]
    fn check_lines_run_as_real_tests() {
        let src =
            "fn square(n: int) -> int { n * n }\ncheck square(0) == 0\ncheck square(4) == 16\n";
        let report = run_source(src);
        assert!(report.ok(), "{}", report.summary());
        assert_eq!(report.check_count(), 2);
    }

    // r[verify lina.pact.law.impl]
    #[test]
    fn pact_laws_run_on_the_impl_line() {
        let src = "pact Twice {\n    fn flip(self) -> Self;\n    check |x| x.flip().flip() == x\n}\n\
                   enum Side { L, R }\n\
                   impl Twice for Side {\n    fn flip(self) -> Side { match self { Side::L => Side::R, Side::R => Side::L } }\n}\n\
                   struct Bad { v: int }\nimpl Bad { fn samples() -> [Bad] { [Bad { v: 1 }] } }\n\
                   impl Twice for Bad {\n    fn flip(self) -> Bad { Bad { v: self.v + 1 } }\n}\n";
        let report = run_source(src);
        assert_eq!(report.check_count(), 2, "{}", report.summary());
        let side = report.results.iter().find(|r| r.check.name.contains("for Side")).unwrap();
        assert!(side.ok && side.check.line == 6, "{}", report.summary());
        let bad = report.results.iter().find(|r| r.check.name.contains("for Bad")).unwrap();
        assert!(!bad.ok && bad.check.line == 11, "{}", report.summary());
        assert!(bad.message.contains("fails for x = Bad"), "{}", bad.message);
    }

    #[test]
    fn checks_see_top_level_lets() {
        // The notebook pattern, bind a value, then check it. Checks used
        // to run on a cold VM where every global read `Null`.
        let src = "let x = 40\ncheck x == 40\ncheck x + 2 == 42\n";
        let report = run_source(src);
        assert!(report.ok(), "{}", report.summary());
        assert_eq!(report.check_count(), 2);
    }

    #[test]
    fn check_results_dont_clobber_the_first_global() {
        // Each check's return lands in regs[0] — which is also the first
        // top-level let 's slot. Without the preserve, `b` (and `a` on the
        // next check) reads the previous check's Bool.
        let src = "let a = 1\nlet b = 2\ncheck a == 1\ncheck a == 1\ncheck b == 2\n";
        let report = run_source(src);
        assert!(report.ok(), "{}", report.summary());
        assert_eq!(report.check_count(), 3);
    }

    #[test]
    fn checks_in_skipped_lines_do_not_run() {
        // lines 1-4: the fn stays, its two checks (one of them false, one
        // multi-line) are blanked; the check on line 6 still runs and keeps
        // its line number
        let src = "fn kit(n: int) -> int { n * 2 }\ncheck kit(2) == 5\ncheck kit(\n  3) == 6\n\ncheck kit(4) == 8\n";
        let all = run_source(src);
        assert_eq!(all.results.len(), 3, "{}", all.summary());
        assert!(!all.ok());
        let own = run_source_skip_checks(src, &[(1, 5)]);
        assert!(own.ok(), "{}", own.summary());
        assert_eq!(own.results.len(), 1);
        assert_eq!(own.results[0].check.line, 6);
        // no ranges: the plain run
        assert_eq!(run_source_skip_checks(src, &[]).results.len(), 3);
    }

    #[test]
    fn checks_share_mutated_globals_in_order() {
        // Checks run in source order on the initialized world, a global
        // a check mutated is what the next check sees.
        let src = "let xs = [1]\nfn grow() -> int { xs.push(9); xs.len() }\ncheck grow() == 2\ncheck xs.len() == 2\n";
        let report = run_source(src);
        assert!(report.ok(), "{}", report.summary());
    }

    #[test]
    fn checks_see_lets_on_a_game_loop_page() {
        // `use game` pages end their top level in `while !quitting()`;
        // quit is pre-set so the loop's condition exits before the body.
        let src = "use game\nlet s = 7\nwhile !game::quitting() { s = s + 1; }\nlet done = true\ncheck s == 7\ncheck done == true\n";
        let report = run_source(src);
        assert!(report.ok(), "{}", report.summary());
    }

    #[test]
    fn top_level_fault_skips_only_its_dependents() {
        // A top-level fault stops only what reads its names: `b` binds
        // past the panic, and the check on `c` (whose `let` faulted)
        // says why it didn't run. r[verify program.fault.isolate]
        let src = "let a = 1\npanic(\"boom\")\nlet c = [1][5]\nlet b = 9\ncheck a == 1\ncheck b == 9\ncheck c == 1\n";
        let report = run_source(src);
        assert!(report.results[0].ok, "{}", report.summary());
        assert!(report.results[1].ok, "{}", report.summary());
        assert!(!report.results[2].ok);
        assert!(
            report.results[2].message.contains("needs `c`"),
            "{}",
            report.results[2].message
        );
        // and it names the cause: `c`'s own fault, not the earlier panic
        let msg = &report.results[2].message;
        assert!(msg.contains("failed: ") && msg.contains("index") && !msg.contains("boom"), "{msg}");
        assert!(report.top_level_error.is_some());
    }

    #[test]
    fn failing_check_reports_its_line() {
        let src =
            "fn square(n: int) -> int { n * n }\ncheck square(0) == 1\ncheck square(4) == 16\n";
        let report = run_source(src);
        assert!(!report.ok());
        assert_eq!(report.failed(), 1);
        assert_eq!(report.first_fail_line(), Some(2));
        assert!(report.results[1].ok, "{:?}", report.results[1]);
        // the panic carries the evaluated operands, not just "assertion failed"
        assert_eq!(
            report.first_fail().unwrap().message,
            "runtime: panic: assertion failed: 0 == 1"
        );
    }

    #[test]
    fn failing_check_shows_the_got_value() {
        let src = "let x = 39\ncheck x == 40\n";
        let report = run_source(src);
        assert!(!report.ok());
        assert_eq!(
            report.first_fail().unwrap().message,
            "runtime: panic: assertion failed: 39 == 40"
        );
    }

    /// The same failure keeps its operands as values, not just text:
    /// `check 39 == 40` carries `39` and `40` as `Inspect` trees a host
    /// opens as an example object. Ints have no `draw`, so their draws
    /// come back `None`. r[verify check.line]
    #[test]
    fn failing_check_carries_its_operands() {
        let src = "let x = 39\ncheck x == 40\ncheck x == 39\n";
        let report = run_source(src);
        assert!(!report.ok());
        let r = report.first_fail().unwrap();
        assert_eq!(
            r.operands,
            [Inspect::Int(39), Inspect::Int(40)],
            "{r:?}"
        );
        assert_eq!(r.draws.len(), 2, "{r:?}");
        assert!(r.draws.iter().all(|d| d.is_none()), "{r:?}");
        // the passing check records nothing
        assert!(report.results[1].ok, "{:?}", report.results[1]);
        assert!(report.results[1].operands.is_empty(), "{:?}", report.results[1]);
    }

    /// A computed operand lands as its whole `Inspect` shape — evaluated
    /// once by the desugar's temp, not re-run for the report.
    /// r[verify check.line]
    #[test]
    fn a_computed_operand_carries_its_shape() {
        let src = "let xs = [1, 2, 3]\ncheck xs.len() == 4\ncheck xs == [9]\n";
        let report = run_source(src);
        assert_eq!(report.failed(), 2, "{report:?}");
        assert_eq!(
            report.results[0].operands,
            [Inspect::Int(3), Inspect::Int(4)],
            "{:?}",
            report.results[0]
        );
        assert_eq!(
            report.results[1].operands,
            [
                Inspect::Array(vec![Inspect::Int(1), Inspect::Int(2), Inspect::Int(3)]),
                Inspect::Array(vec![Inspect::Int(9)]),
            ],
            "{:?}",
            report.results[1]
        );
    }

    /// A bare `check x` carries the checked value; a predicate check its
    /// arguments in order — the same values the message names.
    /// r[verify check.report.call]
    #[test]
    fn unary_and_call_checks_carry_their_values() {
        let src = "fn is_one(n: int) -> bool { n == 1 }\n\
                   let flag = false\n\
                   check flag\n\
                   check is_one(2)\n";
        let report = run_source(src);
        assert_eq!(report.failed(), 2, "{report:?}");
        assert_eq!(report.results[0].operands, [Inspect::Bool(false)], "{:?}", report.results[0]);
        assert_eq!(report.results[1].operands, [Inspect::Int(2)], "{:?}", report.results[1]);
    }

    /// An operand that is an instance draws itself: the witness keeps a
    /// live handle, and the report carries the value's own `draw` scene
    /// alongside its `Inspect` tree — the example painted the way its
    /// type wants, the hover's protocol. r[verify check.line]
    #[test]
    fn a_failed_check_draws_an_instance_operand() {
        let src = "struct Rect { x: float, y: float, w: float, h: float }\n\
                   struct Chip { n: int }\n\
                   impl Chip { fn draw(self) -> [Rect] { [Rect { x = 0.0, y = 0.0, w = 30.0, h = 20.0 }] } }\n\
                   fn same(a: Chip, b: Chip) -> bool { a.n == b.n }\n\
                   let c = Chip { n = 7 }\n\
                   check same(c, Chip { n = 8 })\n";
        let report = run_source(src);
        let r = report.first_fail().unwrap();
        assert_eq!(r.operands.len(), 2, "{r:?}");
        assert!(
            matches!(&r.operands[0], Inspect::Instance { type_name, fields, .. }
                if type_name == "Chip"
                    && matches!(fields.as_slice(), [(n, Inspect::Int(7))] if n.as_str() == "n")),
            "{:?}",
            r.operands[0]
        );
        let drawn = r.draws[0].as_ref().expect("the Chip drew itself");
        assert!(
            drawn
                .iter()
                .any(|p| matches!(&p.prim, DrawPrim::Rect { w, h, .. } if *w == 30.0 && *h == 20.0)),
            "{drawn:?}"
        );
    }

    #[test]
    fn check_against_null_compiles() {
        // The operand rewrite used to desugar `let __r = null`, which
        // tripped the bare-null lint on generated code -- pong's
        // `check step(...) == null` broke the whole page.
        let src = "fn m() -> int? { null }\ncheck m() == null\ncheck m() != 1\n";
        let report = run_source(src);
        assert!(report.ok(), "{}", report.summary());
        assert_eq!(report.check_count(), 2);
    }

    #[test]
    fn comma_chained_checks_run() {
        let src = "fn add(a: int, b: int) -> int { a + b }\ncheck add(1, 2) == 3, add(0, 0) == 0\n";
        let report = run_source(src);
        assert!(report.ok(), "{}", report.summary());
        assert_eq!(report.check_count(), 2);
    }

    #[test]
    fn syntax_error_is_compile_error() {
        let report = run_source("fn oops(");
        assert!(report.compile_error.is_some(), "{:?}", report);
        assert!(report.has_compile_error());
        assert!(
            report.counts_overlay().contains("compile   true"),
            "{}",
            report.counts_overlay()
        );
        assert!(report.results.is_empty());
    }

    #[test]
    fn default_page_checks_pass() {
        let page = literate_page::Page::new().unwrap();
        let report = run_source(&page.source().unwrap());
        assert!(report.ok(), "{}", report.summary());
        assert_eq!(report.check_count(), 2);
    }

    #[test]
    fn step_advances() {
        let mut session = Session::compile("let x = 1 + 2;\n").unwrap();
        let mut steps = 0;
        while !session.step().unwrap() {
            steps += 1;
            assert!(steps < 10_000, "step did not finish");
        }
        assert!(session.finished);
        assert!(!session.is_live());
        assert!(session.steps > 0);
        assert!(
            session.counts_overlay().contains("finished  true"),
            "{}",
            session.counts_overlay()
        );
    }

    #[test]
    fn describe_top_mentions_a_local() {
        let mut session = Session::compile("let x = 1 + 2;\nlet y = x;\n").unwrap();
        while !session.finished {
            let _ = session.step().unwrap();
        }
        // After completion we just report done; during the run, some step should
        // have been able to describe a frame.
        let mut session = Session::compile("let x = 1 + 2;\nlet y = x;\n").unwrap();
        let mut saw_x = false;
        for _ in 0..64 {
            if session.step().unwrap() {
                break;
            }
            let d = session.describe_top();
            if d.contains("x=") {
                saw_x = true;
                break;
            }
        }
        assert!(saw_x, "expected a local in describe_top");
    }

    #[test]
    fn highlight_marks_current_line() {
        let src = "let x = 1;\nlet y = x;\n";
        let mut session = Session::compile(src).unwrap();
        let mut marked = false;
        for _ in 0..128 {
            let highlighted = session.source_with_highlight();
            if highlighted.contains(">>>") {
                marked = true;
                assert!(session.current_line().is_some());
                assert!(session.current_loc().is_some());
                break;
            }
            if session.step().unwrap() {
                break;
            }
        }
        assert!(marked, "expected a real source location while stepping");
    }

    #[test]
    fn inspect_overlay_lists_a_local() {
        let mut session = Session::compile("let x = 1 + 2;\nlet y = x;\n").unwrap();
        let mut saw = false;
        for _ in 0..128 {
            if session.inspect_overlay().contains("x =") {
                saw = true;
                break;
            }
            if session.step().unwrap() {
                break;
            }
        }
        assert!(saw, "inspect overlay should name a local");
    }

    #[test]
    fn scene_overlay_does_not_panic_on_ints() {
        let mut session = Session::compile("let x = 1 + 2;\n").unwrap();
        for _ in 0..64 {
            let _ = session.scene_overlay();
            if session.step().unwrap() {
                break;
            }
        }
    }

    /// A `check` line is a standalone test, on a game page that ends in
    /// the `while !game::quitting()` loop, the check runs without the
    /// loop ever spinning: the main body isn't part of the check.
    #[test]
    fn check_on_a_game_page_runs_without_the_main_loop() {
        let src = "use game;\nfn f() -> int { 1 }\ncheck f() == 1\n\
                   while !game::quitting() { game::yield_frame(); }\n";
        let report = run_source(src);
        assert!(report.ok(), "{}", report.summary());
        assert_eq!(report.check_count(), 1);
    }

    #[test]
    fn check_lines_run() {
        let src = r#"fn square(n: int) -> int {
    n * n
}

check square(0) == 0
check square(4) == 16
"#;
        let report = run_source(src);
        assert!(report.ok(), "{}", report.summary());
        assert_eq!(report.check_count(), 2);
    }

    #[test]
    fn step_records_debug_events() {
        let mut session = Session::compile("let x = 1 + 2;\nlet y = x;\n").unwrap();
        let mut saw = false;
        for _ in 0..128 {
            if session.step().unwrap() {
                break;
            }
            if !session.last_events.is_empty() {
                saw = true;
                break;
            }
        }
        assert!(saw, "expected a DebugEvent while stepping");
    }

    const STEPPED: &str = "let x = 1;\nfn add(a: int, b: int) -> int {\n    a + b\n}\nlet y = add(x, 2);\nlet z = y + 1;\n";

    #[test]
    fn step_line_moves_the_current_line() {
        let mut s = Session::compile(STEPPED).unwrap();
        let mut lines = Vec::new();
        for _ in 0..32 {
            if let Some(l) = s.current_line() {
                lines.push(l);
            }
            if s.step_line().unwrap() {
                break;
            }
        }
        assert!(s.finished, "program should have run to completion");
        // Each step_line lands on a new line, the fn body (line 3) and the
        // `let y` call site (line 5) are both visited.
        assert!(lines.contains(&1), "lines: {lines:?}");
        assert!(lines.contains(&3), "lines: {lines:?}");
        assert!(lines.contains(&5), "lines: {lines:?}");
        assert!(s.current_line().is_none());
        assert!(s.current_pos().is_none());
    }

    #[test]
    fn run_to_lines_hits_a_breakpoint() {
        let mut s = Session::compile(STEPPED).unwrap();
        let r = s.run_to_lines(&[6], 100_000).unwrap();
        assert_eq!(r.hit, Some(6), "{r:?}");
        assert!(!r.finished);
        // `y` was assigned by the time line 6 runs, locals see it.
        let locals = s.top_locals();
        assert!(
            locals.iter().any(|(n, _, _)| n == "y"),
            "locals: {locals:?}"
        );
        assert!(
            locals
                .iter()
                .find(|(n, _, _)| n == "y")
                .is_some_and(|(_, v, i)| v == "3" && i == "3"),
            "locals: {locals:?}"
        );
        // A breakpoint on a line that never runs bounded-outs, not errors.
        let mut s = Session::compile(STEPPED).unwrap();
        let r = s.run_to_lines(&[999], 50_000).unwrap();
        assert_eq!(r.hit, None);
        assert!(r.finished, "tiny program should finish inside the budget");
        // run_to_lines steps at least one op even when already on a line
        // in the set, continue past a breakpoint doesn't wedge.
        let r = Session::compile(STEPPED)
            .unwrap()
            .run_to_lines(&[1], 100_000)
            .unwrap();
        assert!(r.ops >= 1);
    }

    #[test]
    fn step_out_returns_to_the_caller() {
        let mut s = Session::compile(STEPPED).unwrap();
        // Land inside `add` (line 3) (depth 2) then step_out back to depth 1.
        loop {
            if s.current_loc().is_some_and(|(f, l)| f == "add" && l == 3) {
                break;
            }
            if s.step().unwrap() {
                panic!("never entered add");
            }
        }
        let depth = s.stack().len();
        assert_eq!(depth, 2, "{:?}", s.stack());
        s.step_out().unwrap();
        assert!(
            s.stack().len() < depth || s.finished,
            "step_out should have left add: {:?}",
            s.stack()
        );
    }

    #[test]
    fn resolve_for_host_finds_top_level_locals() {
        let mut s = Session::compile("let x = 41 + 1;\n").unwrap();
        while !s.step().unwrap() {}
        // `resolve_for_scene` reads the *first* (top-level) frame, which is
        // still live after `finished`, post-mortem inspection works.
        assert_eq!(s.resolve_for_host("x").unwrap().0, "42");
        let mut s = Session::compile("let x = 41 + 1;\nlet y = x;\n").unwrap();
        let r = s.run_to_lines(&[2], 100_000).unwrap();
        assert_eq!(r.hit, Some(2));
        let (inspect, prims) = s.resolve_for_host("x").expect("x should resolve");
        assert_eq!(inspect, "42");
        assert!(prims.is_empty());
        assert!(s.resolve_for_host("nope").is_none());
    }

    /// A `draw` that loops forever burns the probe budget and faults,
    /// `resolve_for_scene` doesn't unwind the injected call frame, so
    /// without the snapshot/restore the session would resume inside the
    /// dead frame. After the probe the session must still step clean.
    fn has_arrow(prims: &[LivePrim], col: [u8; 4]) -> bool {
        prims.iter().any(
            |p| matches!(&p.prim, DrawPrim::Path { closed: true, fill: Some(c), .. } if *c == col),
        )
    }

    /// A nested array in the env is a heap value the autodiagram visits, the
    /// inlined-record fast path only applies to instances (was `unreachable!`).
    #[test]
    fn env_draws_nested_arrays_dont_panic() {
        let out = live_draws_diag("let m = [[1.0, 2.0], [3.0, 4.0]]\n", true, None).unwrap();
        assert!(
            out.env_draws.iter().any(|(n, _)| n == "m"),
            "no diagram for m: {:?}",
            out.env_draws
        );
    }

    /// An injected call's return lands on the caller frame's slot 0, a live `let`
    /// once the entry chunk has run. Sequential `show_*`/`live_*` calls must each
    /// still see the globals, not the previous call's return value.
    #[test]
    fn live_calls_dont_clobber_first_global() {
        let src = "let g = 8\n\
                   fn show_a() -> float { 1.5 }\n\
                   fn show_b() -> float { g.to_float() * 2.0 }\n";
        let (scenes, _, env) = live_draws_env(src).unwrap();
        assert!(scenes.iter().all(|s| s.error.is_none()), "{scenes:?}");
        assert!(
            env.iter()
                .any(|(n, v)| n == "g" && matches!(v, Inspect::Int(8))),
            "{env:?}"
        );
    }

    /// A `show_*` returning plain structs draws itself: `index` fields arc to their cards.
    #[test]
    // r[verify program.picture.value-box]
    fn show_draws_an_index_list_without_a_draw_fn() {
        let src = "struct Node { val: int, next: index? }\n\
                   fn show_l() -> [Node] { [Node { val = 3, next = 1 }, Node { val = 5, next = null }] }\n";
        let (scenes, _, _) = live_draws_env(src).unwrap();
        let s = scenes
            .iter()
            .find(|s| s.name == "show_l")
            .expect("show_l scene");
        assert!(s.error.is_none(), "{:?}", s.error);
        assert!(
            has_arrow(&s.prims, autodiagram::IDX),
            "no index arrow: {:#?}",
            s.prims
        );
        assert!(s
            .prims
            .iter()
            .any(|p| matches!(&p.prim, DrawPrim::Text { text, .. } if text == "∅")));
        assert!(!s
            .prims
            .iter()
            .any(|p| matches!(p.prim, DrawPrim::Prose { .. })));
    }

    /// A value-type field (a struct the program never mutates) draws inline
    /// in its holder's row as text, with no box of its own; the same value
    /// held twice reads twice, which is what a value is. A reference-type
    /// field keeps its pointer.
    // r[verify program.picture.value]
    #[test]
    fn value_type_fields_draw_inline() {
        let src = "struct V2 { x: float, y: float }\n\
                   struct Acc { n: int }\n\
                   impl Acc { fn bump(self) { self.n = self.n + 1; } }\n\
                   struct Seg { a: V2, b: V2, acc: Acc }\n\
                   let p = V2 { x = 1.0, y = 2.0 };\n\
                   let s = Seg { a = p, b = p, acc = Acc { n = 0 } };\n";
        let mut sess = Session::compile(src).unwrap();
        while !sess.step().unwrap() {}
        let (_, prims) = sess.resolve_for_host("s").unwrap();
        let texts: Vec<String> = prims
            .iter()
            .filter_map(|p| match &p.prim {
                DrawPrim::Text { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts.iter().filter(|t| t.starts_with("V2 { x: 1")).count(),
            2,
            "{texts:?}"
        );
        assert!(
            !texts.iter().any(|t| t == "V2"),
            "V2 got a box of its own: {texts:?}"
        );
        // the reference-type field is still a pointer: a collapsed stub here
        assert!(texts.iter().any(|t| t == "▸"), "{texts:?}");
    }

    /// The step debugger's frame view keeps a struct local the optimizer
    /// dissolved into registers: paused on the function's last line, `p`
    /// reads rebuilt from its shadow registers, exactly as `locals()` hands
    /// it to the page.
    #[test]
    fn step_session_shows_a_dissolved_struct_local() {
        let src = "struct P { x: float, y: float }\n\
                   fn f(n: int) -> float {\n\
                       let p = P { x = 1.0, y = 0.0 };\n\
                       for i in n { p = P { x = p.x * 2.0, y = p.y + 1.0 }; }\n\
                       p.x\n\
                   }\n\
                   let r = f(3)\n";
        let mut s = Session::compile(src).unwrap();
        // every distinct (line, p) the stepper passes through
        let mut seen: Vec<(Option<usize>, String)> = Vec::new();
        loop {
            let line = s.current_line();
            for (name, _, inspect) in s.top_locals() {
                if name == "p" && !seen.contains(&(line, inspect.clone())) {
                    seen.push((line, inspect));
                }
            }
            if s.step().unwrap() {
                break;
            }
        }
        assert!(
            seen.iter()
                .any(|(_, i)| i.contains("x: 1") && i.contains("y: 0")),
            "p never showed its first value: {seen:?}"
        );
        assert!(
            seen.iter()
                .any(|(_, i)| i.contains("x: 8") && i.contains("y: 3")),
            "p never showed its last value: {seen:?}"
        );
    }

    /// Hovering a reference list draws its nodes as boxes, the `prev` back edge included.
    #[test]
    fn live_list_lesson_draws_both_lists() {
        // The lesson keeps one heap list, `head`, and `before`, its values
        // as a plain list before the reverse; both draw beside their `let`,
        // and the heap list pins itself.
        let src = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../web/lessons/dsa-live-list.lina"
        ))
        .unwrap();
        let out = live_page(&src, true, None).unwrap_or_else(|e| panic!("{e:?}"));
        let names: Vec<_> = out.env_draws.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"head") && names.contains(&"before"), "{names:?}");
        assert!(
            out.env_draw_auto.contains(&"head".to_string()),
            "auto-pinned: {:?}",
            out.env_draw_auto
        );
        if let Ok(dir) = std::env::var("DIAG_SVG") {
            for (n, prims) in &out.env_draws {
                std::fs::write(format!("{dir}/lesson_{n}.svg"), autodiagram::to_svg(prims))
                    .unwrap();
            }
        }
    }

    /// A `let` whose value draws itself (`impl Draw` or an inherent
    /// `fn draw(self)`) shows *that* scene beside the binding (the
    /// type-directed livelit rule) and auto-pins. A bare list still
    /// gets the boxes-and-arrows fallback. Compiles the shipped `cards`
    /// demo page (its `use "cards-kit"` → `use "img"` splices
    /// transitively); `peek`'s `deck_art("deck")` faces ride the
    /// `name#frame` sprite-sheet ref.
    #[test]
    fn env_draws_prefer_the_values_own_draw() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
        let own = std::fs::read_to_string(dir.join("cards.lina")).unwrap();
        let src = splice_includes(&own, crate::shipped::resolver()).unwrap();
        let out = live_page(&src, true, None).unwrap_or_else(|e| panic!("{e:?}"));
        assert!(out.warnings.is_empty(), "{:?}", out.warnings);
        let gets = |name: &str| -> &Vec<LivePrim> {
            &out.env_draws
                .iter()
                .find(|(n, _)| n == name)
                .unwrap_or_else(|| {
                    panic!(
                        "no picture for {name}: {:?}",
                        out.env_draws.iter().map(|(n, _)| n).collect::<Vec<_>>()
                    )
                })
                .1
        };
        // Hand's own scene is five card faces on the fan's x steps,
        // the diagram would draw one Hand box plus a 5-card row.
        assert_eq!(
            gets("hand")
                .iter()
                .filter(|p| matches!(&p.prim, DrawPrim::Rect { w, .. } if *w == 92.0))
                .count(),
            5
        );
        // Each card rides up its `hand_levels` level, 12 px a step: A-5
        // of spades climbs evenly, the full house keeps its pair on one
        // level and its trips on another, 5 steps higher. Up is -y: the
        // field is y-down (d0fc7e206), so `LEVEL_DY = 12.0px↑` is -12.
        let face_ys = |name: &str| -> Vec<f64> {
            gets(name)
                .iter()
                .filter_map(|p| match &p.prim {
                    DrawPrim::Rect { w, y, .. } if *w == 92.0 => Some(*y),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(face_ys("hand"), [0.0, -12.0, -24.0, -36.0, -48.0]);
        assert_eq!(face_ys("boat"), [0.0, 0.0, -60.0, -60.0, -60.0]);
        // `peek`'s cards carry `sheet = "deck"`, three `deck#i` sprites.
        let mut names: Vec<&str> = gets("peek")
            .iter()
            .filter_map(|p| match &p.prim {
                DrawPrim::Sprite { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        names.sort();
        assert_eq!(names, ["deck#0", "deck#1", "deck#2"]);
        for n in ["hand", "peek", "down"] {
            assert!(out.env_draw_auto.contains(&n.to_string()), "{n} not auto");
        }
        // `hole` is a bare [Card] (no impl on the array itself) so it
        // keeps the diagram's index cells, with each card's own face
        // painted inside its cell: two 92-wide faces, labelled 0 and 1.
        // r[verify program.picture.elements]
        let hole = gets("hole");
        assert_eq!(
            hole.iter()
                .filter(|p| matches!(&p.prim, DrawPrim::Rect { w, .. } if *w == 92.0))
                .count(),
            2,
            "{hole:?}"
        );
        for label in ["0", "1"] {
            assert!(
                hole.iter()
                    .any(|p| matches!(&p.prim, DrawPrim::Text { text, .. } if text == label)),
                "no index label {label}"
            );
        }
        assert!(
            out.env_draw_auto.contains(&"hole".to_string()),
            "hole not auto"
        );
    }

    /// A `let` bound to a list of scene nodes — the `[Img]` a `live_`
    /// returns — shows the scene the nodes draw beside the binding,
    /// not the list's boxes and arrows, and auto-pins. A list whose
    /// nodes walk to nothing but `Opaque` forwards keeps its diagram.
    // r[verify program.picture.scene]
    #[test]
    fn env_draws_walk_an_img_list() {
        let own = "use \"img\";\n\
                   fn live_landings() -> [Img] {\n\
                   \x20   [rect(0.0px, 0.0px, 60.0px, 60.0px, \"#334455\"),\n\
                   \x20    text(0.0px, 90.0px, \"face me\", 16.0px, \"#334455\")]\n\
                   }\n\
                   let pic = live_landings()\n\
                   struct Note { text: str }\n\
                   let notes = [Note { text = \"a\" }, Note { text = \"b\" }];\n";
        let src = splice_includes(own, crate::shipped::resolver()).unwrap();
        let out = live_page(&src, true, None).unwrap_or_else(|e| panic!("{e:?}"));
        let gets = |name: &str| -> &Vec<LivePrim> {
            &out.env_draws.iter().find(|(n, _)| n == name).unwrap().1
        };
        let pic = gets("pic");
        assert!(
            pic.iter()
                .any(|p| matches!(&p.prim, DrawPrim::Text { text, .. } if text == "face me")),
            "pic did not draw the scene: {pic:?}"
        );
        assert!(
            out.env_draw_auto.contains(&"pic".to_string()),
            "pic not auto"
        );
        let notes = gets("notes");
        assert!(
            notes
                .iter()
                .all(|p| !matches!(&p.prim, DrawPrim::Opaque { .. })),
            "notes drew opaque forwards instead of its diagram: {notes:?}"
        );
        assert!(
            notes
                .iter()
                .any(|p| matches!(&p.prim, DrawPrim::Text { text, .. } if text.contains("Note"))),
            "{notes:?}"
        );
    }

    /// A list whose elements draw themselves keeps the diagram's index
    /// cells, each holding its element's own scene rather than the
    /// element's record text — and the picture auto-pins like a drawn
    /// struct's. Self-contained: a `Rect`-named struct walks as a rect.
    // r[verify program.picture.elements]
    #[test]
    fn list_elements_paint_in_their_cells() {
        let src = "struct Rect { x: float, y: float, w: float, h: float }\n\
                   struct Chip { n: int }\n\
                   impl Chip { fn draw(self) -> [Rect] { [Rect { x = 0.0, y = 0.0, w = 30.0, h = 20.0 }] } }\n\
                   struct Blank { n: int }\n\
                   let chips = [Chip { n = 1 }, Chip { n = 2 }, Chip { n = 3 }];\n\
                   let blanks = [Blank { n = 1 }, Blank { n = 2 }];\n";
        let out = live_page(src, true, None).unwrap_or_else(|e| panic!("{e:?}"));
        let gets = |name: &str| -> &Vec<LivePrim> {
            &out.env_draws.iter().find(|(n, _)| n == name).unwrap().1
        };
        let chips = gets("chips");
        let faces = chips
            .iter()
            .filter(|p| matches!(&p.prim, DrawPrim::Rect { w, h, .. } if *w == 30.0 && *h == 20.0))
            .count();
        assert_eq!(faces, 3, "{chips:?}");
        let texts: Vec<&str> = chips
            .iter()
            .filter_map(|p| match &p.prim {
                DrawPrim::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        for i in ["0", "1", "2"] {
            assert!(texts.contains(&i), "index {i} missing from {texts:?}");
        }
        assert!(
            texts.iter().all(|t| !t.contains("Chip")),
            "record text drawn: {texts:?}"
        );
        // each face sits in a distinct cell, left to right
        let mut xs: Vec<f64> = chips
            .iter()
            .filter_map(|p| match &p.prim {
                DrawPrim::Rect { x, w, .. } if *w == 30.0 => Some(*x),
                _ => None,
            })
            .collect();
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert!(xs.windows(2).all(|w| w[1] - w[0] >= 30.0), "{xs:?}");
        assert!(
            out.env_draw_auto.contains(&"chips".to_string()),
            "chips not auto"
        );
        // elements without a draw keep their record text, and do not auto-pin
        let blanks = gets("blanks");
        assert!(
            blanks
                .iter()
                .any(|p| matches!(&p.prim, DrawPrim::Text { text, .. } if text.contains("Blank"))),
            "{blanks:?}"
        );
    }

    /// `sprite`/`tile` image-tree nodes walk to their prims, the
    /// `name#frame` sheet ref riding on `name` as `game::sprite` passed
    /// it. Structural walk, any `Sprite`-named struct qualifies.
    #[test]
    fn image_tree_walks_sprite_and_tile() {
        let src = "struct Sprite { name: str, x: float, y: float, w: float, h: float, angle: float }\n\
                   struct Tile { name: str, x: float, y: float, w: float, h: float, tile: float }\n\
                   fn live_s() -> [Sprite] {\n\
                       [Sprite { name = \"deck#7\", x = 1.0, y = 2.0, w = 30.0, h = 40.0, angle = 0.5 }]\n\
                   }\n\
                   fn live_t() -> [Tile] {\n\
                       [Tile { name = \"tiles#3\", x = 0.0, y = 0.0, w = 100.0, h = 50.0, tile = 16.0 }]\n\
                   }\n";
        let (scenes, _) = live_draws_full(src).unwrap();
        let s = scenes.iter().find(|s| s.name == "live_s").expect("live_s");
        assert!(
            matches!(&s.prims[0].prim, DrawPrim::Sprite { name, x, y, w, h, angle }
                if name == "deck#7" && *x == 1.0 && *y == 2.0 && *w == 30.0 && *h == 40.0 && *angle == 0.5),
            "{s:?}"
        );
        let t = scenes.iter().find(|s| s.name == "live_t").expect("live_t");
        assert!(
            matches!(&t.prims[0].prim, DrawPrim::Tile { name, tile, .. }
                if name == "tiles#3" && *tile == 16.0),
            "{t:?}"
        );
    }

    /// A value whose `draw` calls `jit::raster` three times and shows
    /// two of the pictures, in the other order.
    const TWO_RASTERS: &str = "
struct Two { k: float }
impl Draw for Two {
    fn draw(self) -> [Img] {
        let src = \"fn pixel(u: float, v: float, k: float) -> float { if u * k < 0.0 { -1.0 } else { 255.0 * k.abs() } }\"
        let a = jit::raster(src, 4, 4, [self.k])!
        let b = jit::raster(src, 4, 4, [-self.k])!
        let unseen = jit::raster(src, 2, 2, [self.k])!
        if unseen.len() != 4 { return [] }
        [
            Img::Raster { x = 0.0px, y = 0.0px, w = 8.0px, h = 8.0px, cols = 4, pixels = b },
            Img::Rect { x = 0.0px, y = 0.0px, w = 1.0px, h = 1.0px, fill = \"#000\", stroke = \"\", stroke_w = 0.0px },
            Img::Raster { x = 9.0px, y = 0.0px, w = 8.0px, h = 8.0px, cols = 4, pixels = a },
        ]
    }
}
let two = Two { k = 1.0 }
let plain = [1, 2, 3]
";

    /// The live pass says which prim each `jit::raster` call of a
    /// `draw` filled: by the pixels, so a `draw` that shows its pictures
    /// in another order, or keeps one to itself, is mapped as it is.
    // r[verify page.jit.progressive.slot]
    #[test]
    fn the_live_pass_maps_each_raster_call_to_its_prim() {
        let out = live_draws_diag(TWO_RASTERS, true, None).unwrap();
        let (_, prims) = out.env_draws.iter().find(|(n, _)| n == "two").expect("two draws");
        assert!(matches!(prims[0].prim, DrawPrim::Raster { .. }), "{:?}", prims[0]);
        assert!(matches!(prims[2].prim, DrawPrim::Raster { .. }), "{:?}", prims[2]);
        // call 0 (`a`) is the third prim, call 1 (`b`) the first, call 2 no prim
        assert_eq!(out.raster_slots, vec![("two".to_string(), vec![2, 0, -1])]);
        // the same answer from the pictures the store kept
        let again = live_draws_diag(TWO_RASTERS, true, None).unwrap();
        assert_eq!(again.raster_slots, out.raster_slots);
        // a page with no such call says nothing
        let none = live_draws_diag("struct P { x: int }\nlet p = P { x = 1 }\n", true, None).unwrap();
        assert!(none.raster_slots.is_empty());
    }

    /// Two calls with the same pixels fill two prims, each its own.
    // r[verify page.jit.progressive.slot]
    #[test]
    fn equal_pictures_take_one_prim_each() {
        let src = TWO_RASTERS.replace("[-self.k]", "[self.k]");
        let out = live_draws_diag(&src, true, None).unwrap();
        assert_eq!(out.raster_slots, vec![("two".to_string(), vec![0, 2, -1])]);
    }

    /// A text the thread compiled is loaded, not compiled again, and the
    /// pass on the loaded program answers what the first pass answered.
    // r[verify eval.compile.kept]
    #[test]
    fn a_text_met_again_is_not_compiled_again() {
        let src = format!("{TWO_RASTERS}\nlet kept_marker = 4711\nprint(kept_marker + plain.len())\n");
        let show = |out: &LiveOut| format!("{:?}|{:?}|{:?}|{:?}|{:?}", out.prints, out.env, out.env_draws, out.warnings.len(), out.raster_slots);
        let (compiled, kept) = page_compiles();
        let first = live_draws_diag(&src, true, None).unwrap();
        assert_eq!(page_compiles(), (compiled + 1, kept));
        let second = live_draws_diag(&src, true, None).unwrap();
        assert_eq!(page_compiles(), (compiled + 1, kept + 1), "the second pass compiled the text again");
        assert_eq!(show(&second), show(&first));
        // the checks compile their own text (no env sentinel): one compile, then kept
        let rep = run_source(&src);
        assert!(rep.compile_error.is_none(), "{:?}", rep.compile_error);
        assert_eq!(page_compiles(), (compiled + 2, kept + 1));
        run_source(&src);
        assert_eq!(page_compiles(), (compiled + 2, kept + 2));
        // an edit is a new text
        let edited = src.replace("4711", "4712");
        let third = live_draws_diag(&edited, true, None).unwrap();
        assert_eq!(page_compiles(), (compiled + 3, kept + 2));
        assert_ne!(show(&third), show(&first));
        // a text that does not compile keeps nothing
        assert!(live_draws_diag("let x = nope(1)\n", true, None).is_err());
        assert!(live_draws_diag("let x = nope(1)\n", true, None).is_err());
        assert_eq!(page_compiles().1, kept + 2);
        // more texts than the thread keeps: the first one is compiled again
        for k in 0..KEEP_PROGRAMS {
            live_draws_diag(&format!("let filler = {k}\n"), true, None).unwrap();
        }
        let (compiled, kept) = page_compiles();
        live_draws_diag(&src, true, None).unwrap();
        assert_eq!(page_compiles(), (compiled + 1, kept));
    }

    /// `check_modules` skips its parse when the text names no module
    /// with a home, and still refuses one that does.
    // r[verify eval.runtime.absent]
    #[test]
    fn a_module_with_a_home_is_still_refused() {
        use crate::runtime::{check_modules, Runtime};
        assert!(check_modules("let x = 1\n", Runtime::Notebook).is_ok());
        assert!(check_modules("// hello world\nlet world = 1\n", Runtime::Notebook).is_ok());
        let e = check_modules("use world;\nlet x = 1\n", Runtime::Notebook).unwrap_err();
        assert!(e.contains("`world` is not available"), "{e}");
        assert!(check_modules("use world;\nlet x = 1\n", Runtime::World).is_ok());
    }

    /// The first `Raster` prim a `live_r` in `src` draws, with its bytes.
    fn raster_of(body: &str) -> DrawPrim {
        let src = format!("fn live_r() -> [Img] {{\n{body}\n}}\n");
        let (scenes, _) = live_draws_full(&src).unwrap();
        let s = scenes.iter().find(|s| s.name == "live_r").expect("live_r");
        assert!(s.error.is_none(), "{:?}", s.error);
        s.prims[0].prim.clone()
    }

    /// `Img::Raster` walks to one `Raster` prim. Row 0 of `pixels` is
    /// the bottom row, so it comes out last in the canvas-order bytes.
    // r[verify page.scene.raster]
    // r[verify page.scene.raster.rows]
    #[test]
    fn image_tree_walks_raster() {
        let p = raster_of(
            "[Img::Raster { x = 5.0px, y = 7.0px, w = 20.0px, h = 30.0px, cols = 2, \
             pixels = [0xff0000, 0x00ff00, 0x0000ff, 0xffffff, 0x102030, 0x000000] }]",
        );
        let DrawPrim::Raster { x, y, w, h, px_w, px_h, rgba, smooth } = p else {
            panic!("{p:?}")
        };
        assert_eq!((x, y, w, h), (5.0, 7.0, 20.0, 30.0));
        assert_eq!((px_w, px_h), (2, 3));
        assert!(!smooth);
        let want: Vec<u8> = [
            [0x10, 0x20, 0x30, 255], [0, 0, 0, 255],     // source row 2, the top
            [0, 0, 255, 255], [255, 255, 255, 255],      // source row 1
            [255, 0, 0, 255], [0, 255, 0, 255],          // source row 0, the bottom
        ]
        .concat();
        assert_eq!(&rgba[..], &want[..]);
    }

    /// A pixel is `0xTTRRGGBB`: a plain colour is opaque, the byte above
    /// the red fades it, and `-1` is clear.
    // r[verify page.scene.raster.pixel]
    #[test]
    fn raster_pixel_transparency() {
        assert_eq!(raster_rgba(0xff8800), [0xff, 0x88, 0x00, 255]);
        assert_eq!(raster_rgba(0x80ff8800), [0xff, 0x88, 0x00, 127]);
        assert_eq!(raster_rgba(0xffff8800), [0xff, 0x88, 0x00, 0]);
        assert_eq!(raster_rgba(-1)[3], 0);
        let p = raster_of(
            "[Img::Raster { x = 0.0px, y = 0.0px, w = 0.0px, h = 0.0px, cols = 1, pixels = [-1, 0x40000000] }]",
        );
        let DrawPrim::Raster { rgba, .. } = p else { panic!("{p:?}") };
        assert_eq!(rgba[3], 191, "top row is source row 1");
        assert_eq!(rgba[7], 0, "-1 is clear");
    }

    /// `w`/`h` at 0 or below ask for the natural size, one bitmap pixel
    /// a scene px; one axis set keeps the aspect. `smooth` rides through.
    // r[verify page.scene.raster.size]
    #[test]
    fn raster_natural_size() {
        let size = |w: &str, h: &str| {
            let p = raster_of(&format!(
                "[Img::Raster {{ x = 0.0px, y = 0.0px, w = {w}, h = {h}, cols = 4, \
                 pixels = [0 for _ in 0 .. 8], smooth = true }}]"
            ));
            let DrawPrim::Raster { w, h, smooth, .. } = p else { panic!("{p:?}") };
            assert!(smooth);
            (w, h)
        };
        assert_eq!(size("0.0px", "0.0px"), (4.0, 2.0));
        assert_eq!(size("40.0px", "0.0px"), (40.0, 20.0));
        assert_eq!(size("0.0px", "10.0px"), (20.0, 10.0));
        assert_eq!(size("40.0px", "10.0px"), (40.0, 10.0));
    }

    /// A bitmap the walk cannot read draws a label that names the fault
    /// where the bitmap would be, and no `Raster`.
    // r[verify page.scene.raster.malformed]
    #[test]
    fn raster_malformed_says_why() {
        let label = |fields: &str| {
            let p = raster_of(&format!(
                "[Img::Raster {{ x = 3.0px, y = 4.0px, w = 0.0px, h = 0.0px, {fields} }}]"
            ));
            let DrawPrim::Text { x, y, text, .. } = p else { panic!("{p:?}") };
            assert_eq!((x, y), (3.0, 4.0));
            text
        };
        assert_eq!(label("cols = 0, pixels = [1, 2]"), "raster: cols must be a whole number above 0");
        assert_eq!(label("cols = 3, pixels = [1, 2, 3, 4]"), "raster: 4 pixels is not whole rows of 3");
        assert_eq!(label("cols = 2, pixels = []"), "raster: pixels is empty");
        let over = MAX_RASTER_PIXELS + 1024;
        assert_eq!(
            label(&format!("cols = 1024, pixels = [0 for _ in 0 .. {over}]")),
            format!("raster: {over} pixels is over the limit of {MAX_RASTER_PIXELS}")
        );
    }

    /// The wire form is the `image` spec a prose bake has, plus `smooth`:
    /// base64 RGBA, top row first. Bounds cover the rect.
    // r[verify page.scene.raster.wire]
    #[test]
    fn raster_wire_is_an_image_spec() {
        let p = raster_of(
            "[Img::Raster { x = 5.0px, y = 7.0px, w = 20.0px, h = 30.0px, cols = 1, pixels = [0x010203, -1] }]",
        );
        let j = crate::game::prim_json(&p);
        assert_eq!(j["kind"], "image");
        assert_eq!((j["x"].as_f64(), j["y"].as_f64()), (Some(5.0), Some(7.0)));
        assert_eq!((j["w"].as_f64(), j["h"].as_f64()), (Some(20.0), Some(30.0)));
        assert_eq!((j["px_w"].as_u64(), j["px_h"].as_u64()), (Some(1), Some(2)));
        assert_eq!(j["smooth"], false);
        // bytes ff ff ff 00 (the clear top row), then 01 02 03 ff
        assert_eq!(j["data"], "////AAECA/8=");
        assert!(j.get("markup").is_none(), "a raster is not a prose bake");
        let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        prim_grow(&mut b, &p, &[1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        assert_eq!(b, [5.0, 7.0, 25.0, 37.0]);
        // a clone shares the bytes, and a dump stays one line
        assert!(format!("{p:?}").contains("Pixels(8 bytes)"));
    }

    /// A raster whose pixels another top-level `let` holds still draws:
    /// the env pass shows the shared list once and marks it the second
    /// time, and the picture must not read that mark as the pixels.
    // r[verify page.scene.raster]
    #[test]
    fn a_raster_draws_pixels_that_another_let_holds() {
        let src = "let px = [0xff0000, 0x00ff00, 0x0000ff, 0xffffff]\n\
                   let pic = [Img::Raster { x = 0.0px, y = 0.0px, w = 8.0px, h = 8.0px, cols = 2, pixels = px }]\n\
                   let inline = [Img::Raster { x = 0.0px, y = 0.0px, w = 8.0px, h = 8.0px, cols = 2, pixels = [1, 2, 3, 4] }]\n";
        let out = live_draws_diag(src, true, None).unwrap_or_else(|e| panic!("{e}"));
        for name in ["pic", "inline"] {
            let prims = &out.env_draws.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no picture for {name}")).1;
            let DrawPrim::Raster { px_w, px_h, rgba, .. } = &prims[0].prim else {
                panic!("{name}: {:?}", prims[0].prim)
            };
            assert_eq!((*px_w, *px_h, rgba.len()), (2, 2, 16), "{name}");
        }
        // row 0 is the bottom row, so the top row's first pixel is `px[2]`, blue
        let pic = &out.env_draws.iter().find(|(n, _)| n == "pic").unwrap().1;
        let DrawPrim::Raster { rgba, .. } = &pic[0].prim else { unreachable!() };
        assert_eq!(&rgba[..4], &[0, 0, 0xff, 0xff]);
    }

    /// Asked for a bulk feed, the spec names its pixels by index and the
    /// bytes wait in the sink: the same bytes the text wire holds as
    /// base64. Not asked, the wire is the text wire, byte for byte.
    // r[verify page.bulk]
    // r[verify page.bulk.opt-in]
    // r[verify page.bulk.once]
    #[test]
    fn raster_wire_names_a_bulk_feed_when_asked() {
        let p = raster_of(
            "[Img::Raster { x = 5.0px, y = 7.0px, w = 20.0px, h = 30.0px, cols = 1, pixels = [0x010203, -1] }]",
        );
        let text = crate::game::prim_json(&p);
        let ((first, again), bufs) = crate::bulk::collect(|| (crate::game::prim_json(&p), crate::game::prim_json(&p)));
        assert_eq!(first["bin"], 0);
        assert!(first.get("data").is_none(), "{first}");
        // one bitmap in two specs is one buffer
        assert_eq!(again["bin"], 0);
        assert_eq!(bufs.len(), 1);
        assert_eq!(bufs[0].elem, crate::bulk::Elem::U8);
        assert_eq!(&bufs[0].bytes[..], &[0xff, 0xff, 0xff, 0x00, 0x01, 0x02, 0x03, 0xff]);
        // every other key is the text wire's
        for k in ["kind", "x", "y", "w", "h", "px_w", "px_h", "smooth"] {
            assert_eq!(first[k], text[k], "{k}");
        }
        // and with the sink closed again the wire is text, as before
        assert_eq!(crate::game::prim_json(&p), text);
        assert_eq!(text["data"], "////AAECA/8=");
        assert!(text.get("bin").is_none());
    }

    /// A `poke` image node emits its children's prims plus a `Poke`
    /// affordance covering them, nested regions emit later, so the
    /// last match at a point is the deepest.
    #[test]
    fn image_tree_walks_poke() {
        let src = "enum Img {\n\
                       Rect { x: float, y: float, w: float, h: float, fill: str },\n\
                       Poke { on: str, at: [float], children: [Img] },\n\
                   }\n\
                   fn live() -> [Img] {\n\
                       [Img::Poke { on = \"outer\", at = [0.0, 0.0], children = [\n\
                           Img::Rect { x = 0.0, y = 0.0, w = 100.0, h = 50.0, fill = \"#000\" },\n\
                           Img::Poke { on = \"inner\", at = [0.0, 0.0], children = [\n\
                               Img::Rect { x = 10.0, y = 10.0, w = 20.0, h = 20.0, fill = \"#fff\" },\n\
                           ] },\n\
                       ] }]\n\
                   }\n";
        let (scenes, _) = live_draws_full(src).unwrap();
        let prims = &scenes[0].prims;
        let pokes: Vec<&LivePrim> = prims
            .iter()
            .filter(|p| matches!(&p.prim, DrawPrim::Poke { .. }))
            .collect();
        assert_eq!(pokes.len(), 2, "{prims:?}");
        // outer first, a last-match hit test hands the point to `inner`.
        assert!(
            matches!(&pokes[0].prim, DrawPrim::Poke { x, y, w, h, on, .. }
                if on == "outer" && *x == 0.0 && *y == 0.0 && *w == 100.0 && *h == 50.0),
            "{pokes:?}"
        );
        assert!(
            matches!(&pokes[1].prim, DrawPrim::Poke { x, y, w, h, on, .. }
                if on == "inner" && *x == 10.0 && *y == 10.0 && *w == 20.0 && *h == 20.0),
            "{pokes:?}"
        );
        // the wrapped rects still draw.
        assert_eq!(
            prims
                .iter()
                .filter(|p| matches!(&p.prim, DrawPrim::Rect { .. }))
                .count(),
            2
        );
    }

    /// `at` + `spin`/`zoom` on a node frame: `mat_mul` is left-to-right
    /// compose (outer ∘ inner), `trs_affine` puts the anchor last.
    #[test]
    // r[verify game.scene.tf]
    fn affine_helpers() {
        let id = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        assert_eq!(mat_mul(id, trs_affine(3.0, 4.0, 0.0, 2.0)), trs_affine(3.0, 4.0, 0.0, 2.0));
        // T(10,20)·R(π/2)·S(2): local (1,0) → at + R·z·(1,0) = (10, 22)
        let m = trs_affine(10.0, 20.0, std::f64::consts::FRAC_PI_2, 2.0);
        let (x, y) = mat_pt(m, 1.0, 0.0);
        assert!((x - 10.0).abs() < 1e-9 && (y - 22.0).abs() < 1e-9, "{x} {y}");
        // outer T(5,5) ∘ inner trs(1,0,0,2): (1,0) → inner (3,0) → (8,5)
        let mm = mat_mul([1.0, 0.0, 0.0, 1.0, 5.0, 5.0], [2.0, 0.0, 0.0, 2.0, 1.0, 0.0]);
        assert_eq!(mat_pt(mm, 1.0, 0.0), (8.0, 5.0));
    }

    /// A node with `spin` emits a `Tf` bracket around its children, the
    /// children keeping local coordinates; `spin == 0` stays the old
    /// translate bake, so `pose(x, y, kids)` is `group(x, y, kids)`.
    #[test]
    // r[verify game.scene.tf.pose]
    fn image_tree_walks_pose() {
        let src = "enum Img {\n\
                       Rect { x: float, y: float, w: float, h: float, fill: str },\n\
                       Pose { at: [float], spin: float, zoom: float, children: [Img] },\n\
                   }\n\
                   fn live() -> [Img] {\n\
                       [Img::Pose { at = [10.0, 0.0], spin = 1.5707963, zoom = 1.0, children = [\n\
                           Img::Rect { x = 0.0, y = 0.0, w = 10.0, h = 4.0, fill = \"#000\" },\n\
                       ] },\n\
                       Img::Pose { at = [50.0, 60.0], spin = 0.0, zoom = 1.0, children = [\n\
                           Img::Rect { x = 0.0, y = 0.0, w = 5.0, h = 5.0, fill = \"#fff\" },\n\
                       ] }]\n\
                   }\n";
        let (scenes, _) = live_draws_full(src).unwrap();
        let prims = &scenes[0].prims;
        // Tf head covers exactly its subtree, the rect inside stays local
        match &prims[0].prim {
            DrawPrim::Tf { m, n } => {
                assert_eq!(*n, 1, "{prims:?}");
                let (x, y) = mat_pt(*m, 10.0, 0.0);
                assert!((x - 10.0).abs() < 1e-4 && (y - 10.0).abs() < 1e-4, "{m:?} {x} {y}");
            }
            p => panic!("pose should emit Tf first, got {p:?}"),
        }
        match &prims[1].prim {
            DrawPrim::Rect { x, y, w, .. } => {
                assert!(*x == 0.0 && *y == 0.0 && *w == 10.0, "{:?}", prims[1].prim);
            }
            p => panic!("expected local rect, got {p:?}"),
        }
        // spin 0 zoom 1: no bracket, the at folds into the rect's coords
        match &prims[2].prim {
            DrawPrim::Rect { x, y, .. } => assert!(*x == 50.0 && *y == 60.0, "{:?}", prims[2].prim),
            p => panic!("expected baked rect, got {p:?}"),
        }
        assert_eq!(prims.len(), 3, "{prims:?}");
    }

    /// Zoom without spin bakes into the `Map` — a uniform scale on the
    /// subtree, no `Tf` head in the stream.
    #[test]
    // r[verify game.scene.tf.pose]
    fn image_tree_walks_pose_zoom_bakes() {
        let src = "enum Img {\n\
                       Rect { x: float, y: float, w: float, h: float, fill: str },\n\
                       Pose { at: [float], spin: float, zoom: float, children: [Img] },\n\
                   }\n\
                   fn live() -> [Img] {\n\
                       [Img::Pose { at = [10.0, 10.0], spin = 0.0, zoom = 2.0, children = [\n\
                           Img::Rect { x = 5.0, y = 5.0, w = 4.0, h = 4.0, fill = \"#000\" },\n\
                       ] }]\n\
                   }\n";
        let (scenes, _) = live_draws_full(src).unwrap();
        let prims = &scenes[0].prims;
        match &prims[0].prim {
            DrawPrim::Rect { x, y, w, h, .. } => {
                assert!(*x == 20.0 && *y == 20.0 && *w == 8.0 && *h == 8.0, "{:?}", prims[0].prim);
            }
            p => panic!("zoom should bake, got {p:?}"),
        }
        assert_eq!(prims.len(), 1);
    }

    /// `bounds_of` walks the flat run with its brackets composed: a
    /// rect rotated a quarter turn about its pose's anchor bounds its
    /// image, not its source rect. `Tf` itself contributes nothing.
    #[test]
    // r[verify game.scene.tf]
    fn bounds_of_composes_tf_brackets() {
        let prim = |p| LivePrim { prim: p, node: "t".into() };
        let rect = |x, y, w, h| DrawPrim::Rect { x, y, w, h, fill: None, stroke: None, hatch: None };
        let prims = vec![
            prim(rect(-10.0, -10.0, 4.0, 4.0)),
            prim(DrawPrim::Tf {
                m: trs_affine(10.0, 0.0, std::f64::consts::FRAC_PI_2, 1.0),
                n: 1,
            }),
            prim(rect(0.0, 0.0, 10.0, 4.0)),
            prim(rect(100.0, 100.0, 1.0, 1.0)),
        ];
        let b = bounds_of(&prims);
        // the rotated rect's corners land x∈[6,10], y∈[0,10]
        assert!(b[0] <= -10.0 && b[1] <= -10.0, "{b:?}");
        assert!((b[0] - (-10.0)).abs() < 1e-9, "{b:?}");
        assert!((b[2] - 101.0).abs() < 1e-9 && (b[3] - 101.0).abs() < 1e-9, "{b:?}");
        // just the bracket's run: [6,0]–[10,10]
        let b2 = bounds_of(&prims[1..3]);
        assert_eq!(b2, [6.0, 0.0, 10.0, 10.0], "{b2:?}");
    }

    /// The env pass (what a pin's `specs` draw) must keep the `Poke`
    /// head inside a `Pose`'s `Tf` bracket: the region mounts its
    /// overlay from that spec, and `stamp_tfs` puts the composed
    /// matrix on it downstream.
    /// A type with its own `draw` and `respond` beside `impl Draw` and
    /// `impl Respond`: the host's picture and its pointer call go through
    /// the pacts, and a type with only inherent methods still answers by
    /// name.
    // r[verify page.host-pacts.dispatch]
    #[test]
    fn host_calls_go_through_the_pacts() {
        let src = r##"
struct Dot { n: int }
impl Dot {
    fn draw(self) -> int { 7 }
    fn respond(self, ev: LitEv) -> Dot { Dot { n = self.n + 100 } }
}
impl Draw for Dot {
    fn draw(self) -> [Img] { [Img::Rect { x = 0.0px, y = 0.0px, w = 4.0px, h = 4.0px, fill = "#f00", stroke = "", stroke_w = 0.0px }] }
}
impl Respond for Dot {
    fn respond(self, ev: LitEv) -> Dot { Dot { n = self.n + 1 } }
}
struct Old { n: int }
impl Old {
    fn draw(self) -> [Img] { [Img::Rect { x = 0.0px, y = 0.0px, w = 2.0px, h = 2.0px, fill = "#00f", stroke = "", stroke_w = 0.0px }] }
    fn respond(self, ev: LitEv) -> Old { Old { n = self.n + 5 } }
}
let dot = Dot { n = 0 }
let old = Old { n = 0 }
"##;
        let out = live_page(src, true, None).unwrap_or_else(|e| panic!("{e:?}"));
        let pic = |n: &str| out.env_draws.iter().find(|(k, _)| k == n).map(|(_, p)| p.clone()).unwrap_or_default();
        assert!(matches!(pic("dot").first().map(|p| &p.prim), Some(DrawPrim::Rect { w, .. }) if *w == 4.0), "{:?}", pic("dot"));
        assert!(matches!(pic("old").first().map(|p| &p.prim), Some(DrawPrim::Rect { w, .. }) if *w == 2.0), "{:?}", pic("old"));
        let ev: Vec<(String, ArgVal)> = vec![("on".into(), ArgVal::Str("d".into())), ("kind".into(), ArgVal::Str("down".into()))];
        let r = respond_source(src, "dot", &ev).unwrap();
        assert_eq!(r.text, "Dot { n = 1 }");
        let r = respond_source(src, "old", &ev).unwrap();
        assert_eq!(r.text, "Old { n = 5 }");
    }

    #[test]
    // r[verify game.scene.tf]
    fn env_draw_keeps_poke_inside_pose() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
        let img = std::fs::read_to_string(dir.join("img.lina")).unwrap();
        let src = format!(
            "{img}\nstruct Fig {{ n: int }}\nimpl Draw for Fig {{\n    fn draw(self) -> [Img] {{\n        [pose(60.0px, 60.0px,\n            [Img::Poke {{ on = \"k\", at = (0.0px, 0.0px),\n                children = [rect(-10.0px, -10.0px, 20.0px, 20.0px, \"#ffffff\")] }}],\n            spin = 0.5)]\n    }}\n}}\nlet fig = Fig {{ n = 1 }}\n"
        );
        let out = live_page(&src, true, None).unwrap_or_else(|e| panic!("{e:?}"));
        let prims = &out
            .env_draws
            .iter()
            .find(|(n, _)| n == "fig")
            .expect("fig should draw")
            .1;
        assert!(
            matches!(&prims[0].prim, DrawPrim::Tf { n, .. } if *n == 2),
            "{prims:?}"
        );
        assert!(
            matches!(&prims[1].prim, DrawPrim::Poke { on, n, .. } if on == "k" && *n == 1),
            "{prims:?}"
        );
        assert!(matches!(&prims[2].prim, DrawPrim::Rect { .. }), "{prims:?}");
        assert_eq!(prims.len(), 3, "{prims:?}");
    }

    /// `retain_scoped` keeps `n` ranges honest: a dropped covered prim
    /// shortens every enclosing bracket; a dropped head re-homes its
    /// children into the parent range without dropping them.
    #[test]
    // r[verify game.scene.tf]
    fn retain_scoped_patches_bracket_counts() {
        let prim = |p| LivePrim { prim: p, node: "t".into() };
        let rect = |x| DrawPrim::Rect { x, y: 0.0, w: 1.0, h: 1.0, fill: None, stroke: None, hatch: None };
        let tf = |m, n| DrawPrim::Tf { m, n };
        let poke = |n| DrawPrim::Poke { x: 0.0, y: 0.0, w: 1.0, h: 1.0, on: "a".into(), n };
        let id = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
        // [Tf n=3, R0, Poke n=1, R1, R2] — drop R1 (inside both brackets)
        let mut prims = vec![prim(tf(id, 3)), prim(rect(0.0)), prim(poke(1)), prim(rect(1.0)), prim(rect(2.0))];
        retain_scoped(&mut prims, |p| !matches!(&p.prim, DrawPrim::Rect { x, .. } if *x == 1.0));
        let ns: Vec<usize> = prims
            .iter()
            .filter_map(|p| match &p.prim {
                DrawPrim::Tf { n, .. } | DrawPrim::Poke { n, .. } => Some(*n),
                _ => None,
            })
            .collect();
        assert_eq!(ns, [2, 0], "{prims:?}");
        // drop the Tf head instead: the children re-home, nothing covers them
        let mut prims = vec![prim(tf(id, 2)), prim(rect(0.0)), prim(rect(1.0))];
        retain_scoped(&mut prims, |p| !matches!(&p.prim, DrawPrim::Tf { .. }));
        assert_eq!(prims.len(), 2, "{prims:?}");
        assert!(prims.iter().all(|p| matches!(&p.prim, DrawPrim::Rect { .. })));
    }

    /// `stamp_tfs` gives every covered spec the composed matrix and
    /// leaves the `tf` heads in the stream for `n`-indexed ranges.
    #[test]
    // r[verify game.scene.tf]
    fn stamp_tfs_composes_brackets() {
        use serde_json::json;
        let mut specs = vec![
            json!({ "kind": "tf", "m": [1.0, 0.0, 0.0, 1.0, 5.0, 5.0], "n": 3 }),
            json!({ "kind": "rect", "x": 0.0 }),
            json!({ "kind": "tf", "m": [2.0, 0.0, 0.0, 2.0, 1.0, 0.0], "n": 1 }),
            json!({ "kind": "rect", "x": 0.0 }),
            json!({ "kind": "rect", "x": 0.0 }),
            json!({ "kind": "rect", "x": 0.0 }),
        ];
        stamp_tfs(&mut specs);
        assert!(specs[0].get("transform").is_none(), "heads stay bare");
        assert_eq!(specs[1]["transform"], json!([1.0, 0.0, 0.0, 1.0, 5.0, 5.0]));
        // nested: T(5,5) ∘ trs(1,0,0,2) — the inner translation rides
        // the outer linear half: [2,0,0,2,6,5]
        assert_eq!(specs[3]["transform"], json!([2.0, 0.0, 0.0, 2.0, 6.0, 5.0]));
        assert!(specs[4].get("transform").is_none(), "the bracket ended");
        assert!(specs[5].get("transform").is_none(), "past the bracket");
    }

    /// The respond loop end to end: a `Poke` "down" on card 2 calls
    /// `hand.respond`, which returns the flipped hand; `respond_source`
    /// hands back its literal and the `let` RHS span it rewrites, and
    /// the spliced source re-evaluates to the flipped card.
    // r[verify program.livelit]
    #[test]
    fn respond_flips_a_card() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
        let own = std::fs::read_to_string(dir.join("cards.lina")).unwrap();
        let src = splice_includes(&own, crate::shipped::resolver()).unwrap();
        let mut ev: Vec<(String, ArgVal)> = [
            ("on", ArgVal::Str("c3s".into())),
            ("kind", ArgVal::Str("down".into())),
            ("x", ArgVal::Float(80.0)),
            ("y", ArgVal::Float(10.0)),
            ("dx", ArgVal::Float(0.0)),
            ("dy", ArgVal::Float(0.0)),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        // r[verify program.livelit.literal]
        // `hand` is computed, a plain click refuses rather than baking
        // `deal(deck(), 5)` away; the host's shift-click sends `bake`.
        let refused = respond_source(&src, "hand", &ev).unwrap_err();
        assert!(
            refused.contains("is computed") && refused.contains("deal(deck(), 5)"),
            "{refused}"
        );
        ev.push(("bake".into(), ArgVal::Bool(true)));
        let out = respond_source(&src, "hand", &ev).unwrap();
        assert_eq!(&src[out.span.0..out.span.1], "deal(deck(), 5)");
        // the literal spells every field, bake, not shorthand
        assert!(out.text.starts_with("Hand { cards = ["), "{:?}", out.text);
        assert!(out.text.contains("face = Face::Down"), "{:?}", out.text);
        assert!(out.text.contains("suit = Suit::"), "{:?}", out.text);
        // apply the write-back: the new source's `hand` has card 2 down.
        let baked = format!("{}{}{}", &src[..out.span.0], out.text, &src[out.span.1..]);
        let env = live_page(&baked, true, None).unwrap().env;
        let hand = env
            .iter()
            .find(|(n, _)| n == "hand")
            .map(|(_, v)| v)
            .unwrap();
        let Inspect::Instance { fields, .. } = hand else {
            panic!("hand not an instance: {hand:?}")
        };
        let Some(Inspect::Array(cards)) = fields.iter().find(|(n, _)| n == "cards").map(|(_, v)| v)
        else {
            panic!("no cards: {fields:?}")
        };
        let up = |i: usize| -> bool {
            let Inspect::Instance { fields, .. } = &cards[i] else {
                panic!("card {i} not an instance")
            };
            fields
                .iter()
                .find(|(n, _)| n == "face")
                .and_then(|(_, v)| match v {
                    Inspect::Instance { type_name, .. } => Some(type_name == "Face::Up"),
                    _ => None,
                })
                .expect("no face")
        };
        assert!(up(0) && up(1) && !up(2) && up(3) && up(4));
    }

    // r[verify pat.grid]
    /// A `Pat` binding draws as a step grid: a column per top-level step,
    /// a row per distinct token, a `Poke` per plain cell keyed `s{i}:{tok}`,
    /// plus `add`/`drop`. A bracketed step is a column without pokes.
    #[test]
    fn pat_binding_draws_a_step_grid() {
        let src = "use music;\nlet beat = pat\"bd ~ [sd sd] bd\";\nlet score = music::pattern(\"E5 .25b\");\n";
        let out = live_page(src, true, None).unwrap_or_else(|e| panic!("{e:?}"));
        let prims = &out
            .env_draws
            .iter()
            .find(|(n, _)| n == "beat")
            .expect("no picture for beat")
            .1;
        let pokes: Vec<&str> = prims
            .iter()
            .filter_map(|p| match &p.prim {
                DrawPrim::Poke { on, .. } => Some(on.as_str()),
                _ => None,
            })
            .collect();
        // one row (`bd`): steps 0, 1, 3 are plain cells; step 2 is a group
        assert_eq!(
            pokes,
            vec!["s0:bd", "s1:bd", "s3:bd", "add", "drop"],
            "{pokes:?}"
        );
        assert!(out.env_draw_auto.iter().any(|n| n == "beat"));
        // a score has no mini-notation to grid, the generic picture (or none)
        let score_pokes = out
            .env_draws
            .iter()
            .find(|(n, _)| n == "score")
            .map(|(_, p)| {
                p.iter()
                    .filter(|p| matches!(p.prim, DrawPrim::Poke { .. }))
                    .count()
            })
            .unwrap_or(0);
        assert_eq!(score_pokes, 0);
    }

    /// Grid gestures rewrite exactly one top-level step of the string.
    #[test]
    fn pat_step_edits_one_step() {
        assert_eq!(pat_step("bd ~ sd", "s1:bd").as_deref(), Some("bd bd sd"));
        assert_eq!(pat_step("bd ~ sd", "s0:bd").as_deref(), Some("~ ~ sd"));
        assert_eq!(
            pat_step("bd [sd sd]", "add").as_deref(),
            Some("bd [sd sd] ~")
        );
        assert_eq!(
            pat_step("bd [sd sd] ~", "drop").as_deref(),
            Some("bd [sd sd]")
        );
        assert_eq!(pat_step("bd", "drop"), None);
        assert_eq!(pat_step("bd", "s4:bd"), None);
        assert_eq!(pat_step("bd", "opp"), None);
    }

    // r[verify program.livelit.literal]
    /// A grid click on a `Pat` binding splices the pattern string inside
    /// its `let` (the combinator chain around it survives) and the
    /// spliced source re-evaluates to the edited pattern.
    #[test]
    fn respond_splices_the_pattern_literal() {
        let src = "use music;\nlet beat = pat\"bd ~ sd ~\".slow(2);\nlet w = 1;\n";
        let ev = vec![("on".to_string(), ArgVal::Str("s1:sd".into()))];
        let out = respond_source(src, "beat", &ev).unwrap();
        assert_eq!(&src[out.span.0..out.span.1], "bd ~ sd ~");
        assert_eq!(out.text, "bd sd sd ~");
        let edited = format!("{}{}{}", &src[..out.span.0], out.text, &src[out.span.1..]);
        assert!(edited.contains("pat\"bd sd sd ~\".slow(2)"), "{edited}");
        let env = live_page(&edited, true, None).unwrap().env;
        let (_, beat) = env.iter().find(|(n, _)| n == "beat").unwrap();
        let Inspect::Instance { fields, .. } = beat else {
            panic!("{beat:?}")
        };
        let haps = fields
            .iter()
            .find(|(n, _)| n == "haps")
            .map(|(_, v)| v)
            .unwrap();
        let Inspect::Array(haps) = haps else { panic!() };
        assert_eq!(haps.len(), 3);
        // the string written any other way isn't found: an honest refusal
        let src2 = "use music;\nconst S = \"bd ~\";\nlet beat = music::pat(S);\n";
        let err = respond_source(src2, "beat", &ev).unwrap_err();
        assert!(err.contains("isn't written in its `let`"), "{err}");
    }

    // r[verify pat.literal.roundtrip]
    /// A pristine pattern prints as its tagged literal; one a combinator
    /// touched falls back to the struct spelling.
    #[test]
    fn repr_pat_is_the_tagged_literal() {
        let src = "use music;\nlet a = pat\"bd ~ sd\";\nlet b = pat\"bd ~ sd\".fast(2);\nlet c = music::pattern(\"E5 .25b\");\n";
        let env = live_page(src, true, None).unwrap().env;
        let get = |n: &str| {
            env.iter()
                .find(|(k, _)| k == n)
                .map(|(_, v)| repr(v).unwrap())
                .unwrap()
        };
        assert_eq!(get("a"), "pat\"bd ~ sd\"");
        assert!(get("b").starts_with("Pat { period = "), "{}", get("b"));
        assert!(get("c").starts_with("Pat { period = "), "{}", get("c"));
    }

    /// `game::` calls inside a `draw` method draw in the card's picture,
    /// under the picture `draw` returns (the `live_*` rule), in written
    /// order, faded brackets included.
    // r[verify page.scene.draw-prims]
    #[test]
    fn game_prims_in_a_draw_method_draw_under_its_picture() {
        let src = r##"
use game;
struct Sky { n: int }
impl Draw for Sky {
    fn draw(self) -> [Img] {
        game::rect(0.0px, 0.0px, 50.0px, 50.0px, "#102030", null, 0.0px);
        game::push_alpha(0.5);
        game::rect(5.0px, 5.0px, 10.0px, 10.0px, "#ffffff", null, 0.0px);
        game::pop_alpha();
        [Img::Ellipse { x = 20.0px, y = 20.0px, w = 4.0px, h = 4.0px, fill = "#ff0000", stroke = "", stroke_w = 0.0px }]
    }
}
let sky = Sky { n = 1 }
"##;
        let out = live_page(src, true, None).unwrap_or_else(|e| panic!("{e:?}"));
        let prims = &out.env_draws.iter().find(|(n, _)| n == "sky").expect("sky draws").1;
        let kinds: Vec<String> = prims.iter().map(|p| format!("{:?}", p.prim).split([' ', '{']).next().unwrap().to_string()).collect();
        assert_eq!(kinds, vec!["Rect", "Layer", "Rect", "Ellipse"], "{prims:?}");
        assert!(!out.prints.iter().any(|p| p.warn), "{:?}", out.prints);
    }

    /// A key pressed while an interactive picture has focus reaches its
    /// `respond` as `Gesture::Key` with the key's name; a pointer event
    /// still carries `key: ""`.
    // r[verify program.livelit.key]
    #[test]
    fn a_key_reaches_respond() {
        let src = r##"
enum Tool { Rect, Circle }
struct Pad { tool: Tool, taps: int }
impl Draw for Pad {
    fn draw(self) -> [Img] { [Img::Poke { on = "pad", at = (0.0px, 0.0px), children = [] }] }
}
impl Respond for Pad {
    fn respond(self, ev: LitEv) -> Pad {
        if ev.kind == Gesture::Key && ev.key == "c" { return Pad { tool: Tool::Circle, taps: self.taps }; }
        if ev.kind == Gesture::Down && ev.key == "" { return Pad { tool: self.tool, taps: self.taps + 1 }; }
        self
    }
}
let pad = Pad { tool: Tool::Rect, taps: 0 }
"##;
        let key: Vec<(String, ArgVal)> = vec![("kind".into(), ArgVal::Str("key".into())), ("key".into(), ArgVal::Str("c".into()))];
        assert_eq!(respond_source(src, "pad", &key).unwrap().text, "Pad { tool = Tool::Circle, taps = 0 }");
        let tap: Vec<(String, ArgVal)> = vec![("on".into(), ArgVal::Str("pad".into())), ("kind".into(), ArgVal::Str("down".into()))];
        assert_eq!(respond_source(src, "pad", &tap).unwrap().text, "Pad { tool = Tool::Rect, taps = 1 }");
    }

    /// A response's `game::sfx` rides the response boundary as an edge
    /// effect; it is not stored in the literal the gesture writes.
    // r[verify program.livelit.fx]
    #[test]
    fn respond_fx_rides_the_write_back() {
        let src = r##"
use game;
struct Pad { taps: int }
impl Draw for Pad {
    fn draw(self) -> [Img] { [Img::Poke { on = "pad", at = (0.0px, 0.0px), children = [] }] }
}
impl Respond for Pad {
    fn respond(self, ev: LitEv) -> Pad {
        game::sfx([0.12, 0.0, 440.0]);
        Pad { taps: self.taps + 1 }
    }
}
let pad = Pad { taps: 0 }
"##;
        let ev: Vec<(String, ArgVal)> = vec![("on".into(), ArgVal::Str("pad".into())), ("kind".into(), ArgVal::Str("down".into()))];
        let out = respond_source(src, "pad", &ev).unwrap();
        assert_eq!(out.text, "Pad { taps = 1 }");
        assert!(
            matches!(&out.fx[..], [GameOut::Sfx { params, .. }] if params.len() >= 3 && params[2] == 440.0),
            "{:?}", out.fx
        );
    }

    /// `Img::View` lowers to a `View` head over its children, and a
    /// picture's measured bounds are the view's rect, whatever the
    /// children reach.
    // r[verify program.picture.view]
    #[test]
    fn a_view_frames_its_picture() {
        let src = r##"
struct Canvas { x: float }
impl Draw for Canvas {
    fn draw(self) -> [Img] {
        [Img::View { x = 10.0px, y = 20.0px, w = 100.0px, h = 50.0px, children = [
            Img::Rect { x = self.x * 1.0px, y = 30.0px, w = 40.0px, h = 10.0px, fill = "#f00", stroke = "", stroke_w = 0.0px },
        ] }]
    }
}
let c = Canvas { x = 500.0 }
"##;
        let out = live_page(src, true, None).unwrap_or_else(|e| panic!("{e:?}"));
        let prims = &out.env_draws.iter().find(|(n, _)| n == "c").expect("c draws").1;
        assert!(matches!(&prims[0].prim, DrawPrim::View { x, y, w, h, n: 1 } if *x == 10.0 && *y == 20.0 && *w == 100.0 && *h == 50.0), "{prims:?}");
        assert!(matches!(&prims[1].prim, DrawPrim::Rect { x, .. } if *x == 500.0), "{prims:?}");
        assert_eq!(bounds_of(prims), [10.0, 20.0, 110.0, 70.0]);
        assert!(!out.prints.iter().any(|p| p.warn), "{:?}", out.prints);
    }

    /// The livelit write-back keeps each field's unit and writes the
    /// corpus style (`name = value`): a `respond` that returns a `px` field
    /// writes source that compiles to the same value, and a second
    /// write-back of that source is byte-identical.
    // r[verify program.livelit.literal.units]
    #[test]
    fn write_back_keeps_units() {
        let page = |lit: &str| {
            format!(
                "struct V {{ x: px, y: px }}\nstruct P {{ at: V, trail: [px], r: float, n: int }}\nimpl Draw for P {{\n    fn draw(self) -> [Img] {{ [Img::Poke {{ on = \"p\", at = (0.0px, 0.0px), children = [] }}] }}\n}}\nimpl Respond for P {{\n    fn respond(self, ev: LitEv) -> P {{ P {{ at: V {{ x: self.at.x + 10.5px, y: 3px }}, trail: self.trail + [self.at.x], r: 0.1 + 0.2, n: self.n + 1 }} }}\n}}\nlet p = {lit}\n"
            )
        };
        let ev: Vec<(String, ArgVal)> = vec![("on".into(), ArgVal::Str("p".into())), ("kind".into(), ArgVal::Str("down".into()))];
        let src = page("P { at: V { x: 0px, y: 0px }, trail: [], r: 0.0, n: 0 }");
        let r = respond_source(&src, "p", &ev).unwrap();
        assert_eq!(r.text, "P { at = V { x = 10.5px, y = 3.0px }, trail = [0.0px], r = 0.30000000000000004, n = 1 }");
        // the written source compiles, and a second tap writes the same way
        let once = page(&r.text);
        let r2 = respond_source(&once, "p", &ev).unwrap();
        assert_eq!(r2.text, "P { at = V { x = 21.0px, y = 3.0px }, trail = [0.0px, 10.5px], r = 0.30000000000000004, n = 2 }");
        let twice = page(&r2.text);
        let r3 = respond_source(&twice, "p", &ev).unwrap();
        assert!(r3.text.starts_with("P { at = V { x = 31.5px"), "{}", r3.text);
        // the same value writes back byte-identical
        let same = |lit: &str| {
            let src = format!("struct V {{ x: px, y: px }}\nimpl Draw for V {{\n    fn draw(self) -> [Img] {{ [] }}\n}}\nimpl Respond for V {{\n    fn respond(self, ev: LitEv) -> V {{ self }}\n}}\nlet v = {lit}\n");
            respond_source(&src, "v", &ev).unwrap().text
        };
        let a = same("V { x: 2.5px, y: 7px }");
        assert_eq!(a, "V { x = 2.5px, y = 7.0px }");
        assert_eq!(same(&a), a);
    }

    /// `repr` round-trips container and variant shapes; refuses what a
    /// literal can't say.
    #[test]
    fn repr_shapes() {
        assert_eq!(repr(&Inspect::Int(3)), Some("3".into()));
        assert_eq!(repr(&Inspect::Float(1.5)), Some("1.5".into()));
        assert_eq!(repr(&Inspect::Float(2.0)), Some("2.0".into()));
        assert_eq!(repr(&Inspect::Float(f64::NAN)), None);
        assert_eq!(
            repr(&Inspect::Str("a\"b\nc".into())),
            Some("\"a\\\"b\\nc\"".into())
        );
        assert_eq!(
            repr(&Inspect::Dict(vec![
                ("a".into(), Inspect::Int(1)),
                ("b".into(), Inspect::Bool(true)),
            ])),
            Some("{ a: 1, b: true }".into())
        );
        // a key that can't spell as an ident refuses the whole dict
        assert_eq!(
            repr(&Inspect::Dict(vec![("not ident".into(), Inspect::Int(1))])),
            None
        );
        // unit variant, bare qualified path, no braces
        assert_eq!(
            repr(&Inspect::Instance {
                type_name: "Suit::Spades".into(),
                fields: vec![],
                variant: Some(0),
            }),
            Some("Suit::Spades".into())
        );
        // named-field variant
        assert_eq!(
            repr(&Inspect::Instance {
                type_name: "Card".into(),
                fields: vec![
                    ("rank".into(), Inspect::Int(7)),
                    ("up".into(), Inspect::Bool(false)),
                ],
                variant: None,
            }),
            Some("Card { rank = 7, up = false }".into())
        );
        // tuple variant, positional, names dropped
        assert_eq!(
            repr(&Inspect::Instance {
                type_name: "E::V".into(),
                fields: vec![
                    ("0".into(), Inspect::Int(1)),
                    ("1".into(), Inspect::Str("s".into())),
                ],
                variant: Some(0),
            }),
            Some("E::V(1, \"s\")".into())
        );
        // a fn inside refuses the whole value
        assert_eq!(
            repr(&Inspect::Array(vec![
                Inspect::Int(1),
                Inspect::Fn(lina::vm::BodyId::ZERO),
            ])),
            None
        );
        assert_eq!(repr(&Inspect::Cycle), None);
    }

    /// `let` RHS spans: typed, `else`-armed, and destructured lets land
    /// exactly; non-let statements and other names stay None.
    #[test]
    fn let_rhs_spans() {
        let cases = [
            ("let hand = deal(d, 5)", "hand", Some("deal(d, 5)")),
            ("  let hand = deal(d, 5);", "hand", Some("deal(d, 5)")),
            ("let hand: [int] = deal(d)", "hand", Some("deal(d)")),
            ("let hand = deal(d) else backup", "hand", Some("deal(d)")),
            ("let {hand, foot} = pair()", "hand", None),
            ("let handy = 1", "hand", None),
            ("check hand == 1", "hand", None),
        ];
        for (src, name, want) in cases {
            let got = let_rhs(src, name).map(|(span, _)| span);
            assert_eq!(
                got.map(|(s, e)| src[s..e].to_string()),
                want.map(str::to_string),
                "{src:?} / {name}"
            );
        }
    }

    /// A page's cards join with no final newline; the last card's `let`
    /// must still compile in the check run (`let` at the end of the
    /// input wants a `;` by `mimas.stmt.trailing`, a newline is one).
    #[test]
    fn a_trailing_let_without_a_newline_still_compiles() {
        let report = run_source("let x = 5\ncheck x == 5\nlet y = x + 1");
        assert!(report.compile_error.is_none(), "{}", report.summary());
        assert!(report.ok(), "{}", report.summary());
        assert_eq!(report.check_count(), 1);
    }

    /// A name is data when it is constant-evaluable as written: a `const`,
    /// or a call of a fn whose body is a literal (through any depth of
    /// such fns). A fn that builds its value is computed, so `deal(deck(),
    /// 5)` keeps its refusal.
    // r[verify program.livelit.literal]
    #[test]
    fn const_evaluable_calls_are_data() {
        let src = "fn bits() -> [int] { [1, 0, 1] }\n\
                   fn more() -> [int] { bits() }\n\
                   fn built() -> [int] { [x * 2 for x in bits()] }\n\
                   fn noisy() -> [int] { let v = [1]; v }\n\
                   const TABLE = [1, 1]\n\
                   struct K { b: [int] }\n\
                   fn k(b: [int]) -> K { K { b = b } }\n\
                   let a = k(bits())\n\
                   let b = k(more())\n\
                   let c = k(built())\n\
                   let d = k(TABLE)\n\
                   let e = bits()\n\
                   let f = k([1])\n\
                   let g = k(noisy())\n\
                   let h = k(unknown())\n\
                   fn art(s: str) -> [int] { let v = [1]; v }\n\
                   fn deck() -> [int] { art(\"\") }\n\
                   let i = k(deck())\n";
        let flag = |n: &str| let_rhs(src, n).map(|(_, lit)| lit);
        assert_eq!(flag("a"), Some(true), "a literal-bodied fn call is data");
        assert_eq!(flag("b"), Some(true), "through another such fn");
        assert_eq!(flag("c"), Some(false), "a comprehension computes");
        assert_eq!(flag("d"), Some(true), "a const is data");
        assert_eq!(flag("e"), Some(true), "bare const fn call");
        assert_eq!(flag("f"), Some(true), "constructor on a literal");
        assert_eq!(flag("g"), Some(false), "a body with statements computes");
        assert_eq!(flag("h"), Some(false), "an unknown name computes");
        assert_eq!(
            flag("i"),
            Some(false),
            "a constructor call inside a fn body is not data"
        );
    }

    /// A kit's header example is code a reader copies first, so it must
    /// compile. An example is a run of lines indented four spaces in the
    /// header (a leading ``` prose island, or `//` lines) whose first
    /// line opens with `let`; it compiles after `use "<kit>";` with the
    /// kit's include closure spliced in.
    /// r[verify include.header-example]
    #[test]
    fn kit_header_examples_compile() {
        let (pages, all) = crate::shipped::pages();
        let mut checked = 0;
        let mut problems = Vec::new();
        for path in &all {
            let stem = path.file_stem().unwrap().to_string_lossy().to_lowercase();
            if !stem.ends_with("-kit") {
                continue;
            }
            let src = std::fs::read_to_string(path).unwrap();
            // The header is a leading ``` prose island (code indented
            // four spaces) or, in older kits, a run of `//` lines (code
            // four spaces past the comment's own).
            let lines: Vec<&str> = src.lines().collect();
            let (header, indent): (Vec<&str>, &str) = if lines.first() == Some(&"```") {
                (lines[1..].iter().take_while(|l| **l != "```").copied().collect(), "    ")
            } else {
                (lines.iter().take_while(|l| l.starts_with("//")).copied().collect(), "//     ")
            };
            let mut runs: Vec<Vec<String>> = Vec::new();
            let mut open = false;
            for line in header {
                match line.strip_prefix(indent) {
                    // a run opens at a `let` and keeps deeper-indented lines
                    Some(code) if open || code.starts_with("let ") => {
                        if !open {
                            runs.push(Vec::new());
                            open = true;
                        }
                        runs.last_mut().unwrap().push(code.to_string());
                    }
                    _ => open = false,
                }
            }
            for run in runs {
                let own = format!("use \"{stem}\";\n{}\n", run.join("\n"));
                let spliced = crate::splice_includes(&own, |name| {
                    pages
                        .get(&name.to_lowercase())
                        .map(|p| std::fs::read_to_string(p).unwrap())
                })
                .unwrap_or_else(|e| panic!("{stem}: {e:?}"));
                // `data("card")` is the host's: stand in a one-row table
                let spliced = if spliced.contains("data(") {
                    format!("use std::polars::*;\nfn data(name: str) -> DataFrame! {{ std::polars::from_csv(\"a\\n1\")! }}\n{spliced}")
                } else {
                    spliced
                };
                let report = crate::run_source(&spliced);
                checked += 1;
                if let Some(err) = report.compile_error {
                    problems.push(format!("{stem}: `{}`\n{err}", run.join(" / ")));
                }
            }
        }
        // the floor proves the header parse still finds examples: the
        // shipped dirs hold one `let` example today (chart-kit)
        assert!(checked >= 1, "found {checked} header examples");
        assert!(problems.is_empty(), "{}", problems.join("\n\n"));
    }

    /// Shipped pages must lint clean: a warning means either a real
    /// mistake in the page or a grades-pass bug, both are ours, not
    /// the reader's. Each page compiles as named files (its `use "…"`
    /// closure in discovery order) so a warning attributes to the file
    /// that owns it; `use` lines are inert `Use::Host` no-ops, so this
    /// is the splice's semantics with file names kept.
    /// r[verify lina.std.lint-clean]
    #[test]
    fn shipped_pages_lint_clean() {
        let (pages, all) = crate::shipped::pages();
        // A page only ever compiled as an include can't stand alone,
        // its code is linted inside every consumer's compile instead.
        let consumed = crate::shipped::consumed_stems(&all, &pages);
        // Pages that only compile spliced after a sibling, the
        // gradebook appends hw1-secret's hidden checks to each
        // submission, so it compiles after hw1-alice's.
        const TAIL: &[(&str, &str)] = &[("hw1-secret", "hw1-alice"), ("hw2-secret", "hw2-alice"), ("hw3-secret", "hw3-alice")];
        // A page's `allow` property hides warnings by code, the seed
        // sets it (`meta` in src/lessons.ts); mirrored here per page.
        const ALLOW: &[(&str, &str)] = &[("n2t-lib", "shadowed_builtin"), ("rival-run", "loop_call")];
        let mut problems = Vec::new();
        for path in &all {
            let mut own = std::fs::read_to_string(path).unwrap();
            let stem = path.file_stem().unwrap().to_string_lossy().to_lowercase();
            if let Ok(only) = std::env::var("DSA_LINT_ONLY") {
                if !only.split(',').any(|f| stem == f.trim().to_lowercase()) {
                    continue;
                }
            }
            if !crate::shipped::builds_here(path, &own) {
                continue;
            }
            // An `embed` lands its page mid-file (page-marked, so the
            // lint still attributes it) where it can see this page's
            // names; the whole closure rides inside the splice then, so
            // the members walk below has nothing left to prepend.
            let resolve = |name: &str| {
                Some(
                    pages
                        .get(&name.to_lowercase())
                        .map(|p| std::fs::read_to_string(p).unwrap())
                        .unwrap_or_default(),
                )
            };
            let mut members: Vec<(String, String)> = Vec::new();
            if let Some((_, head)) = TAIL.iter().find(|(tail, _)| *tail == stem) {
                let head_src = std::fs::read_to_string(pages.get(*head).unwrap()).unwrap();
                // The head page splices too, hw2-alice carries the
                // kit's `LL` pact and the hw2-run loop, or `SList`'s
                // impls compile against nothing.
                let head_src =
                    crate::splice_includes(&head_src, resolve).unwrap_or_else(|missing| {
                        panic!("{}: head includes: {missing:?}", path.display())
                    });
                members.push((head.to_string(), head_src));
            }
            let in_place = crate::include_sites(&own).iter().any(|s| s.embed);
            if in_place {
                own = crate::splice_includes(&own, resolve).unwrap_or_else(|missing| {
                    panic!("{}: in-place includes: {missing:?}", path.display())
                });
            }
            // The closure in run order, the walk `splice_includes` takes,
            // plus bare `use page;` lines naming a shipped page. A relative
            // or `.memex` name resolves next to the page that writes it
            // (`shipped::closure`), and a name that names no file fails
            // the sweep here.
            let skip: Vec<std::path::PathBuf> = members
                .iter()
                .filter_map(|m| pages.get(&m.0).cloned())
                .collect();
            // An embed's splice already carries its closure inside
            // `own`; ordering it again would splice its imports twice.
            let order_src = if in_place { "" } else { own.as_str() };
            let order = crate::shipped::closure(path, order_src, &skip, &pages)
                .unwrap_or_else(|missing| panic!("{}: includes: {missing:?}", path.display()));
            // Comment out each `use name;` line, linewise, not a
            // substring replace: sheets-test quotes `use sheets;`
            // inside backticks in its own header comment.
            for name in crate::shipped::bare_use_page(&own, &pages) {
                let pat = format!("use {name};");
                own = own
                    .lines()
                    .map(|l| {
                        if l.trim() == pat {
                            format!("// {l} — spliced by the lint sweep")
                        } else {
                            l.to_string()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
            }
            members.extend(order);
            // The page compiles last: its splices must already be in scope.
            members.push((stem.clone(), own.clone()));
            // The host's marks (`on`, `command`, `kind`) are legal in every
            // host compile (`manifest::MARK_TAIL`). Here each member is its
            // own file and a mark is checked per file, so each gets a reader.
            for (i, m) in members.iter_mut().enumerate() {
                m.1.push_str(&format!(
                    "\nfn __host_marks_{i}() -> int {{ fns!(on).len() + fns!(command).len() + fns!(kind).len() }}\n"
                ));
            }
            // data-card accessor stub the app prepends (`_name` reads as
            // intentionally unused, matching the app's real `fn data`).
            // A kit can make the call for its page (sightwords-kit reads
            // `data("sightwords")` for sightword-camera), so look at every
            // member, not only the page's own text.
            let calls_data = |src: &str| {
                src.match_indices("data(").any(|(i, _)| {
                    i == 0
                        || (!src.as_bytes()[i - 1].is_ascii_alphanumeric()
                            && src.as_bytes()[i - 1] != b'_')
                })
            };
            if members.iter().any(|(_, src)| calls_data(src))
                && !members.iter().any(|(_, src)| src.contains("fn data("))
            {
                members.insert(
                    0,
                    (
                        "data-stub".to_string(),
                        "use std::polars::*;\nfn data(_name: str) -> DataFrame! {\n    std::polars::from_csv(\"k\\n1\\n\")!\n}\n".to_string(),
                    ),
                );
            }
            let files: Vec<(&str, &str)> = members
                .iter()
                .map(|(n, s)| (n.as_str(), s.as_str()))
                .collect();
            match lina::vm::Vm::compile_files(&files, |api| {
                crate::runtime::install(api, crate::runtime::Runtime::Notebook);
            }) {
                Ok(vm) => {
                    for w in diag::warnings_of(&vm) {
                        if ALLOW
                            .iter()
                            .any(|(p, c)| w.file == *p && w.code.as_deref() == Some(c))
                        {
                            continue;
                        }
                        problems.push(format!(
                            "{}:{}:{} {}",
                            w.file,
                            w.line,
                            w.col,
                            w.text.lines().next().unwrap_or_default().trim()
                        ));
                    }
                }
                Err(e) => {
                    // An include-only page fails standalone because its
                    // consumers' names aren't in scope, every consumer
                    // compiles it in context, so nothing slips.
                    if !consumed.contains(&stem) {
                        problems.push(format!(
                            "=== {}: {e}",
                            path.file_name().unwrap().to_string_lossy()
                        ));
                    }
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    fn width_and_gaps(prims: &[LivePrim]) -> (f64, usize) {
        let w = match &prims[0].prim {
            DrawPrim::Rect { w, .. } => *w,
            p => panic!("no backdrop: {p:?}"),
        };
        let gaps = prims
            .iter()
            .filter(|p| matches!(&p.prim, DrawPrim::Text { text, .. } if text.starts_with('⋯')))
            .count();
        (w, gaps)
    }

    /// A long list keeps its ends and folds the middle into one `⋯` instead of growing
    /// past the page -- arrays, index lists and `next` chains alike.
    #[test]
    fn long_lists_fold_their_middle() {
        let src = "struct Node { val: int, next: index? }\n\
                   struct List { nodes: [Node], head: index? }\n\
                   fn push_front(l: List, v: int) {\n\
                       l.nodes.push(Node { val = v, next = l.head });\n\
                       l.head = l.nodes.len() - 1;\n\
                   }\n\
                   struct RNode { val: int, next: RNode? }\n\
                   struct RList { head: RNode?, len: int }\n\
                   let l = List { nodes = [], head = null };\n\
                   let r = RList { head = null, len = 0 };\n\
                   let xs: [int] = [];\n\
                   let i = 0;\n\
                   while i < 200 {\n\
                       push_front(l, i);\n\
                       r.head = RNode { val = i, next = r.head };\n\
                       r.len += 1;\n\
                       xs.push(i);\n\
                       i += 1;\n\
                   }\n";
        // collapsed pointers stay stubs until their edge opens: `l.nodes`,
        // and enough of `r`'s `next` spine that its middle still folds
        let open: std::collections::HashSet<String> = [
            "l.nodes",
            "r.head",
            "r.head.next",
            "r.head.next.next",
            "r.head.next.next.next",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let out = live_page(src, true, Some(&open)).unwrap_or_else(|e| panic!("{e:?}"));
        for name in ["l", "r", "xs"] {
            let (_, prims) = out.env_draws.iter().find(|(n, _)| n == name).expect(name);
            let (w, gaps) = width_and_gaps(prims);
            assert!(w < 700.0, "{name} is {w} wide");
            assert_eq!(gaps, 1, "{name}: {prims:#?}");
            if let Ok(dir) = std::env::var("DIAG_SVG") {
                std::fs::write(format!("{dir}/long_{name}.svg"), autodiagram::to_svg(prims))
                    .unwrap();
            }
        }
        // the index list's head points at the last card, past the fold
        let (_, prims) = out.env_draws.iter().find(|(n, _)| n == "l").unwrap();
        assert!(prims
            .iter()
            .any(|p| matches!(&p.prim, DrawPrim::Text { text, .. } if text == "199")));
        assert!(has_arrow(prims, autodiagram::IDX));
    }

    /// Pointers draw collapsed: a `▸` stub plus an `Expand` affordance until
    /// the edge's path key is opened, then the referent boxes up and the
    /// arrow returns. References into an already-placed object (the cyclic
    /// `prev`) draw regardless of expansion.
    #[test]
    fn pointers_collapse_and_expand() {
        let src = "struct Node { val: int, next: Node?, prev: Node? }\n\
                   let a = Node { val = 1, next = null, prev = null };\n\
                   let b = Node { val = 2, next = null, prev = a };\n\
                   a.next = b;\n";
        let node_boxes = |prims: &[LivePrim]| {
            prims
                .iter()
                .filter(|p| matches!(&p.prim, DrawPrim::Text { text, .. } if text == "Node"))
                .count()
        };
        let arrowheads = |prims: &[LivePrim]| {
            prims
                .iter()
                .filter(|p| matches!(&p.prim, DrawPrim::Path { closed: true, .. }))
                .count()
        };
        let stub = |prims: &[LivePrim]| {
            prims
                .iter()
                .any(|p| matches!(&p.prim, DrawPrim::Text { text, .. } if text == "▸"))
        };

        // collapsed: `a` alone, `a.next` is a stub, `b` unplaced
        let out = live_page(src, true, None).unwrap();
        let (_, prims) = out.env_draws.iter().find(|(n, _)| n == "a").unwrap();
        assert_eq!(node_boxes(prims), 1, "{prims:#?}");
        assert!(stub(prims), "no ▸ stub: {prims:#?}");
        assert!(prims.iter().any(|p| matches!(&p.prim,
            DrawPrim::Expand { key, open, .. } if key == "a.next" && !open)));
        // label -> a is the only arrow
        assert_eq!(arrowheads(prims), 1, "{prims:#?}");

        // open `a.next`: `b` boxes up, and its `prev` back-edge draws since
        // `a` is already placed, three arrowheads, no stubs left
        let open: std::collections::HashSet<String> = ["a.next".to_string()].into_iter().collect();
        let out = live_page(src, true, Some(&open)).unwrap();
        let (_, prims) = out.env_draws.iter().find(|(n, _)| n == "a").unwrap();
        assert_eq!(node_boxes(prims), 2, "{prims:#?}");
        assert!(!stub(prims), "{prims:#?}");
        assert!(prims.iter().any(|p| matches!(&p.prim,
            DrawPrim::Expand { key, open, .. } if key == "a.next" && *open)));
    }

    #[test]
    // r[verify program.picture.value-box]
    fn enums_draw_as_their_variants() {
        let src = "enum Tree { Leaf, Branch(Tree, int, Tree) }\n\
                   enum Shape { Circle(float), Labeled { text: str }, Empty }\n\
                   let t = Tree::Branch(Tree::Leaf, 3, Tree::Branch(Tree::Leaf, 5, Tree::Leaf));\n\
                   let xs = [Shape::Empty, Shape::Circle(2.0), Shape::Labeled { text = \"sq\" }];\n\
                   let d = Shape::Empty;\n";
        // open the outer Branch's third field to see the nested one
        let open: std::collections::HashSet<String> = ["t.2".to_string()].into_iter().collect();
        let out = live_page(src, true, Some(&open)).unwrap_or_else(|e| panic!("{e:?}"));
        let texts = |name: &str| -> Vec<String> {
            let (_, prims) = out.env_draws.iter().find(|(n, _)| n == name).expect(name);
            prims
                .iter()
                .filter_map(|p| match &p.prim {
                    DrawPrim::Text { text, .. } => Some(text.clone()),
                    _ => None,
                })
                .collect()
        };
        let t = texts("t");
        // two Branch boxes, the three leaves are tags in their slots, no `0`/`1`/`2` labels
        assert_eq!(t.iter().filter(|s| *s == "Branch").count(), 2, "{t:?}");
        assert_eq!(t.iter().filter(|s| *s == "Leaf").count(), 3, "{t:?}");
        assert!(!t.iter().any(|s| s == "0" || s == "Tree::Branch"), "{t:?}");
        // a list of plain values: each variant reads inline in its cell
        let xs = texts("xs");
        for v in ["Empty", "Circle(2.0)", "Labeled { text: \"sq\" }"] {
            assert!(xs.iter().any(|s| s == v), "{v} missing: {xs:?}");
        }
        assert!(out.env_draw_auto.contains(&"t".to_string()));
        assert!(!out.env_draw_auto.contains(&"d".to_string()));
    }

    #[test]
    fn hover_draws_a_reference_list() {
        let src = "struct Node { val: int, next: Node?, prev: Node? }\n\
                   let a = Node { val = 1, next = null, prev = null };\n\
                   let b = Node { val = 2, next = null, prev = a };\n\
                   a.next = b;\n";
        let mut s = Session::compile(src).unwrap();
        while !s.step().unwrap() {}
        let (_, prims) = s.resolve_for_host("a").expect("a resolves");
        let arrows = prims
            .iter()
            .filter(|p| matches!(&p.prim, DrawPrim::Path { closed: true, .. }))
            .count();
        // root label -> a; `a.next` collapses to a ▸ stub (b is unplaced)
        assert_eq!(arrows, 1, "{prims:#?}");
        let boxes = prims
            .iter()
            .filter(|p| matches!(&p.prim, DrawPrim::Text { text, .. } if text == "Node"))
            .count();
        assert_eq!(boxes, 1);
        assert!(prims.iter().any(|p| matches!(&p.prim,
            DrawPrim::Expand { key, open, .. } if key == "a.next" && !open)));
    }

    /// `DIAG_SVG=dir cargo test dump_diagrams -- --ignored` writes the demo shapes as SVGs.
    #[test]
    #[ignore]
    fn dump_diagrams() {
        let dir = std::env::var("DIAG_SVG").unwrap_or_else(|_| "/tmp".into());
        let cases = [
            ("idx", "struct Node { val: int, next: index? }\n\
                     let nodes = [Node { val = 3, next = 2 }, Node { val = 9, next = null }, Node { val = 5, next = 1 }];\n", "nodes"),
            ("idx_list", "struct Node { val: int, next: index? }\n\
                     struct List { nodes: [Node], head: index? }\n\
                     let l = List { nodes = [Node { val = 3, next = 2 }, Node { val = 9, next = null }, Node { val = 5, next = 1 }], head = 0 };\n", "l"),
            ("dll", "struct Node { val: int, next: Node?, prev: Node? }\n\
                     let a = Node { val = 1, next = null, prev = null };\n\
                     let b = Node { val = 2, next = null, prev = a };\n\
                     let c = Node { val = 3, next = null, prev = b };\n\
                     a.next = b;\nb.next = c;\n", "a"),
            ("sll_list", "struct Node { val: int, next: Node? }\n\
                     struct List { head: Node?, len: int }\n\
                     let l = List { head = Node { val = 1, next = Node { val = 2, next = Node { val = 3, next = null } } }, len = 3 };\n", "l"),
            ("enum_tree", "enum Tree { Leaf, Branch(Tree, int, Tree) }\n\
                     let t = Tree::Branch(Tree::Branch(Tree::Leaf, 1, Tree::Leaf), 3, Tree::Branch(Tree::Leaf, 5, Tree::Leaf));\n", "t"),
            ("enum_shapes", "enum Shape { Circle(float), Rect(float, float), Labeled { text: str }, Empty }\n\
                     let xs = [Shape::Empty, Shape::Circle(2.0), Shape::Rect(1.0, 2.0), Shape::Labeled { text = \"sq\" }];\n", "xs"),
        ];
        for (file, src, name) in cases {
            let mut s = Session::compile(src).unwrap();
            while !s.step().unwrap() {}
            let (_, prims) = s.resolve_for_host(name).unwrap();
            std::fs::write(
                format!("{dir}/diag_{file}.svg"),
                autodiagram::to_svg(&prims),
            )
            .unwrap();
        }
    }

    #[test]
    fn resolve_for_host_restores_after_a_faulting_draw() {
        let src = "struct W { x: float }\n\
                   impl W { fn draw(self) -> int { let i = 0; while true { i = i + 1; } i } }\n\
                   let w = W { x = 1.0 };\n\
                   let y = 7;\n";
        let mut s = Session::compile(src).unwrap();
        // Stop with `w` bound but the program still running.
        let r = s.run_to_lines(&[4], 100_000).unwrap();
        assert_eq!(r.hit, Some(4));
        // The probe runs the hostile draw under INSPECT_OP_BUDGET, it
        // faults, the leaked injected frame is detected, and the thread
        // is restored to the snapshot.
        let _ = s.resolve_for_host("w");
        while !s.step().unwrap() {}
        assert_eq!(s.resolve_for_host("y").unwrap().0, "7");
    }

    /// `use "img";` splices the seeded img page, `enum Img` plus the
    /// `Draw` pact the inspector's hover-draw calls. Compiling a page
    /// against the real file proves the pact impl (`impl Draw for W`,
    /// not an inherent `impl`) lands in the method table
    /// `resolve_for_scene` reads.
    #[test]
    fn img_page_supplies_the_draw_pact() {
        let own = r##"use "img";
struct W { x: float }
impl Draw for W {
    fn draw(self) -> [Img] {
        [Img::Rect { x = self.x, y = 0.0, w = 10.0, h = 10.0,
                     fill = "#fff", stroke = "", stroke_w = 0.0 }]
    }
}
let w = W { x = 5.0 };
"##;
        let src = splice_includes(own, crate::shipped::resolver()).unwrap();
        let mut s = Session::compile(&src).unwrap();
        while !s.step().unwrap() {}
        let (inspect, prims) = s.resolve_for_host("w").expect("w should resolve");
        assert!(
            matches!(&prims.first().map(|p| &p.prim), Some(DrawPrim::Rect { x, .. }) if *x == 5.0),
            "draw() scene produced no rect: {inspect}"
        );
    }

    #[test]
    fn game_source_steps_and_feeds_input() {
        let src = r##"use game;
let mx = 0.0px;
while !game::quitting() {
    let inp = game::input();
    let (wx, _wy) = game::to_world(inp.mouse_x, inp.mouse_y);
    mx = wx;
    game::rect(mx, 10.0px, 20.0px, 30.0px, "#ff0000", "", 0.0px);
    game::yield_frame();
}
"##;
        let mut s = Session::compile(src).unwrap();
        s.feed_input(
            game::Input {
                mouse_x: 7.5,
                ..game::Input::default()
            },
            Vec::new(),
        );
        // One frame: stops at yield_frame with the rect buffered.
        assert!(!s.step_frame().unwrap());
        assert!(s.game_yielded());
        let prims = s.take_prims();
        assert!(
            matches!(&prims[..], [DrawPrim::Rect { x, .. }] if *x == 7.5),
            "{prims:?}"
        );
        // The loop never ends, run_to_lines bounds out with hit: None.
        let r = s.run_to_lines(&[999], 10_000).unwrap();
        assert_eq!(r.hit, None);
        assert!(!r.finished);
        assert_eq!(r.ops, 10_000);
        // request_quit lets the loop exit.
        s.request_quit();
        let r = s.run_to_lines(&[], 1_000_000).unwrap();
        assert!(r.finished, "{r:?}");
    }

    #[test]
    fn dataflow_of_square_is_straight_line() {
        let overlay = dataflow_overlay(SQUARE, "square").unwrap();
        assert!(overlay.contains("square"), "{overlay}");
        assert!(overlay.contains("[in]"), "{overlay}");
        assert!(overlay.contains("->"), "{overlay}");
        let counts = dataflow_counts_overlay(SQUARE, "square").unwrap();
        assert!(counts.contains("nodes     "), "{counts}");
        assert!(counts.contains("wires     "), "{counts}");
    }

    #[test]
    fn dataflow_unknown_name_is_an_error() {
        let err = dataflow_overlay(SQUARE, "nope").unwrap_err();
        assert!(err.contains("nope") || err.contains("function"), "{err}");
    }

    #[test]
    fn dataflow_refuses_real_control_flow() {
        let src = "fn abs(n: int) -> int { if n < 0 { -n } else { n } }\n";
        let err = dataflow_overlay(src, "abs").unwrap_err();
        assert!(
            err.contains("branch") || err.contains("loop") || err.contains("control"),
            "{err}"
        );
    }

    const LIVE_RECT: &str = r##"
struct Rect { x: float, y: float, w: float, h: float, fill: str }

fn live() -> Rect {
    Rect { x = 10.0, y = 20.0, w = 30.0, h = 40.0, fill = "#ff0000" }
}
"##;

    #[test]
    fn live_run_reports_prints_at_their_call_site() {
        let src = r##"
fn show_answer() -> int {
    print("the answer");
    print([1, 2, 3]);
    42
}
"##;
        let (scenes, prints) = live_draws_full(src).unwrap();
        assert_eq!(scenes.len(), 1);
        assert_eq!(prints.len(), 2, "{prints:?}");
        // `display` form: strings quoted, structure shown.
        assert_eq!(prints[0].text, "\"the answer\"");
        assert_eq!(prints[1].text, "[1, 2, 3]");
        // Both attribute to the `print(...)` call spans on their lines.
        let lines: Vec<&str> = src.lines().collect();
        assert_eq!(
            lines[prints[0].line - 1].trim_start(),
            "print(\"the answer\");"
        );
        assert_eq!(lines[prints[1].line - 1].trim_start(), "print([1, 2, 3]);");
        assert!(
            lines[prints[0].line - 1][prints[0].col - 1..].starts_with("print"),
            "col {} of {:?}",
            prints[0].col,
            lines[prints[0].line - 1]
        );
    }

    #[test]
    fn live_run_prints_quantities_with_their_unit() {
        let (scenes, prints) =
            live_draws_full("let d = 9ft / 24px;\nprint(d);\nprint(25kW);\nprint(42);").unwrap();
        assert!(scenes.is_empty());
        assert_eq!(prints.len(), 3, "{prints:?}");
        // base-unit value + the compound unit the dims pass proved
        // a plain number stays bare
        assert_eq!(prints[2].text, "42");
    }
    #[test]
    fn live_run_evaluates_toplevel_statements() {
        // Loose statements act like REPL lines, no play press needed.
        let (scenes, prints) = live_draws_full("print(42);\nfn show_a() -> int { 7 }\n").unwrap();
        assert_eq!(scenes.len(), 1);
        assert_eq!(prints.len(), 1, "{prints:?}");
        assert_eq!(prints[0].text, "42");
        assert_eq!(prints[0].col, 1);
        assert!(!prints[0].warn);
    }

    #[test]
    fn live_run_marks_a_toplevel_fault_at_its_line() {
        let src = "let x = 1;\npanic(\"boom\");\n";
        let (scenes, prints) = live_draws_full(src).unwrap();
        assert!(scenes.is_empty());
        assert_eq!(prints.len(), 1, "{prints:?}");
        let fault = &prints[0];
        assert!(fault.warn, "{fault:?}");
        assert_eq!(fault.line, 2);
        assert_eq!(fault.text, "panic: boom");
    }

    #[test]
    fn live_env_snapshot_still_follows_toplevel_run() {
        // The sentinel is the expected fault, bindings still snapshot.
        let env = live_page("let apples = 4;\nlet ripe = apples + 1;\n", true, None)
            .unwrap()
            .env;
        let names: Vec<&str> = env.iter().map(|(n, _)| n.as_str()).collect();
        assert!(names.contains(&"apples"), "{names:?}");
        assert!(names.contains(&"ripe"), "{names:?}");
    }

    #[test]
    fn live_fn_returns_its_tree_as_prims() {
        let scenes = live_draws(LIVE_RECT).unwrap();
        assert_eq!(scenes.len(), 1);
        assert_eq!(scenes[0].name, "live");
        assert!(scenes[0].error.is_none());
        assert_eq!(
            scenes[0].prims,
            vec![LivePrim {
                prim: DrawPrim::Rect {
                    x: 10.0,
                    y: 20.0,
                    w: 30.0,
                    h: 40.0,
                    fill: Some([255, 0, 0, 255]),
                    stroke: None,
                    hatch: None,
                },
                node: "Rect {x: 10.0, y: 20.0, w: 30.0, h: 40.0, fill: \"#ff0000\"}".into(),
            }]
        );
    }

    #[test]
    fn live_text_carries_font_metadata_to_the_wire() {
        let src = r##"
struct Shape {
    kind: str, x: float, y: float, text: str, size: float, fill: str,
    align: str, weight: int, family: str, stretch: float,
}
struct Pic { w: float, h: float, children: [Shape] }
fn live() -> Pic {
    Pic { w = 100.0, h = 100.0, children = [Shape {
        kind = "text", x = 10.0, y = 20.0, text = "speed", size = 18.0,
        fill = "#fff", align = "center", weight = 650,
        family = "Inter, sans-serif", stretch = 82.0,
    }] }
}
"##;
        let scenes = live_draws(src).unwrap();
        assert_eq!(scenes[0].prims.len(), 1, "{:?}", scenes[0].prims);
        let prim = &scenes[0].prims[0].prim;
        assert!(
            matches!(
                prim,
                DrawPrim::Text {
                    weight: Some(650.0),
                    family: Some(f),
                    stretch: Some(82.0),
                    ..
                } if f == "Inter, sans-serif"
            ),
            "{prim:?}"
        );
        let wire = crate::game::prim_json(prim);
        assert_eq!(wire["weight"], 650.0);
        assert_eq!(wire["family"], "Inter, sans-serif");
        assert_eq!(wire["stretch"], 82.0);

        let plain = src
            .replace("weight = 650", "weight = 400")
            .replace("family = \"Inter, sans-serif\"", "family = \"\"")
            .replace("stretch = 82.0", "stretch = 100.0");
        let scenes = live_draws(&plain).unwrap();
        let prim = &scenes[0].prims[0].prim;
        assert!(
            matches!(
                prim,
                DrawPrim::Text { weight: None, family: None, stretch: None, .. }
            ),
            "{prim:?}"
        );
        let wire = crate::game::prim_json(prim);
        assert!(wire.get("weight").is_none(), "{wire}");
        assert!(wire.get("family").is_none(), "{wire}");
        assert!(wire.get("stretch").is_none(), "{wire}");
    }

    /// First-class hatch metadata survives the typed `Img` vocabulary,
    /// the scene walk, and the JSON wire form. Flat fields are the typed
    /// spelling; the wire groups them as one semantic object.
    // r[verify page.scene.hatch.wire]
    #[test]
    fn live_hatch_metadata_reaches_prim_and_wire() {
        let src = r##"
fn live() -> [Img] {
    [Img::Rect { x = 4.0px, y = 6.0px, w = 40.0px, h = 20.0px,
        fill = "#f0e0c0", stroke = "#203040", stroke_w = 2.0px,
        hatch = "horizontal", hatch_spacing = 7.0px, hatch_width = 1.5px,
        hatch_dash = 3.0px, hatch_gap = 2.0px }]
}
"##;
        let scenes = live_draws(src).unwrap();
        assert_eq!(scenes[0].prims.len(), 1, "{:?}", scenes[0].prims);
        let prim = &scenes[0].prims[0].prim;
        assert!(
            matches!(
                prim,
                DrawPrim::Rect {
                    hatch: Some(HatchFill {
                        angle,
                        spacing,
                        width,
                        dash: Some((3.0, 2.0)),
                        cross: false,
                        ..
                    }),
                    ..
                } if angle.abs() < 1e-9 && (*spacing - 7.0).abs() < 1e-9 && (*width - 1.5).abs() < 1e-9
            ),
            "{prim:?}"
        );
        let wire = crate::game::prim_json(prim);
        assert_eq!(wire["hatch"]["angle"], 0.0);
        assert_eq!(wire["hatch"]["spacing"], 7.0);
        assert_eq!(wire["hatch"]["width"], 1.5);
        assert_eq!(wire["hatch"]["dash"], serde_json::json!([3.0, 2.0]));

        let plain = src.replace("hatch = \"horizontal\", ", "");
        let scenes = live_draws(&plain).unwrap();
        let prim = &scenes[0].prims[0].prim;
        assert!(matches!(prim, DrawPrim::Rect { hatch: None, .. }), "{prim:?}");
        let wire = crate::game::prim_json(prim);
        assert!(wire.get("hatch").is_none(), "{wire}");
    }

    /// Hosts without a clipped-pattern primitive receive ordinary vector
    /// lines clipped to the shape. This is the print/native expansion, not
    /// a bitmap approximation.
    // r[verify page.scene.hatch.expand]
    #[test]
    fn hatch_expands_to_clipped_vector_lines() {
        let rect = DrawPrim::Rect {
            x: 0.0,
            y: 0.0,
            w: 20.0,
            h: 20.0,
            fill: Some([240, 230, 210, 255]),
            stroke: Some(([20, 30, 40, 255], 2.0)),
            hatch: Some(HatchFill {
                angle: 0.0,
                spacing: 5.0,
                width: 1.5,
                color: None,
                dash: Some((3.0, 2.0)),
                cross: false,
            }),
        };
        let expanded = expand_hatch_prim(&rect);
        assert_eq!(expanded.len(), 6, "{expanded:?}");
        assert!(matches!(expanded[0], DrawPrim::Rect { hatch: None, .. }));
        assert!(
            expanded[1..].iter().all(|p| matches!(
                p,
                DrawPrim::Line {
                    x: x0, y, x2, y2,
                    stroke: Some(([20, 30, 40, 255], 1.5)),
                    dash: Some((3.0, 2.0)),
                    ..
                } if (*x0).abs() < 1e-6 && (*x2 - 20.0).abs() < 1e-6 && (y - y2).abs() < 1e-6
            )),
            "{expanded:?}"
        );
    }

    /// `Img::Lowink` is the central transform: solid fills become a
    /// wireframe and deterministic hatch, while type and open strokes pass
    /// through. The fill colour survives as the outline/texture colour.
    // r[verify page.scene.lowink]
    #[test]
    fn lowink_transforms_fills_without_hand_enumerated_lines() {
        let src = r##"
fn live() -> [Img] {
    [Img::Lowink { at = (10.0px, 0.0px), children = [
        Img::Rect { x = 0.0px, y = 0.0px, w = 40.0px, h = 20.0px, fill = "#d94f3d", stroke = "", stroke_w = 0.0px },
        Img::Ellipse { x = 0.0px, y = 30.0px, w = 40.0px, h = 20.0px, fill = "#3178c6", stroke = "", stroke_w = 0.0px },
        Img::Text { x = 0.0px, y = 70.0px, text = "kept", size = 12.0px, fill = "#203040" },
    ] }]
}
"##;
        let scenes = live_draws(src).unwrap();
        let prims = &scenes[0].prims;
        assert_eq!(prims.len(), 3, "{prims:?}");
        for (i, col) in [(0usize, [217, 79, 61, 255]), (1, [49, 120, 198, 255])] {
            match &prims[i].prim {
                DrawPrim::Rect { fill, stroke, hatch: Some(h), .. } | DrawPrim::Ellipse { fill, stroke, hatch: Some(h), .. } => {
                    assert_eq!(*fill, None, "{:?}", prims[i].prim);
                    assert_eq!(stroke.as_ref().map(|(c, _)| *c), Some(col), "{:?}", prims[i].prim);
                    assert_eq!(h.color, Some(col), "{:?}", prims[i].prim);
                    assert!(h.spacing > 0.0 && h.width > 0.0, "{:?}", prims[i].prim);
                }
                p => panic!("lowink shape missing hatch: {p:?}"),
            }
        }
        assert!(
            matches!(&prims[2].prim, DrawPrim::Text { fill: Some([32, 48, 64, 255]), .. }),
            "{:?}",
            prims[2].prim
        );
    }

    #[test]
    fn live_enum_variants_mix_kinds() {
        let src = r##"
enum Img {
    Rect { x: float, y: float, w: float, h: float, fill: str },
    Label { x: float, y: float, text: str, size: float },
    Mark { x: float, y: float },
}

fn live() -> [Img] {
    [
        Img::Rect { x = 0.0, y = 0.0, w = 10.0, h = 10.0, fill = "#fff" },
        Img::Label { x = 1.0, y = 2.0, text = "hi", size = 12.0 },
        Img::Mark { x = 5.0, y = 6.0 },
    ]
}
"##;
        let scenes = live_draws(src).unwrap();
        assert_eq!(scenes.len(), 1, "{:?}", scenes);
        let prims = &scenes[0].prims;
        // `Label` isn't a kind, but a `text` payload on an unrecognized
        // variant forwards to the host as `Opaque`, so it can render its
        // own kind (`uchart` ships chart JSON this way). `Mark`, with no
        // text, still draws nothing.
        assert_eq!(prims.len(), 2, "{prims:?}");
        assert!(matches!(prims[0].prim, DrawPrim::Rect { .. }), "{prims:?}");
        assert!(
            matches!(&prims[1].prim, DrawPrim::Opaque { kind, text } if kind == "label" && text == "hi"),
            "{prims:?}"
        );
        // The recognized `Text` kind draws the second variant.
        let src = src.replace("Label", "Text");
        let scenes = live_draws(&src).unwrap();
        assert_eq!(scenes[0].prims.len(), 2, "{:?}", scenes[0].prims);
        assert!(matches!(
            &scenes[0].prims[1].prim,
            DrawPrim::Text { text, .. } if text == "hi"
        ));
        // Each prim names the variant node that produced it.
        assert!(
            scenes[0].prims[1].node.starts_with("Text {"),
            "{:?}",
            scenes[0].prims[1]
        );
    }

    #[test]
    fn img_arrange_forwards_the_ledger_and_marks_draw_cost() {
        let src = r##"
use "img";

struct Ledger { n: int }
const ARRANGEMENT = "{\"v\":1,\"forms\":[{\"id\":\"full\",\"view\":[0,0,20,10]}]}"
fn arrangement() -> Img { Img::Arrange { text = ARRANGEMENT } }
impl Draw for Ledger {
    fn draw(self) -> [Img] {
        [arrangement(), Img::View { x = 0.0px, y = 0.0px, w = 20.0px, h = 10.0px, children = [
            Img::Rect { x = 0.0px, y = 0.0px, w = 20.0px, h = 10.0px, fill = "#fff", stroke = "", stroke_w = 0.0px },
        ] }]
    }
}
let ledger = Ledger { n = 0 }
"##;
        let out = live_draws_diag(src, true, None).unwrap();
        let prims = &out.env_draws.iter().find(|(n, _)| n == "ledger").expect("ledger picture").1;
        assert!(
            matches!(&prims[0].prim, DrawPrim::Opaque { kind, text } if kind == "arrange" && text == "{\"v\":1,\"forms\":[{\"id\":\"full\",\"view\":[0,0,20,10]}]}"),
            "{prims:?}"
        );
        assert!(matches!(prims[1].prim, DrawPrim::View { .. }), "{prims:?}");
        assert!(
            out.env_draw_costs.iter().any(|(n, ms)| n == "ledger" && *ms >= 0.0),
            "draw costs missing: {:?}",
            out.env_draw_costs
        );
    }

    #[test]
    fn live_path_walks_point_arrays() {
        let src = r##"
struct Poly { kind: str, points: [[float]], closed: bool, stroke: str }

fn live() -> Poly {
    Poly {
        kind = "path",
        points = [[0.0, 0.0], [40.0, 0.0], [40.0, 30.0]],
        closed = true,
        stroke = "#0f0",
    }
}
"##;
        let scenes = live_draws(src).unwrap();
        assert_eq!(scenes[0].prims.len(), 1, "{:?}", scenes[0].prims);
        assert_eq!(
            scenes[0].prims[0].prim,
            DrawPrim::Path {
                points: vec![(0.0, 0.0), (40.0, 0.0), (40.0, 30.0)],
                closed: true,
                fill: None,
                stroke: Some(([0, 255, 0, 255], 1.0)),
                dash: None,
                hatch: None,
            }
        );
        // An empty point list draws nothing.
        let src = src.replace("[[0.0, 0.0], [40.0, 0.0], [40.0, 30.0]]", "[]");
        let scenes = live_draws(&src).unwrap();
        assert!(scenes[0].prims.is_empty(), "{:?}", scenes[0].prims);
    }

    #[test]
    fn live_prose_walks_markup() {
        let src = r##"
struct Prose { kind: str, x: float, y: float, w: float, text: str }

fn live() -> Prose {
    Prose { kind = "prose", x = 8.0, y = 16.0, w = 240.0,
            text = "= Notes\n\nSome *typeset* prose." }
}
"##;
        let scenes = live_draws(src).unwrap();
        assert_eq!(scenes[0].prims.len(), 1, "{:?}", scenes[0].prims);
        assert_eq!(
            scenes[0].prims[0].prim,
            DrawPrim::Prose {
                x: 8.0,
                y: 16.0,
                w: Some(240.0),
                markup: "= Notes\n\nSome *typeset* prose.".into(),
                alpha: None,
            }
        );
        // Empty markup draws nothing.
        let src = src.replace("= Notes\\n\\nSome *typeset* prose.", "");
        let scenes = live_draws(&src).unwrap();
        assert!(scenes[0].prims.is_empty(), "{:?}", scenes[0].prims);
    }

    #[test]
    fn live_math_wraps_one_equation() {
        let src = r##"
struct Math { kind: str, x: float, y: float, text: str, size: float }

fn live() -> Math {
    Math { kind = "math", x = 8.0, y = 16.0, text = "E = m c^2", size = 12.0 }
}
"##;
        let scenes = live_draws(src).unwrap();
        assert_eq!(scenes[0].prims.len(), 1, "{:?}", scenes[0].prims);
        assert_eq!(
            scenes[0].prims[0].prim,
            DrawPrim::Prose {
                x: 8.0,
                y: 16.0,
                w: None,
                markup: "#text(size: 12pt)[$ E = m c^2 $]".into(),
                alpha: None,
            }
        );
        // `size` 0 follows the page, a bare `$..$` bake.
        let src = src.replace("size = 12.0", "size = 0.0");
        let scenes = live_draws(&src).unwrap();
        assert_eq!(
            scenes[0].prims[0].prim,
            DrawPrim::Prose {
                x: 8.0,
                y: 16.0,
                w: None,
                markup: "$ E = m c^2 $".into(),
                alpha: None,
            }
        );
    }

    #[test]
    fn live_at_translates_children() {
        let src = r##"
struct Group { at: [float], children: [Row] }
struct Row { kind: str, x: float, y: float, x2: float, y2: float, stroke: str }

fn live() -> Group {
    Group {
        at = [100.0, 200.0],
        children = [
            Row { kind = "line", x = 0.0, y = 0.0, x2 = 10.0, y2 = 0.0, stroke = "#fff" },
        ],
    }
}
"##;
        let scenes = live_draws(src).unwrap();
        assert_eq!(scenes[0].prims.len(), 1, "{:?}", scenes[0].prims);
        assert_eq!(
            scenes[0].prims[0].prim,
            DrawPrim::Line {
                x: 100.0,
                y: 200.0,
                x2: 110.0,
                y2: 200.0,
                stroke: Some(([255, 255, 255, 255], 1.0)),
                dash: None,
                head: 0.0,
            }
        );
        // The prim's provenance is the `Row` node, not the `Group`.
        assert!(
            scenes[0].prims[0].node.starts_with("Row {"),
            "{:?}",
            scenes[0].prims[0]
        );
    }

    /// `arrow` is a line with a head, `dashed` a path with a dash
    /// pattern (a missing `gap` repeats the dash) -- and a plain `line`
    /// may carry the same optional fields.
    #[test]
    fn live_arrow_and_dashed_walk() {
        let src = r##"
struct Arrow { kind: str, x: float, y: float, x2: float, y2: float, stroke: str, head: float }
struct Dashed { kind: str, points: [[float]], closed: bool, stroke: str, stroke_w: float, dash: float, gap: float }
struct Line { kind: str, x: float, y: float, x2: float, y2: float, stroke: str, dash: float }

fn live_a() -> Arrow {
    Arrow { kind = "arrow", x = 0.0, y = 0.0, x2 = 10.0, y2 = 0.0, stroke = "#fff", head = 4.0 }
}
fn live_d() -> Dashed {
    Dashed { kind = "dashed", points = [[0.0, 0.0], [5.0, 5.0]], closed = false,
             stroke = "#f00", stroke_w = 2.0, dash = 3.0, gap = 0.0 }
}
fn live_l() -> Line {
    Line { kind = "line", x = 0.0, y = 0.0, x2 = 1.0, y2 = 1.0, stroke = "#fff", dash = 2.0 }
}
"##;
        let scenes = live_draws(src).unwrap();
        let by = |n: &str| {
            scenes.iter().find(|s| s.name == n).unwrap().prims[0]
                .prim
                .clone()
        };
        assert_eq!(
            by("live_a"),
            DrawPrim::Line {
                x: 0.0,
                y: 0.0,
                x2: 10.0,
                y2: 0.0,
                stroke: Some(([255, 255, 255, 255], 1.0)),
                dash: None,
                head: 4.0,
            }
        );
        assert_eq!(
            by("live_d"),
            DrawPrim::Path {
                points: vec![(0.0, 0.0), (5.0, 5.0)],
                closed: false,
                fill: None,
                stroke: Some(([255, 0, 0, 255], 2.0)),
                dash: Some((3.0, 3.0)),
                hatch: None,
            }
        );
        assert!(
            matches!(by("live_l"), DrawPrim::Line { dash: Some((2.0, 2.0)), head, .. } if head == 0.0)
        );
        // and the wire shape carries them
        let j = crate::game::prim_json(&by("live_a"));
        assert_eq!(j["head"], 4.0);
        assert!(j.get("dash").is_none());
        let j = crate::game::prim_json(&by("live_d"));
        assert_eq!(j["dash"], serde_json::json!([3.0, 3.0]));
    }

    // r[verify app.meaning.sign.table]
    #[test]
    fn a_removed_row_takes_the_sign_color() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let t = TableView {
            cols: s(&["item", "w"]),
            rows: vec![s(&["apple", "1"]), s(&["bread", "-1"]), s(&["fig", "-0.5"])],
            dropped: 0,
        };
        let m = df_markup(&t);
        assert!(m.contains("#let mpneg(s)"), "{m}");
        assert!(m.contains("rgb(\"#c4162a\")") && m.contains("rgb(\"#ff7b7b\")"), "{m}");
        assert!(m.contains("\"apple\", \"1\", mpneg(\"bread\"), mpneg(strong(\"-1\"))"), "{m}");
        assert!(m.contains("mpneg(\"fig\"), mpneg(strong(\"-0.5\"))"), "{m}");
        // the markup typesets, on a light ink and a dark one
        let mut ts = literate_typeset::Typesetter::new();
        for ink in ["#1b1b1b", "#e4e4e4"] {
            assert!(matches!(ts.render(&m, 300.0, 1.0, ink), Ok(Some(_))), "{ink}");
        }
        // no weights, or none negative: the markup is as before
        let plain = TableView { cols: s(&["item", "n"]), rows: vec![s(&["bread", "-1"])], dropped: 0 };
        assert!(!df_markup(&plain).contains("mpneg"));
    }

    #[test]
    fn show_dataframe_typesets_a_table() {
        let src = r##"
use std::polars::*;

fn show_bills() -> DataFrame! {
    std::polars::from_csv("month,kwh\njan,410\nfeb,390")
}
"##;
        let scenes = live_draws(src).unwrap();
        let scene = scenes.iter().find(|s| s.name == "show_bills").unwrap();
        assert!(scene.error.is_none(), "{scene:?}");
        match &scene.prims[0].prim {
            DrawPrim::Table {
                markup,
                cols,
                rows,
                dropped,
                ..
            } => {
                assert!(markup.contains("#table"), "{markup}");
                for want in ["month", "kwh", "jan", "410"] {
                    assert!(markup.contains(want), "{markup}");
                }
                // the same table as data, for hosts that draw real tables
                assert_eq!(cols, &["month", "kwh"]);
                assert_eq!(rows, &[["jan", "410"], ["feb", "390"]]);
                assert_eq!(*dropped, 0);
            }
            other => panic!("expected a table, got {other:?}"),
        }
    }

    #[test]
    fn live_runtime_error_is_per_scene() {
        let src = "fn live_a() -> int { 1 mod 0 }\nfn live_b() -> int { 1 }\n";
        let scenes = live_draws(src).unwrap();
        assert_eq!(scenes.len(), 2);
        assert!(scenes[0].error.is_some(), "{:?}", scenes[0]);
        assert!(scenes[1].error.is_none());
    }

    #[test]
    fn raised_scene_is_an_error_not_an_image() {
        // A bare `raise` returns Val::Raised as the fn's *value*, it
        // must land on the scene's error, not walk into a phantom prim.
        let src = "fn show_oops() -> int! { raise \"nope\" }\n";
        let scenes = live_draws(src).unwrap();
        assert_eq!(scenes.len(), 1);
        assert_eq!(scenes[0].error.as_deref(), Some("nope"), "{:?}", scenes[0]);
        assert!(scenes[0].prims.is_empty());
    }

    #[test]
    fn faulting_scene_doesnt_corrupt_the_next() {
        // A hard fault (unwrapped raise) leaves the VM thread dirty;
        // the next scene's call must still see its own return value.
        let src = "fn boom() -> int! { raise \"boom\" }\nfn show_a() -> int { boom()! }\nfn show_b() -> int! { raise \"nope\" }\nfn show_c() -> int { 7 }\n";
        let scenes = live_draws(src).unwrap();
        assert_eq!(scenes.len(), 3);
        assert!(scenes[0].error.is_some(), "{:?}", scenes[0]);
        assert_eq!(scenes[1].error.as_deref(), Some("nope"), "{:?}", scenes[1]);
        assert!(scenes[1].prims.is_empty());
        assert!(scenes[2].error.is_none(), "{:?}", scenes[2]);
    }

    #[test]
    fn non_live_fns_are_never_called() {
        // `helper` would raise if invoked, the name filter must skip it.
        let src = "fn helper() -> int { 1 mod 0 }\nfn live() -> int { 0 }\n";
        let scenes = live_draws(src).unwrap();
        assert_eq!(scenes.len(), 1);
        assert_eq!(scenes[0].name, "live");
        assert!(scenes[0].error.is_none());
    }

    /// The generated reference must carry real param names and doc text, and
    /// never leak the internal `?mimas<…>` slot markers.
    #[test]
    fn api_reference_is_agent_readable() {
        let out = api_reference();
        assert!(out.contains("fn dbg(val: T) -> T"), "dbg sig missing");
        assert!(out.contains("== std::"), "module groups missing");
        assert!(out.contains("== prelude =="), "prelude header missing");
        assert!(!out.contains("?mimas<"), "internal ty marker leaked");
    }

    /// Every `adv-*` story page compiles its `use "page";` includes
    /// (resolved from `web/story`) and its `live_scene` draws, the
    /// host's scene path, run headless.
    #[test]
    fn story_scenes_render() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
        let dir = root.join("story");
        let mut saw = 0;
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("lina") {
                continue;
            }
            let name = path.file_stem().unwrap().to_string_lossy().to_string();
            if name == "adv-theme" || name == "adv-kit" {
                // theme: `use game`, seeded-games covers it; kit: library.
                continue;
            }
            let src = std::fs::read_to_string(&path).unwrap();
            // `use "img";` (via adv-kit) lives in games/, resolve against
            // every seeded dir, like the host's global page list.
            let src = splice_includes(&src, crate::shipped::resolver()).unwrap_or_else(|missing| {
                panic!("{}: missing includes {missing:?}", path.display())
            });
            let scenes =
                live_draws(&src).unwrap_or_else(|e| panic!("{}: compile: {e}", path.display()));
            assert!(
                scenes.iter().any(|s| s.name == "live_scene"),
                "{}: no live_scene",
                path.display()
            );
            for s in &scenes {
                assert!(
                    s.error.is_none(),
                    "{}: {}: {}",
                    path.display(),
                    s.name,
                    s.error.as_deref().unwrap()
                );
                assert!(
                    !s.prims.is_empty(),
                    "{}: {} drew nothing",
                    path.display(),
                    s.name
                );
            }
            saw += 1;
        }
        assert!(saw >= 10, "expected the story pages, saw {saw}");
    }

    /// Every `man-*` page compiles with its `use "page";` includes
    /// resolved from `web/lessons`, the man-kit scenes are `use game`
    /// loops, so this checks parse + name resolution, not rendering.
    #[test]
    fn man_scenes_compile() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/lessons");
        for name in [
            "man-square",
            "man-transform",
            "man-plot",
            "man-orbit",
            "man-why",
        ] {
            let path = dir.join(format!("{name}.lina"));
            let src = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
            let src = splice_includes(&src, crate::shipped::resolver())
                .unwrap_or_else(|missing| panic!("{name}: missing includes {missing:?}"));
            let report = run_source(&src);
            assert!(
                report.compile_error.is_none(),
                "{name}: {}",
                report.compile_error.as_deref().unwrap()
            );
        }
    }

    #[test]
    fn default_page_has_live_scenes() {
        let page = literate_page::Page::new().unwrap();
        let scenes = live_draws(&page.source().unwrap()).unwrap();
        assert_eq!(scenes.len(), 2, "{scenes:?}");
        assert!(scenes.iter().all(|s| s.error.is_none()), "{scenes:?}");
        assert!(
            scenes
                .iter()
                .flat_map(|s| &s.prims)
                .any(|lp| matches!(lp.prim, DrawPrim::Prose { .. })),
            "the demo page should show a typeset block"
        );
    }

    #[test]
    fn source_from_path_reads_mim_and_page() {
        let dir = std::env::temp_dir().join(format!(
            "lit-src-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mim = dir.join("x.lina");
        std::fs::write(&mim, SQUARE).unwrap();
        assert_eq!(source_from_path(&mim).unwrap(), SQUARE);
        let mut page = literate_page::Page::new().unwrap();
        page.replace_source(SQUARE).unwrap();
        let loro_file = dir.join("p.loro");
        std::fs::write(&loro_file, page.save()).unwrap();
        assert!(source_from_path(&loro_file).unwrap().contains("fn square"));
        let bare = dir.join("bare");
        std::fs::copy(&loro_file, &bare).unwrap();
        assert!(source_from_path(&bare).unwrap().contains("fn square"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn template_inspect_json_and_text_preserve_holes() {
        let tpl = Inspect::Instance {
            type_name: "Template".into(),
            variant: None,
            fields: vec![
                (
                    "strings".into(),
                    Inspect::Array(vec![
                        Inspect::Str("unknown flag '".into()),
                        Inspect::Str("' (count: ".into()),
                        Inspect::Str(")".into()),
                    ]),
                ),
                (
                    "holes".into(),
                    Inspect::Array(vec![
                        Inspect::Instance {
                            type_name: "Hole".into(),
                            variant: None,
                            fields: vec![
                                ("expr".into(), Inspect::Str("tok".into())),
                                ("value".into(), Inspect::Str("--bogus".into())),
                            ],
                        },
                        Inspect::Instance {
                            type_name: "Hole".into(),
                            variant: None,
                            fields: vec![
                                ("expr".into(), Inspect::Str("n".into())),
                                ("value".into(), Inspect::Int(3)),
                            ],
                        },
                    ]),
                ),
            ],
        };
        let j = inspect_json(&tpl);
        assert_eq!(j["$template"]["strings"][0], "unknown flag '");
        assert_eq!(j["$template"]["holes"][0]["expr"], "tok");
        assert_eq!(j["$template"]["holes"][1]["value"], 3);
        assert_eq!(fmt_inspect_at(&tpl, 0), "unknown flag '--bogus' (count: 3)");
        assert_eq!(
            inspect_inline(&tpl),
            "t\"unknown flag '--bogus' (count: 3)\""
        );
        let raised = Inspect::Raised(Box::new(tpl));
        assert_eq!(raised_note(&raised), "unknown flag '--bogus' (count: 3)");
        let rj = inspect_json(&raised);
        assert_eq!(rj["$raised"]["$template"]["holes"][0]["value"], "--bogus");
    }
}
