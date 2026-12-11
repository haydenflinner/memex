//! List namespace hashes that have no file in a blobs directory.
//! `cargo run -p literate-store --example missing -- ns.loro [blobs/]`

use literate_store::{missing_blobs, BlobDir, Namespace};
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
    let missing = match missing_blobs(&ns, &blobs) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("missing: {e}");
            return ExitCode::from(1);
        }
    };
    if missing.is_empty() {
        println!("all hashes have blobs");
        return ExitCode::SUCCESS;
    }
    for (name, hash) in missing {
        println!("{name}  {hash}");
    }
    ExitCode::from(1)
}

fn usage() -> ExitCode {
    eprintln!("usage: missing <namespace.loro> [blobs/]");
    ExitCode::from(2)
}
