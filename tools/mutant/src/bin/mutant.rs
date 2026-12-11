//! `mutant`: mutation testing for Mimas source.
//!
//!     mutant list   FILE [--class a,b]
//!     mutant show   FILE ID
//!     mutant run    FILE --out R.jsonl [--lesson KIT | --with NAME=PATH ...] [--class a,b] [--budget-secs N] [--budget-x 10]
//!     mutant cmd    FILE --from R.jsonl --out R2.jsonl --cmd 'SHELL' [--timeout-secs N] [--budget-secs N]
//!     mutant report R.jsonl [R2.jsonl]
//!     mutant tiers  ...   (the cross-tier run; see `src/tiers.rs`)
//!
//! `run` is the first tier: each mutant is compiled in this process and
//! the checks of the files run in the interpreter. `cmd` is the second:
//! for each mutant the first tier left alive, it writes the mutated file
//! and runs a shell command with `MUTANT_FILE` set; a non-zero exit
//! kills the mutant. Both append to their result file and skip what is
//! there, so a run split over several build-lock holds continues where
//! it stopped. Exit 3 means "the time ran out, run me again".

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use mutant::{Class, Mutant, Outcome, Target, mutants};
use serde_json::{Value, json};

#[cfg(feature = "tiers")]
#[path = "../tiers.rs"]
mod tiers;

fn die(msg: impl AsRef<str>) -> ! {
    eprintln!("mutant: {}", msg.as_ref());
    std::process::exit(2)
}

struct Args {
    pos: Vec<String>,
    opt: HashMap<String, Vec<String>>,
}

impl Args {
    fn parse(raw: &[String]) -> Args {
        let mut a = Args { pos: Vec::new(), opt: HashMap::new() };
        let mut i = 0;
        while i < raw.len() {
            if let Some(name) = raw[i].strip_prefix("--") {
                let value = raw.get(i + 1).cloned().unwrap_or_else(|| die(format!("--{name} needs a value")));
                a.opt.entry(name.to_string()).or_default().push(value);
                i += 2;
            } else {
                a.pos.push(raw[i].clone());
                i += 1;
            }
        }
        a
    }
    fn one(&self, name: &str) -> Option<&str> {
        self.opt.get(name).and_then(|v| v.last()).map(String::as_str)
    }
    fn need(&self, name: &str) -> &str {
        self.one(name).unwrap_or_else(|| die(format!("--{name} is required")))
    }
    fn secs(&self, name: &str, default: f64) -> f64 {
        self.one(name).map(|s| s.parse().unwrap_or_else(|_| die(format!("--{name}: not a number")))).unwrap_or(default)
    }
    fn classes(&self) -> Vec<Class> {
        match self.one("class") {
            None => Class::ALL.to_vec(),
            Some(list) => list.split(',').map(|c| Class::parse(c).unwrap_or_else(|| die(format!("no class {c}")))).collect(),
        }
    }
}

fn read(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| die(format!("{path}: {e}")))
}

/// The repo root: the nearest parent of the cwd that holds `host/web/lessons`.
fn repo_root() -> PathBuf {
    let mut dir = std::env::current_dir().unwrap();
    loop {
        if dir.join("host/web/lessons").is_dir() {
            return dir;
        }
        if !dir.pop() {
            die("not inside the repo (no host/web/lessons above the cwd)");
        }
    }
}

fn target_of(file: &str, args: &Args) -> Target {
    if let Some(kit) = args.one("lesson") {
        let mut t = Target::lesson(&repo_root(), kit).unwrap_or_else(|e| die(e));
        // the file on the command line is the subject's text (it is the kit's own path, as a rule)
        t.files[t.subject].1 = read(file);
        return t;
    }
    let mut files: Vec<(String, String)> = Vec::new();
    for w in args.opt.get("with").map(Vec::as_slice).unwrap_or(&[]) {
        let (name, path) = w.split_once('=').unwrap_or_else(|| die("--with wants NAME=PATH"));
        files.push((name.to_string(), read(path)));
    }
    let name = Path::new(file).file_stem().unwrap().to_string_lossy().to_string();
    files.push((format!("{name}.mim"), read(file)));
    let subject = files.len() - 1;
    Target { files, subject }
}

