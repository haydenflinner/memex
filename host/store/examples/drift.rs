//! Compare page item pointers to hashed blobs next to the page.
//! `cargo run -p literate-store --example drift -- page.loro`

use literate_page::Page;
use literate_store::{extract, hashed_drift, BlobDir};
use std::env;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(path) = env::args().nth(1) else {
        eprintln!("usage: drift <page.loro>");
        return ExitCode::from(2);
    };
    let page = match Page::load_file(&path) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let src = match page.source() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let Some(blobs) = BlobDir::beside(Path::new(&path)) else {
        eprintln!("no blobs/ next to {path}");
        return ExitCode::from(1);
    };
    let extracted = extract(&src);
    let mut drifted = 0;
    for ptr in page.items().unwrap_or_default() {
        if let Some(msg) = hashed_drift(&ptr.name, &ptr.hash, &extracted, &blobs) {
            println!("{}  {msg}", ptr.name);
            drifted += 1;
        }
    }
    if drifted == 0 {
        println!("no drift");
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}
