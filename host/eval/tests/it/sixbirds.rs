//! Every Six Birds chapter (`web/lessons/sixbirds/*.memex`) through the
//! real eval path, plus the kit's own checks: ```lina cards compile as
//! one source, every `check` passes strictly, each picture draws
//! without a runtime error, and every prose card typesets. Modeled on
//! `dcic.rs` (which this file's harness half is copied from).

use literate_eval::{live_draws, run_source};

thread_local! {
    static TS: std::cell::RefCell<literate_typeset::Typesetter> =
        std::cell::RefCell::new(literate_typeset::Typesetter::new());
}

struct Card {
    code: bool,
    prose: bool,
    text: String,
}

/// `web/src/chapter.ts`'s `parseChapter`: ```lina fences are code, the
/// other fenced kinds (```chart, ```data, …) are non-code cards too,
/// only unfenced text typesets as prose.
fn cards(src: &str) -> Vec<Card> {
    let mut out = Vec::new();
    let mut buf: Vec<&str> = Vec::new();
    // kind: 0 prose, 1 mimas code, 2 other fence
    let mut kind = 0;
    let mut flush = |kind: i32, buf: &mut Vec<&str>| {
        let text = buf.join("\n").trim().to_string();
        if !text.is_empty() {
            out.push(Card {
                code: kind == 1,
                prose: kind == 0,
                text,
            });
        }
        buf.clear();
    };
    for line in src.split('\n') {
        let t = line.trim_end();
        if kind == 0 && t == "```lina" || line.trim() == "```lina" {
            flush(kind, &mut buf);
            kind = 1;
        } else if kind == 0 && t.starts_with("```") {
            flush(kind, &mut buf);
            kind = 2;
        } else if kind != 0 && t == "```" {
            flush(kind, &mut buf);
            kind = 0;
        } else {
            buf.push(line);
        }
    }
    flush(kind, &mut buf);
    out
}

const KIT: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../web/lessons/sixbirds-kit.lina"
);
const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../web/lessons/sixbirds");

#[test]
fn sixbirds_kit_checks() {
    let report = run_source(&std::fs::read_to_string(KIT).unwrap());
    if report.has_compile_error() {
        panic!("kit compile error: {:?}", report.compile_error);
    }
    let bad: Vec<_> = report
        .results
        .iter()
        .filter(|r| !r.ok)
        .map(|r| format!("{}: {}", r.check.left, r.message))
        .collect();
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

/// Print the numbers the chapters claim. Run with --nocapture when
/// calibrating a `check` bound.
#[test]
fn sixbirds_probe() {
    let kit = std::fs::read_to_string(KIT).unwrap();
    let probe = r#"
fn show_probe() -> str {
    let k = twin_wells();
    let lens = wells_lens();
    let s = "defect(τ):";
    for t in [0, 1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64] {
        s += f" {t}={defect(k, t, lens)}";
    }
    s += " | stability:";
    for t in [1, 2, 4, 8, 16, 32] {
        s += f" {t}={proto_stability(k, t, lens)}";
    }
    let ks = swap_kernels(0.8, 0.6);
    s += f" | strobo EP={steady_ep(strobo(ks), 200)}";
    s += f" | K0 EP={steady_ep(ks[0], 200)} K1 EP={steady_ep(ks[1], 200)}";
    s += f" | lift fair={steady_ep(lift_kernel(ks, phase_kernel(0.5, 0.5), 0.5), 400)}";
    let ks3 = [ks[0], ks[1], ks[0]];
    s += f" | lift driven3={steady_ep(lift_kernel(ks3, phase_cycle(0.9, 0.05, 0.05), 0.5), 400)}";
    s += f" | lift fair3={steady_ep(lift_kernel(ks3, phase_cycle(0.45, 0.45, 0.1), 0.5), 400)}";
    let c3 = chain3(0.7, 0.2, 0.1);
    s += f" | c3 EP={ep_rate(c3, uniform(3))} aff={cycle_affinity(c3, [0,1,2])}";
    s += f" | def16,4={definable_share(16, 4)} def16,8={definable_share(16, 8)}";
    s
}
"#;
    let rep = run_source(&(kit + probe));
    if rep.has_compile_error() {
        panic!("compile: {:?}", rep.compile_error);
    }
    match live_draws(&(std::fs::read_to_string(KIT).unwrap() + probe)) {
        Ok(scenes) => {
            for s in &scenes {
                println!("scene {}: {:?}", s.name, s.error);
                for p in &s.prims {
                    println!("  {:?}", p.prim);
                }
            }
        }
        Err(e) => panic!("live_draws: {e}"),
    }
}

#[test]
fn sixbirds_chapters_compile_check_draw_and_typeset() {
    let kit = std::fs::read_to_string(KIT).unwrap();
    let mut paths: Vec<_> = std::fs::read_dir(DIR)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "lit"))
        .collect();
    paths.sort();

    let failures: Vec<String> = literate_eval::par_map(&paths, |path| {
        let mut failures = vec![];
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        let cards = cards(&std::fs::read_to_string(&path).unwrap());
        let mut src = cards
            .iter()
            .filter(|c| c.code)
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join("\n\n");
        if src.contains("use \"sixbirds-kit\"") {
            src += "\n\n";
            src += &kit;
        }

        let report = run_source(&src);
        if report.has_compile_error() {
            failures.push(format!("{name}: compile error: {:?}", report.compile_error));
        }
        let bad: Vec<_> = report
            .results
            .iter()
            .filter(|r| !r.ok)
            .map(|r| format!("{}: {}", r.check.left, r.message))
            .collect();
        if report.check_count() == 0 {
            failures.push(format!("{name}: no checks ran"));
        }
        for b in &bad {
            failures.push(format!("{name}: check {b}"));
        }

        match literate_eval::live_draws_diag(&src, true, None) {
            Ok(out) => {
                for s in out.scenes.iter().filter(|s| s.name.starts_with("show_")) {
                    if let Some(e) = &s.error {
                        failures.push(format!("{name}: {}: {e}", s.name));
                    }
                }
                // a faulting top-level `let` stops the run and every picture after it
                for p in out.prints.iter().filter(|p| p.warn) {
                    failures.push(format!("{name}: line {}: {}", p.line, p.text));
                }
            }
            Err(e) => failures.push(format!("{name}: live draws: {e}")),
        }

        for c in cards.iter().filter(|c| c.prose) {
            let r = TS.with(|ts| ts.borrow_mut().render(&c.text, 820.0, 4.0, "#1b1b1b"));
            if let Err(e) = r {
                failures.push(format!(
                    "{name}: prose `{}`: {e}",
                    &c.text[..c.text.len().min(30)]
                ));
            }
        }
        failures
    })
    .into_iter()
    .flatten()
    .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
