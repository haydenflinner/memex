//! List on-page callers of a name, or every function's callers.
//! `cargo run -p literate-store --example callers -- page.mim`
//! `cargo run -p literate-store --example callers -- page.mim square`

use literate_page::Page;
use literate_store::{callers_counts_overlay, callers_overlay, callers_page_overlay};
use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(path) = args.next() else {
        return usage();
    };
    let name = args.next();
    let src = match Page::source_from_path(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    match name.as_deref() {
        Some(n) => println!(
            "{}\n\n{}",
            callers_overlay(&src, n),
            callers_counts_overlay(&src, n)
        ),
        None => println!("{}", callers_page_overlay(&src)),
    }
    ExitCode::SUCCESS
}

fn usage() -> ExitCode {
    eprintln!("usage: callers <file.mim|page.loro> [name]");
    ExitCode::from(2)
}
