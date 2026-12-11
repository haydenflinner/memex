//! Run `check` lines from a `.mim` or Loro page.
//! `cargo run -p literate-eval --example run -- file.mim [name]`

use literate_eval::{run_source, run_source_named, source_from_path};
use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: run <file.mim|page.loro> [name]");
        return ExitCode::from(2);
    };
    let name = args.next();
    let src = match source_from_path(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{path}: {e}");
            return ExitCode::from(1);
        }
    };
    let report = match name.as_deref() {
        Some(n) => run_source_named(&src, n),
        None => run_source(&src),
    };
    println!("{}", report.overlay());
    if report.ok() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
