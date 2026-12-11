//! List blob hashes on disk that no namespace name points at.
//! `cargo run -p literate-store --example orphans -- namespace.loro [blobs/]`

use literate_store::{orphan_blobs, short_hash, BlobDir, Namespace};
use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(ns_path) = args.next() else {
        return usage();
    };
    let blob_arg = args.next();
    let Some(blobs) = BlobDir::from_cli(&ns_path, blob_arg.as_deref()) else {
        eprintln!("no blobs/ next to {ns_path}");
        return usage();
    };
    let ns = match Namespace::load_file(&ns_path) {
        Ok(ns) => ns,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let orphans = match orphan_blobs(&ns, &blobs) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("orphans: {e}");
            return ExitCode::from(1);
        }
    };
    if orphans.is_empty() {
        println!("orphans: (none)");
        return ExitCode::SUCCESS;
    }
    println!("orphans ({})", orphans.len());
    for h in orphans {
        println!("  {}", short_hash(&h));
    }
    ExitCode::SUCCESS
}

fn usage() -> ExitCode {
    eprintln!("usage: orphans <namespace.loro> [blobs/]");
    ExitCode::from(2)
}
