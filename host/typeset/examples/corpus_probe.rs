//! Typeset a batch of prose cards and report each one's height or error.
//! Built at two Typst versions, it diffs a version bump over the corpus
//! (🔒/typst-015-qa). Input on stdin, one JSON object per line:
//! `{"id": "...", "markup": "...", "w": 720}`. Output on stdout, one per
//! line: `{"id": "...", "ok": true, "h": 123.4}` or `{"id", "ok": false,
//! "err": "..."}`. `cargo run -p literate-typeset --example corpus_probe`.

use literate_typeset::Typesetter;
use std::io::{BufRead, Write};

fn main() {
    let mut ts = Typesetter::new();
    let out = std::io::stdout();
    let mut out = out.lock();
    for line in std::io::stdin().lock().lines() {
        let line = line.expect("stdin");
        if line.trim().is_empty() {
            continue;
        }
        let v: serde_json::Value = serde_json::from_str(&line).expect("one JSON object per line");
        let id = v["id"].as_str().unwrap_or("").to_string();
        let markup = v["markup"].as_str().unwrap_or("").to_string();
        let w = v["w"].as_f64().unwrap_or(720.0);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            ts.render_svg(&markup, w, "#1b1b1b", None)
        }));
        let row = match r {
            Ok(Ok(Some(svg))) => serde_json::json!({"id": id, "ok": true, "h": svg.h_pt}),
            Ok(Ok(None)) => serde_json::json!({"id": id, "ok": true, "h": 0.0}),
            Ok(Err(e)) => serde_json::json!({"id": id, "ok": false, "err": e}),
            Err(_) => {
                ts = Typesetter::new();
                serde_json::json!({"id": id, "ok": false, "err": "panic"})
            }
        };
        writeln!(out, "{row}").expect("stdout");
    }
}