fn line_of(src: &str, line: usize) -> &str {
    src.lines().nth(line - 1).unwrap_or("").trim()
}

fn fnv(s: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// The result lines of a file, by mutant id, and its header.
fn load(path: &str) -> (Option<Value>, BTreeMap<u64, Value>, HashMap<u64, usize>) {
    let mut header = None;
    let mut rows = BTreeMap::new();
    let mut started: HashMap<u64, usize> = HashMap::new();
    if let Ok(text) = std::fs::read_to_string(path) {
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            if v.get("header").is_some() {
                header = Some(v);
            } else if let Some(id) = v.get("started").and_then(Value::as_u64) {
                *started.entry(id).or_default() += 1;
            } else if let Some(id) = v.get("id").and_then(Value::as_u64) {
                rows.insert(id, v);
            }
        }
    }
    (header, rows, started)
}

fn append(path: &str, v: &Value) {
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap_or_else(|e| die(format!("{path}: {e}")));
    writeln!(f, "{v}").unwrap();
}

fn row(m: &Mutant) -> Value {
    json!({ "id": m.id, "class": m.class.name(), "line": m.line, "col": m.col, "fn": m.function, "orig": m.original, "repl": m.replacement })
}

fn cmd_list(args: &Args) {
    let file = args.pos.first().unwrap_or_else(|| die("list FILE"));
    let src = read(file);
    let (ms, skipped) = mutants(&src, &args.classes()).unwrap_or_else(|e| die(format!("{file} does not parse: {e}")));
    for m in &ms {
        println!("{:4} {:6} {}:{}:{} [{}] {}   | {}", m.id, m.class.name(), file, m.line, m.col, m.function, m.change(), line_of(&src, m.line));
    }
    let mut by: BTreeMap<&str, usize> = BTreeMap::new();
    for m in &ms {
        *by.entry(m.class.name()).or_default() += 1;
    }
    eprintln!("{} mutants {by:?}; left out: {skipped:?}", ms.len());
}

fn cmd_show(args: &Args) {
    let (file, id) = match args.pos.as_slice() {
        [f, id] => (f, id.parse::<usize>().unwrap_or_else(|_| die("show FILE ID"))),
        _ => die("show FILE ID"),
    };
    let src = read(file);
    let (ms, _) = mutants(&src, &Class::ALL).unwrap_or_else(|e| die(e));
    let m = ms.get(id).unwrap_or_else(|| die(format!("no mutant {id} (there are {})", ms.len())));
    let text = m.apply(&src);
    if args.one("emit").is_some() {
        print!("{text}");
        return;
    }
    println!("mutant {} ({}) at {}:{}:{} in fn {}: {}", m.id, m.class.name(), file, m.line, m.col, m.function, m.change());
    println!("- {}", src.lines().nth(m.line - 1).unwrap_or(""));
    println!("+ {}", text.lines().nth(m.line - 1).unwrap_or(""));
}

