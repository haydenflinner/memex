//! Print the content hash of one top-level function, or every function.
//! `cargo run -p literate-store --example hash -- page.mim`
//! `cargo run -p literate-store --example hash -- page.mim square`

use literate_page::Page;
use literate_store::{extract, fn_count, fn_counts_overlay, hashes_overlay, named};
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
        Some(n) => {
            let items = extract(&src);
            let Some(item) = named(&items, n) else {
                eprintln!("{n}: not a top-level fn");
                return ExitCode::from(1);
            };
            println!("{}", item.hash_line());
            println!("{}", item.counts_overlay(&src));
        }
        None => {
            if fn_count(&src) == 0 {
                eprintln!("no fn items");
                return ExitCode::from(1);
            }
            println!("{}", hashes_overlay(&src));
            println!("\n{}", fn_counts_overlay(&src));
        }
    }
    ExitCode::SUCCESS
}

fn usage() -> ExitCode {
    eprintln!("usage: hash <file.mim|page.loro> [name]");
    ExitCode::from(2)
}
