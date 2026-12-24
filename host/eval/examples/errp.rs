//! Print compile diagnostics for a shipped `.lina` page, splicing its
//! `use "kit"` includes like the corpus gate does.
//! `cargo run -p literate-eval --example errp -- ../web/games/tops.lina`

use literate_eval::{run_source, splice_includes, source_from_path};
use std::env;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let path = env::args().nth(1).expect("usage: errp <file.lina>");
    let own = source_from_path(&path).expect("read source");
    let src = match splice_includes(&own, literate_eval::shipped::resolver_from(Path::new(&path))) {
        Ok(s) => s,
        Err(missing) => {
            eprintln!("missing includes: {missing:?}");
            return ExitCode::from(2);
        }
    };
    let report = run_source(&src);
    if let Some(e) = report.compile_error {
        println!("{e}");
        return ExitCode::from(1);
    }
    for r in &report.results {
        if !r.ok {
            println!("CHECK-FAIL: {}", r.message);
        }
    }
    println!("compiled clean ({} checks)", report.check_count());
    ExitCode::SUCCESS
}