fn cmd_run(args: &Args) {
    let file = args.pos.first().unwrap_or_else(|| die("run FILE --out R.jsonl"));
    let out = args.need("out");
    let deadline = Instant::now() + Duration::from_secs_f64(args.secs("budget-secs", 240.0));
    let target = target_of(file, args);
    let src = target.source().to_string();
    let (ms, skipped) = mutants(&src, &args.classes()).unwrap_or_else(|e| die(format!("{file} does not parse: {e}")));

    let base = target.baseline();
    if base.outcome != Outcome::Passed {
        die(format!("the unmutated target does not pass its checks, so no mutant result would mean anything: {:?}", base.outcome));
    }
    // a mutant may take this many times the unmutated checks' ops
    let budget = mutant::budget_times(&base, args.secs("budget-x", 10.0) as u64);
    let sha = fnv(&src);
    let (header, mut rows, started) = load(out);
    match &header {
        Some(h) if h["sha"] != json!(sha) => die(format!("{out} holds results for another version of {file}; delete it or name another --out")),
        Some(_) => {}
        None => append(
            out,
            &json!({ "header": true, "file": file, "sha": sha, "mutants": ms.len(), "classes": args.classes().iter().map(|c| c.name()).collect::<Vec<_>>(),
                "skipped": { "unlocated": skipped.unlocated, "in_checks": skipped.in_checks, "unparseable": skipped.unparseable, "duplicate": skipped.duplicate },
                "baseline": { "checks": base.checks, "ops": base.ops, "compile_ms": base.compile_ms, "run_ms": base.run_ms }, "op_budget": budget }),
        ),
    }
    eprintln!("{file}: {} mutants; baseline {} checks, {} ops, compile {:.0} ms, run {:.0} ms; {} done already", ms.len(), base.checks, base.ops, base.compile_ms, base.run_ms, rows.len());

    for m in &ms {
        let id = m.id as u64;
        if rows.contains_key(&id) {
            continue;
        }
        if started.get(&id).copied().unwrap_or(0) >= 2 {
            // two runs died inside this mutant: it takes the process down (a
            // stack overflow aborts it). One death proves nothing, because a
            // signal from outside (earlyoom) also stops a run mid-mutant
            let mut v = row(m);
            v["status"] = json!("crash");
            append(out, &v);
            rows.insert(id, v);
            continue;
        }
        if Instant::now() >= deadline {
            eprintln!("time is up at {} of {}; run again to continue", rows.len(), ms.len());
            std::process::exit(3);
        }
        append(out, &json!({ "started": id }));
        let r = target.run_with(&m.apply(&src), Some(budget));
        let mut v = row(m);
        v["compile_ms"] = json!(r.compile_ms);
        v["run_ms"] = json!(r.run_ms);
        v["ops"] = json!(r.ops);
        match r.outcome {
            Outcome::Passed => v["status"] = json!("survived"),
            Outcome::Failed { by, first_error } => {
                v["status"] = json!("killed");
                v["by"] = json!(by);
                v["why"] = json!(first_error.lines().next().unwrap_or(""));
            }
            Outcome::Invalid { why } => {
                v["status"] = json!("invalid");
                v["why"] = json!(why.chars().take(240).collect::<String>());
            }
            Outcome::Timeout => v["status"] = json!("timeout"),
            Outcome::Panicked { why } => {
                v["status"] = json!("panic");
                v["why"] = json!(why);
            }
        }
        append(out, &v);
        rows.insert(id, v);
    }
    summary(&rows);
}

fn tally(rows: &BTreeMap<u64, Value>) -> BTreeMap<String, usize> {
    let mut t = BTreeMap::new();
    for v in rows.values() {
        *t.entry(v["status"].as_str().unwrap_or("?").to_string()).or_default() += 1;
    }
    t
}

fn summary(rows: &BTreeMap<u64, Value>) {
    let t = tally(rows);
    let get = |k: &str| t.get(k).copied().unwrap_or(0);
    let killed = get("killed") + get("timeout") + get("crash") + get("panic");
    let live = get("survived");
    eprintln!("{t:?}");
    if killed + live > 0 {
        eprintln!("mutation score {killed}/{} = {:.1}%", killed + live, 100.0 * killed as f64 / (killed + live) as f64);
    }
}

/// How a command ended.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Ended {
    /// exit 0
    Passed,
    /// its own non-zero exit code: the tests ran and failed
    Failed(i32),
    /// this runner stopped it at the time limit
    TimedOut,
    /// a signal from outside stopped it (earlyoom sends SIGTERM under
    /// memory pressure). That says nothing about the mutant, so it is
    /// never a result: the command is run again.
    Interrupted,
}

