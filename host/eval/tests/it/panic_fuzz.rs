//! Panic fuzzing (host/TODO.md): mangle every bundled page (delete a token,
//! duplicate a token, or swap an adjacent pair) then assert compile+run
//! returns an error rather than panicking. The pipeline reports everything a
//! user can write as an error; a rust panic here is an ICE (`mimas` cli's
//! `ice.rs`), i.e. a bug in mimas, not in the page.
//!
//! Goes through the same public API the embedder uses. `Vm::compile` with
//! std + `game::install` (mirrors `compile_page`), then `vm.run()` under an op
//! budget so a mangled `loop` ends as `OutOfFuel`, not a hang, and under the
//! eval worker's memory budget, as the app runs it.
//!
//! Deterministic: a seeded xorshift picks (mutation, token) per case, so a
//! found panic replays from `MIMAS_FUZZ_CASES`/seed alone. Tunables:
//!   MIMAS_FUZZ_CASES. Mutations per page (default 30)
//!   MIMAS_FUZZ_SEED. Base seed (default 0x9e3779b97f4a7c15)
//!   MIMAS_FUZZ_ONLY. Substring filter on page names, for replaying one file
//!
//! Panics the corpus currently trips but nobody has fixed yet live in
//! `KNOWN` (location text, not whole message). Anything *new* fails the test
//! with the mangled source printed for minimization.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::Once;

use parse::lex::{Lexer, TokKind};

/// Mutations tried per page, overridable with `MIMAS_FUZZ_CASES`.
const DEFAULT_CASES: usize = 30;
/// Ops a mangled run may burn before `OutOfFuel`. Far below the checks
/// budget; a page that got *more* loopy from mangling is still an error.
const RUN_BUDGET: u64 = 2_000_000;

/// Panic sites the fuzzer already found that stay unfixed. A
/// `location().file():line` substring per site, each with the trigger it was
/// minimized from. Keep this empty: an entry means "known ICE, recorded below,
/// fix pending".
const KNOWN: &[&str] = &[];

thread_local! {
    /// Panic metadata the hook stashes for `attempt` to read back, same
    /// scheme as the cli's `ice.rs`, minus the backtrace rendering.
    static LAST_PANIC: RefCell<Option<(String, String)>> = const { RefCell::new(None) };
    /// Set only inside `attempt`, the hook is process-wide and this binary
    /// runs every other test file's tests too, whose panics must still print.
    static QUIET: Cell<bool> = const { Cell::new(false) };
}

fn install_quiet_hook() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let prev = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            if !QUIET.with(Cell::get) {
                return prev(info);
            }
            let message = info
                .payload()
                .downcast_ref::<&'static str>()
                .map(|s| (*s).to_string())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "<non-string panic payload>".into());
            let location = info
                .location()
                .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                .unwrap_or_else(|| "<unknown>".into());
            LAST_PANIC.with(|c| *c.borrow_mut() = Some((location, message)));
        }));
    });
}

/// Compile+run `src` the way a page's checks do. `Ok(())` covers every
/// non-panic outcome. Compile error, runtime error, budget-out, or a clean
/// run; only a rust panic is interesting here, and it surfaces as `Err`.
fn attempt(src: &str) -> Result<(), (String, String)> {
    LAST_PANIC.with(|c| *c.borrow_mut() = None);
    QUIET.with(|q| q.set(true));
    let ran = panic::catch_unwind(AssertUnwindSafe(|| {
        if let Ok(mut vm) = lina::vm::Vm::compile(src, |api| {
            lina::library::std(api);
            literate_eval::game::install(api);
        }) {
            vm.set_mem_budget(literate_eval::eval_mem_budget());
            vm.set_op_budget(RUN_BUDGET);
            let _ = vm.run();
            // The page's own `check`/`#[tests]` bodies are part of what the
            // embedder runs per page, a mangled one that still compiles can
            // hold the panic just as well as main-line code.
            for name in vm.tests().to_vec() {
                vm.set_op_budget(RUN_BUDGET);
                let _ = vm.call_fn_result(&name);
            }
        }
    }));
    QUIET.with(|q| q.set(false));
    match ran {
        Ok(()) => Ok(()),
        Err(_) => Err(LAST_PANIC
            .with(|c| c.borrow_mut().take())
            .unwrap_or_else(|| ("<unknown>".into(), "<panic without metadata>".into()))),
    }
}

/// splitmix64. Tiny, deterministic across platforms, no dep needed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[derive(Clone, Copy)]
enum Mutation {
    Delete(usize),
    Duplicate(usize),
    Swap(usize),
}

