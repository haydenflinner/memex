//! Sweep a blobs dir's `blobs-scoped/` sibling: dangling `@dep:` edges
//! (a holder whose dep target is absent, `link` of it fails) and blobs
//! nothing in the dir references (root candidates, *not* garbage, real
//! roots arrive via `use "page@H"` pins and fn links from outside).
//! `cargo run -p literate-store --example scoped -- <namespace.loro> [blobs/]`

use literate_store::{dangling_scoped, short_hash, unreferenced_scoped, BlobDir};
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

    let dangling = match dangling_scoped(&blobs) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("scoped: {e}");
            return ExitCode::from(1);
        }
    };
    let roots = match unreferenced_scoped(&blobs) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("scoped: {e}");
            return ExitCode::from(1);
        }
    };

    if !dangling.is_empty() {
        println!("dangling edges ({})", dangling.len());
        for (holder, addr) in &dangling {
            println!("  {} wants {}", short_hash(holder), short_hash(addr));
        }
    } else {
        println!("no dangling dep edges");
    }
    println!(
        "unreferenced ({}) — link roots live outside the dir",
        roots.len()
    );
    for h in roots {
        println!("  {}", short_hash(&h));
    }
    if dangling.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn usage() -> ExitCode {
    eprintln!("usage: scoped <namespace.loro> [blobs/]");
    ExitCode::from(2)
}