/// Runs `sh -c cmd` in its own process group with `MUTANT_FILE` set.
/// Returns how it ended, its output, and the seconds it took.
fn shell(cmd: &str, file: &Path, id: &str, timeout: Duration) -> (Ended, String, f64) {
    use std::os::unix::process::CommandExt;
    let log = file.with_extension("log");
    let logf = std::fs::File::create(&log).unwrap();
    let t0 = Instant::now();
    let mut child = std::process::Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .env("MUTANT_FILE", file)
        .env("MUTANT_ID", id)
        .stdout(logf.try_clone().unwrap())
        .stderr(logf)
        .process_group(0)
        .spawn()
        .unwrap_or_else(|e| die(format!("sh: {e}")));
    let mut timed_out = false;
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if t0.elapsed() >= timeout {
            timed_out = true;
            // the whole group: the test binary and its threads' children
            let _ = std::process::Command::new("kill").args(["-9", &format!("-{}", child.id())]).status();
            break child.wait().unwrap();
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let text = std::fs::read_to_string(&log).unwrap_or_default();
    // `sh` reports a child that a signal stopped as 128 + the signal
    let ended = match status.code() {
        _ if timed_out => Ended::TimedOut,
        Some(0) => Ended::Passed,
        Some(c) if c < 128 => Ended::Failed(c),
        _ => Ended::Interrupted,
    };
    (ended, text, t0.elapsed().as_secs_f64())
}

/// [`shell`], run again while a signal from outside stops it. `None`
/// after three such stops: the machine is too loaded to measure on.
fn shell_settled(cmd: &str, file: &Path, id: &str, timeout: Duration) -> Option<(Ended, String, f64)> {
    for _ in 0..3 {
        let r = shell(cmd, file, id, timeout);
        if r.0 != Ended::Interrupted {
            return Some(r);
        }
        eprintln!("{id}: a signal stopped the command; running it again");
        std::thread::sleep(Duration::from_secs(2));
    }
    None
}

/// The libtest tests a run failed: `test NAME ... FAILED`.
fn failed_tests(output: &str) -> Vec<String> {
    output
        .lines()
        .filter_map(|l| l.strip_prefix("test ")?.strip_suffix(" ... FAILED").map(str::to_string))
        .collect()
}

fn cmd_cmd(args: &Args) {
    let file = args.pos.first().unwrap_or_else(|| die("cmd FILE --from R.jsonl --out R2.jsonl --cmd '...'"));
    let (from, out, cmd) = (args.need("from"), args.need("out"), args.need("cmd"));
    let timeout = Duration::from_secs_f64(args.secs("timeout-secs", 120.0));
    let deadline = Instant::now() + Duration::from_secs_f64(args.secs("budget-secs", 240.0));
    let src = read(file);
    let (ms, _) = mutants(&src, &Class::ALL).unwrap_or_else(|e| die(e));
    let (h1, first, _) = load(from);
    let sha = fnv(&src);
    if h1.as_ref().map(|h| &h["sha"]) != Some(&json!(sha)) {
        die(format!("{from} was not made from this version of {file}"));
    }
    let alive: Vec<&Mutant> = ms.iter().filter(|m| first.get(&(m.id as u64)).is_some_and(|v| v["status"] == "survived")).collect();
    let ext = Path::new(file).extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_else(|| "mim".into());
    let work = PathBuf::from(format!("{out}.work"));
    std::fs::create_dir_all(&work).unwrap();
    let work = work.canonicalize().unwrap();

    let (header, mut rows, _) = load(out);
    if header.is_none() {
        // the command must pass on the unmutated file, and its time sets the scale
        let base = work.join(format!("baseline.{ext}"));
        std::fs::write(&base, &src).unwrap();
        let Some((ended, text, secs)) = shell_settled(cmd, &base, "baseline", timeout) else { die("signals keep stopping the command; try again when the machine has memory") };
        if ended != Ended::Passed {
            let tail: Vec<&str> = text.lines().rev().take(30).collect();
            die(format!("the command does not pass on the unmutated file ({ended:?}), so no mutant result would mean anything:\n{}", tail.into_iter().rev().collect::<Vec<_>>().join("\n")));
        }
        append(out, &json!({ "header": true, "file": file, "sha": sha, "cmd": cmd, "from": from, "mutants": alive.len(), "baseline_secs": secs, "timeout_secs": timeout.as_secs_f64() }));
        eprintln!("baseline passes in {secs:.1} s");
    } else if header.as_ref().map(|h| &h["sha"]) != Some(&json!(sha)) {
        die(format!("{out} holds results for another version of {file}"));
    }
    eprintln!("{} mutants alive after {from}; {} done already", alive.len(), rows.len());
    for m in alive {
        let id = m.id as u64;
        if rows.contains_key(&id) {
            continue;
        }
        if Instant::now() >= deadline {
            eprintln!("time is up at {} done; run again to continue", rows.len());
            std::process::exit(3);
        }
        let path = work.join(format!("mutant-{id}.{ext}"));
        std::fs::write(&path, m.apply(&src)).unwrap();
        let Some((ended, text, secs)) = shell_settled(cmd, &path, &id.to_string(), timeout) else {
            eprintln!("signals keep stopping the command at mutant {id}; it has no result. Run again when the machine has memory");
            std::process::exit(3);
        };
        let mut v = row(m);
        v["secs"] = json!(secs);
        match ended {
            Ended::Passed => v["status"] = json!("survived"),
            Ended::TimedOut => v["status"] = json!("timeout"),
            Ended::Failed(code) => {
                v["status"] = json!("killed");
                v["exit"] = json!(code);
                v["by"] = json!(failed_tests(&text));
            }
            Ended::Interrupted => unreachable!(),
        }
        eprintln!("{id:4} {:8} {secs:5.1} s  {}:{} {}  {}", v["status"].as_str().unwrap(), m.line, m.col, m.change(), v.get("by").map(|b| b.to_string()).unwrap_or_default());
        append(out, &v);
        rows.insert(id, v);
    }
    summary(&rows);
}

fn cmd_report(args: &Args) {
    let first = args.pos.first().unwrap_or_else(|| die("report R.jsonl [R2.jsonl]"));
    let (h1, rows1, _) = load(first);
    let h1 = h1.unwrap_or_else(|| die(format!("{first} has no header")));
    let file = h1["file"].as_str().unwrap_or("?");
    let src = std::fs::read_to_string(file).unwrap_or_default();
    let second = args.pos.get(1).map(|p| load(p));
    let get = |t: &BTreeMap<String, usize>, k: &str| t.get(k).copied().unwrap_or(0);
    let t1 = tally(&rows1);
    let killed1 = get(&t1, "killed") + get(&t1, "timeout") + get(&t1, "crash") + get(&t1, "panic");
    let live1 = get(&t1, "survived");
    let pct = |k: usize, n: usize| if n == 0 { "n/a".to_string() } else { format!("{:.1}%", 100.0 * k as f64 / n as f64) };
    let name = Path::new(file).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();

    println!("### {name}\n");
    println!("{} mutants generated ({} more left out: {}).\n", rows1.len(), h1["skipped"].as_object().map(|o| o.values().filter_map(Value::as_u64).sum::<u64>()).unwrap_or(0), h1["skipped"]);
    println!("| | mutants | invalid | killed | timed out | survived | score |");
    println!("|---|---|---|---|---|---|---|");
    let mut by_class: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    for v in rows1.values() {
        *by_class.entry(v["class"].as_str().unwrap().to_string()).or_default().entry(v["status"].as_str().unwrap().to_string()).or_default() += 1;
    }
    for (c, t) in &by_class {
        let k = get(t, "killed") + get(t, "timeout") + get(t, "crash") + get(t, "panic");
        println!("| {c} | {} | {} | {} | {} | {} | {} |", t.values().sum::<usize>(), get(t, "invalid"), get(t, "killed") + get(t, "crash") + get(t, "panic"), get(t, "timeout"), get(t, "survived"), pct(k, k + get(t, "survived")));
    }
    println!("| **all** | {} | {} | {} | {} | {} | **{}** |\n", rows1.len(), get(&t1, "invalid"), get(&t1, "killed") + get(&t1, "crash") + get(&t1, "panic"), get(&t1, "timeout"), live1, pct(killed1, killed1 + live1));

    // which check kills how many, and how many only it kills
    let mut killers: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    for v in rows1.values().filter(|v| v["status"] == "killed") {
        let by: Vec<&str> = v["by"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        for b in &by {
            let e = killers.entry(b.to_string()).or_default();
            e.0 += 1;
            if by.len() == 1 {
                e.1 += 1;
            }
        }
    }
    println!("| check | mutants it kills | that only it kills |");
    println!("|---|---|---|");
    for (k, (n, only)) in &killers {
        println!("| `{k}` | {n} | {only} |");
    }
    let cost: Vec<f64> = rows1.values().filter_map(|v| Some(v["compile_ms"].as_f64()? + v["run_ms"].as_f64()?)).collect();
    if !cost.is_empty() {
        println!("\nCost: {:.0} ms a mutant on average ({:.1} s for all {}).", cost.iter().sum::<f64>() / cost.len() as f64, cost.iter().sum::<f64>() / 1e3, cost.len());
    }

    let mut still: Vec<&Value> = rows1.values().filter(|v| v["status"] == "survived").collect();
    if let Some((h2, rows2, _)) = &second {
        let t2 = tally(rows2);
        let k2 = get(&t2, "killed") + get(&t2, "timeout");
        println!("\nSecond tier (`{}`): of the {} survivors, {} killed ({} by timeout), {} survived. Both tiers: **{}**.", h2.as_ref().and_then(|h| h["cmd"].as_str()).unwrap_or("?"), rows2.len(), k2, get(&t2, "timeout"), get(&t2, "survived"), pct(killed1 + k2, killed1 + live1));
        let mut by2: BTreeMap<String, usize> = BTreeMap::new();
        for v in rows2.values().filter(|v| v["status"] == "killed") {
            for b in v["by"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                *by2.entry(b.to_string()).or_default() += 1;
            }
        }
        println!("\n| test | survivors it kills |\n|---|---|");
        for (k, n) in &by2 {
            println!("| `{k}` | {n} |");
        }
        let secs: Vec<f64> = rows2.values().filter_map(|v| v["secs"].as_f64()).collect();
        if !secs.is_empty() {
            println!("\nCost: {:.1} s a mutant on average ({:.0} s for all {}).", secs.iter().sum::<f64>() / secs.len() as f64, secs.iter().sum::<f64>(), secs.len());
        }
        still = rows2.values().filter(|v| v["status"] == "survived").collect();
    }
    println!("\nSurvivors ({}):\n", still.len());
    println!("| id | class | where | fn | change | line |");
    println!("|---|---|---|---|---|---|");
    for v in still {
        let line = v["line"].as_u64().unwrap_or(1) as usize;
        println!(
            "| {} | {} | {}:{} | `{}` | `{}` → `{}` | `{}` |",
            v["id"], v["class"].as_str().unwrap(), line, v["col"], v["fn"].as_str().unwrap_or(""),
            v["orig"].as_str().unwrap_or(""), v["repl"].as_str().unwrap_or(""), line_of(&src, line).replace('|', "\\|")
        );
    }
}

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let Some(sub) = raw.first() else { die("list | show | run | cmd | report | tiers") };
    let args = Args::parse(&raw[1..]);
    match sub.as_str() {
        "list" => cmd_list(&args),
        "show" => cmd_show(&args),
        "run" => cmd_run(&args),
        "cmd" => cmd_cmd(&args),
        "report" => cmd_report(&args),
        #[cfg(feature = "tiers")]
        "tiers" => tiers::main(&args),
        other => die(format!("no subcommand {other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end_of(cmd: &str, timeout_ms: u64) -> Ended {
        let dir = std::env::temp_dir().join(format!("mutant-shell-{}-{}", std::process::id(), fnv(cmd)));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("m.mim");
        std::fs::write(&file, "").unwrap();
        let (ended, _, _) = shell(cmd, &file, "t", Duration::from_millis(timeout_ms));
        let _ = std::fs::remove_dir_all(&dir);
        ended
    }

    /// Only a command's own failing exit kills a mutant. The first run
    /// of the oracle tier counted 20 mutants killed that earlyoom had
    /// stopped with SIGTERM; one of them was an equivalent mutant.
    #[test]
    fn only_a_failing_exit_is_a_kill() {
        assert_eq!(end_of("true", 5_000), Ended::Passed);
        assert_eq!(end_of("exit 101", 5_000), Ended::Failed(101));
        assert_eq!(end_of("sleep 5", 200), Ended::TimedOut);
        // the shell itself stopped by a signal
        assert_eq!(end_of("kill -TERM $$", 5_000), Ended::Interrupted);
        // a child stopped by a signal: the shell reports 128 + 15
        assert_eq!(end_of("sh -c 'kill -TERM $$'; exit $?", 5_000), Ended::Interrupted);
        assert_eq!(end_of("sh -c 'kill -TERM $$' && true", 5_000), Ended::Interrupted);
    }

    #[test]
    fn failing_tests_are_read_from_libtest_output() {
        let out = "running 2 tests\ntest a_b ... ok\ntest c_d ... FAILED\n\nfailures:\n";
        assert_eq!(failed_tests(out), vec!["c_d".to_string()]);
    }
}