impl Mutation {
    fn describe(self, toks: &[(usize, usize)], src: &str) -> String {
        let text = |i: usize| {
            let (a, b) = toks[i];
            format!("{:?}@{}..{}", &src[a..b], a, b)
        };
        match self {
            Mutation::Delete(i) => format!("delete {}", text(i)),
            Mutation::Duplicate(i) => format!("duplicate {}", text(i)),
            Mutation::Swap(i) => format!("swap {} <-> {}", text(i), text(i + 1)),
        }
    }

    fn apply(self, toks: &[(usize, usize)], src: &str) -> String {
        match self {
            Mutation::Delete(i) => {
                let (a, b) = toks[i];
                format!("{}{}", &src[..a], &src[b..])
            }
            Mutation::Duplicate(i) => {
                let (a, b) = toks[i];
                format!("{} {}{}", &src[..b], &src[a..b], &src[b..])
            }
            Mutation::Swap(i) => {
                let (a, b) = toks[i];
                let (c, d) = toks[i + 1];
                // keep the whitespace between them where it was: `a + b`
                // mangles to `+ a b`. (The first token went missing here
                // before, so every swap was a delete of `src[a..b]`.)
                format!("{}{}{}{}{}", &src[..a], &src[c..d], &src[b..c], &src[a..b], &src[d..])
            }
        }
    }
}

/// Byte ranges of the real tokens. Comments are skipped (mangling them
/// changes nothing the pipeline sees), and so are zero-width spans.
fn token_spans(src: &str) -> Vec<(usize, usize)> {
    Lexer::new(src, 0, "<fuzz>".into())
        .filter(|tok| !tok.kind.is_comment())
        .map(|tok| (tok.location.span().start(), tok.location.span().end()))
        .filter(|(a, b)| a < b)
        .collect()
}

/// `web/src/chapter.ts`'s `parseChapter`: ```lina fences split prose runs.
/// Same extraction `tests/dcic.rs` does. A `.memex` page's code cells concat
/// into one source.
fn lit_cells(src: &str) -> String {
    let mut code = Vec::new();
    let mut buf: Vec<&str> = Vec::new();
    let mut in_code = false;
    for line in src.split('\n') {
        let t = line.trim_end();
        if !in_code && t == "```lina" {
            in_code = true;
            buf.clear();
        } else if in_code && t == "```" {
            in_code = false;
            code.push(buf.join("\n"));
            buf.clear();
        } else if in_code {
            buf.push(line);
        }
    }
    code.join("\n\n")
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_symlink() || path.file_name().unwrap().to_string_lossy().starts_with('.') {
            continue;
        }
        if path.is_dir() && path.ends_with("node_modules") {
            continue;
        }
        if path.is_dir() {
            walk(&path, out);
        } else if path.extension().is_some_and(|e| e == "lina" || e == "memex") {
            out.push(path);
        }
    }
}

/// Read the bundled lessons and games with their includes. Keep executable
/// build scripts, browser drivers and generated app modules out of the VM.
fn corpus() -> Vec<(String, String)> {
    let root = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../web"));
    let mut paths = Vec::new();
    for book in ["evalworld", "games", "lessons"] {
        walk(&root.join(book), &mut paths);
    }
    paths.sort();

    let mut by_stem: HashMap<String, String> = HashMap::new();
    for path in &paths {
        if path.extension().is_some_and(|e| e == "lina") {
            let stem = path.file_stem().unwrap().to_string_lossy().to_lowercase();
            by_stem
                .entry(stem)
                .or_insert_with(|| std::fs::read_to_string(path).unwrap());
        }
    }

    paths
        .iter()
        .map(|path| {
            let name = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .to_string();
            let text = std::fs::read_to_string(path).unwrap();
            let own = if path.extension().is_some_and(|e| e == "memex") {
                lit_cells(&text)
            } else {
                text
            };
            let src = literate_eval::splice_includes(&own, |name| {
                by_stem.get(&name.to_lowercase()).cloned()
            })
            .unwrap_or_else(|missing| {
                eprintln!(
                    "fuzz corpus: {name}: unresolved includes {missing:?} — using the page alone"
                );
                own.clone()
            });
            (name, src)
        })
        .collect()
}

struct Hit {
    page: String,
    case: usize,
    mutation: String,
    location: String,
    message: String,
    src: String,
}

