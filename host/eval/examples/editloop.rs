//! The ops the eval worker runs for one edit of a `.memex` page, timed in
//! the order the app sends them: `manifest`, `live`, `checks`. The first
//! round is cold, the second repeats the same text, and each round after
//! that edits one number in the page's own code.
//!     cargo run -p literate-eval --example editloop --profile perf -- \
//!         web/lessons/sdf-bird.memex '2, 28.0)' [edits]
//! The second argument is the text an edit replaces: its last number
//! moves by 0.25 a round. `MIMAS_COMPILE_TIMING=1` prints each compile's
//! phases, `MIMAS_BODYCACHE=check` verifies every body-cache hit.
use std::time::Instant;

/// The code cards of a `.memex` page, joined: its ```lina fences.
fn lit_code(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for line in text.lines() {
        if inside {
            if line.trim_end() == "```" {
                inside = false;
            } else {
                out.push_str(line);
                out.push('\n');
            }
        } else if line.trim_end() == "```lina" || line.trim() == "```lina" {
            inside = true;
        }
    }
    out
}

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().expect("a .memex or .mimas page");
    let needle = args.next().expect("the text an edit replaces");
    let edits: usize = args.next().map_or(4, |n| n.parse().expect("edits"));
    let text = std::fs::read_to_string(&path).unwrap();
    let own = if path.ends_with(".memex") { lit_code(&text) } else { text };
    assert!(own.contains(&needle), "the page has no {needle:?}");
    let dir = std::path::Path::new(&path).parent().unwrap().to_path_buf();
    let splice = |own: &str| {
        literate_eval::splice_includes(own, |n| {
            std::fs::read_to_string(dir.join(format!("{n}.lina")))
                .or_else(|_| std::fs::read_to_string(dir.join(format!("../games/{n}.lina"))))
                .ok()
        })
        .unwrap()
    };
    // the needle's last number, moved by 0.25 a round
    let digits = needle.rfind(|c: char| c.is_ascii_digit()).expect("a number in the needle");
    let start = needle[..=digits].rfind(|c: char| !(c.is_ascii_digit() || c == '.')).map_or(0, |i| i + 1);
    let base: f64 = needle[start..=digits].parse().unwrap();
    let edited = |k: usize| {
        let n = format!("{}{:?}{}", &needle[..start], base + 0.25 * (k + 1) as f64, &needle[digits + 1..]);
        own.replacen(&needle, &n, 1)
    };
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let round = |label: &str, src: &str| {
        let t = Instant::now();
        let m = literate_eval::manifest::manifest(src);
        let manifest = ms(t);
        let t = Instant::now();
        let live = literate_eval::live_draws_diag(src, true, None);
        let live_ms = ms(t);
        let t = Instant::now();
        let rep = literate_eval::run_source(src);
        let checks = ms(t);
        println!(
            "{label:8} manifest {manifest:7.1}  live {live_ms:7.1}  checks {checks:7.1} ms   ({} {} {})",
            if m.is_ok() { "ok" } else { "manifest failed" },
            match &live {
                Ok(o) => format!("{} env draws", o.env_draws.len()),
                Err(e) => format!("live failed: {}", e.lines().next().unwrap_or("")),
            },
            rep.summary(),
        );
    };
    let src = splice(&own);
    println!("{path}: {} lines spliced", src.lines().count());
    round("cold", &src);
    round("same", &src);
    for k in 0..edits {
        round(&format!("edit {k}"), &splice(&edited(k)));
    }
    round("back", &src);
}
