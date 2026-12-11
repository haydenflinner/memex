//! List `check` lines without running them.
//! `cargo run -p literate-eval --example list -- file.mim [name]`

use literate_eval::source_from_path;
use literate_page::checks::list_overlay;
use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: list <file.mim|page.loro> [name]");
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
    println!("{}", list_overlay(&src, name.as_deref()));
    ExitCode::SUCCESS
}