#[test]
fn mangled_pages_error_not_panic() {
    // A page can call sys::exit even with code zero. Require the worker
    // to reach the end of the sweep before accepting a successful exit.
    const DONE: &str = "fuzz worker completed";
    const WORKER: &str = "LINA_FUZZ_WORKER";
    if std::env::var_os(WORKER).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "panic_fuzz::mangled_pages_error_not_panic", "--nocapture"])
            .env(WORKER, "1")
            .output()
            .unwrap();
        let log = String::from_utf8_lossy(&output.stderr);
        eprint!("{log}");
        assert!(
            output.status.success() && log.lines().any(|line| line == DONE),
            "fuzz worker stopped early ({})\n{}",
            output.status,
            String::from_utf8_lossy(&output.stdout)
        );
        return;
    }
    install_quiet_hook();
    let cases: usize = std::env::var("LINA_FUZZ_CASES").or_else(|_| std::env::var("MIMAS_FUZZ_CASES"))
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(DEFAULT_CASES);
    let base_seed: u64 = std::env::var("LINA_FUZZ_SEED").or_else(|_| std::env::var("MIMAS_FUZZ_SEED"))
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0x9e3779b97f4a7c15);
    let only = std::env::var("LINA_FUZZ_ONLY").or_else(|_| std::env::var("MIMAS_FUZZ_ONLY")).ok();

    let pages = corpus();
    assert!(!pages.is_empty(), "fuzz corpus is empty — is ../web there?");

    // Phase 1, serial: pick every mutation. The per-page RNG stream (and
    // therefore which mutations are tried, MIMAS_FUZZ_SEED replays) is
    // unchanged. Only the pick is kept here: a mangled source is built in
    // phase 2's worker and dropped with its run, instead of holding all
    // 12,630 spliced sources at once (about 1 GB of the test's peak).
    struct Page<'a> {
        name: &'a str,
        src: &'a str,
        toks: Vec<(usize, usize)>,
    }
    struct Work {
        page: usize,
        case: usize,
        mutation: Mutation,
    }
    let mut picked: Vec<Page> = Vec::new();
    let mut work: Vec<Work> = Vec::new();
    let mut total = 0usize;
    for (file_idx, (name, src)) in pages.iter().enumerate() {
        if only.as_ref().is_some_and(|o| !name.contains(o.as_str())) {
            continue;
        }
        let toks = token_spans(src);
        if toks.len() < 2 {
            continue;
        }
        let mut rng = Rng(base_seed ^ (file_idx as u64).wrapping_mul(0x100000001b3));
        for case in 0..cases {
            total += 1;
            // pick the mutation first so `swap` can re-pick against len-1.
            let mutation = match rng.below(3) {
                0 => Mutation::Delete(rng.below(toks.len())),
                1 => Mutation::Duplicate(rng.below(toks.len())),
                _ => Mutation::Swap(rng.below(toks.len() - 1)),
            };
            work.push(Work {
                page: picked.len(),
                case,
                mutation,
            });
        }
        picked.push(Page { name, src, toks });
    }

    assert!(total > 0, "no mutations for filter {only:?}");
    // Phase 2, parallel: mangle, then compile+run each source. `attempt`
    // catches panics itself and the hook stashes them thread-locally,
    // so workers can't cross-talk; hits come back in work order.
    let hits: Vec<Hit> = literate_eval::par_map(&work, |w| {
        let p = &picked[w.page];
        let mangled = w.mutation.apply(&p.toks, p.src);
        if mangled == p.src {
            return None;
        }
        attempt(&mangled).err().map(|(location, message)| Hit {
            page: p.name.to_string(),
            case: w.case,
            mutation: w.mutation.describe(&p.toks, p.src),
            location,
            message,
            src: mangled,
        })
    })
    .into_iter()
    .flatten()
    .collect();

    for hit in &hits {
        eprintln!(
            "\n=== PANIC {} case {}: {}\n    at {}\n    {}",
            hit.page, hit.case, hit.mutation, hit.location, hit.message
        );
    }
    let new: Vec<&Hit> = hits
        .iter()
        .filter(|h| !KNOWN.iter().any(|k| h.location.contains(k)))
        .collect();
    eprintln!(
        "\nfuzz: {} pages × {cases} cases = {total} mutations, {} panic(s) ({} known, {} new)",
        picked.len(),
        hits.len(),
        hits.len() - new.len(),
        new.len()
    );
    if let Some(first) = new.first() {
        panic!(
            "{} new panic site(s) from mangled pages; first:\n  {} case {}: {}\n  at {}\n  {}\n  mangled source:\n{}",
            new.len(),
            first.page,
            first.case,
            first.mutation,
            first.location,
            first.message,
            first.src
        );
    }
    eprintln!("{DONE}");
}
