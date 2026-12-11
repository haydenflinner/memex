//! List hashed files in a blob directory.
//! `cargo run -p literate-store --example blobs -- [blobs/]`
//!
//! With no argument, uses `blobs/` next to `namespace.loro` in cwd.

use literate_store::{short_hash, BlobDir};
use std::env;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let blobs = match env::args().nth(1) {
        Some(dir) => BlobDir::new(dir),
        None => match BlobDir::beside(Path::new("namespace.loro")) {
            Some(b) => b,
            None => {
                eprintln!("usage: blobs [blobs/]");
                return ExitCode::from(2);
            }
        },
    };
    let listed = match blobs.list() {
        Ok(l) => l,
        Err(e) => {
            eprintln!("{}: {e}", blobs.root().display());
            return ExitCode::from(1);
        }
    };
    if listed.is_empty() {
        println!("blobs: (empty)");
        return ExitCode::SUCCESS;
    }
    println!("blobs ({})", listed.len());
    for h in listed {
        println!("  {}", short_hash(&h));
    }
    ExitCode::SUCCESS
}
