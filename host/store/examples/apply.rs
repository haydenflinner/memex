//! Splice one function from a `.mim` into another source file.
//! `cargo run -p literate-store --example apply -- page.mim fn.mim [out.mim]`

use literate_page::{ensure_newline, Page};
use literate_store::{apply_item, extract};
use std::env;
use std::fs;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(page_path) = args.next() else {
        return usage();
    };
    let Some(item_path) = args.next() else {
        return usage();
    };
    let out_path = args.next();

    let page = match Page::source_from_path(&page_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let incoming = match Page::source_from_path(&item_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let dropped = extract(&incoming);
    if dropped.len() != 1 {
        eprintln!(
            "{item_path}: expected one top-level fn, found {}",
            dropped.len()
        );
        return ExitCode::from(1);
    }
    let out = ensure_newline(apply_item(&page, &dropped[0]));
    if let Some(path) = out_path {
        if let Err(e) = fs::write(&path, &out) {
            eprintln!("{path}: {e}");
            return ExitCode::from(1);
        }
    } else {
        print!("{out}");
    }
    ExitCode::SUCCESS
}

fn usage() -> ExitCode {
    eprintln!("usage: apply <page.mim|page.loro> <fn.mim> [out.mim]");
    ExitCode::from(2)
}
