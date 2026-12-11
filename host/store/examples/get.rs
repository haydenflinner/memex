//! Print hashed bodies for a name.
//! `cargo run -p literate-store --example get -- ns.loro name`
//! `cargo run -p literate-store --example get -- ns.loro blobs/ name`

use literate_store::{short_hash, BlobDir, Namespace};
use std::env;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(ns_path) = args.next() else {
        return usage();
    };
    let Some(second) = args.next() else {
        return usage();
    };
    let third = args.next();
    let (blobs, name) = match third {
        Some(name) => (BlobDir::new(&second), name),
        None => match BlobDir::beside(Path::new(&ns_path)) {
            Some(b) => (b, second),
            None => {
                eprintln!("no blobs/ next to {ns_path}");
                return usage();
            }
        },
    };

    let ns = match Namespace::load_file(&ns_path) {
        Ok(ns) => ns,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let hashes = match ns.hashes_of(&name) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("{name}: {e}");
            return ExitCode::from(1);
        }
    };
    if hashes.is_empty() {
        eprintln!("{name}: no hashes");
        return ExitCode::from(1);
    }
    let mut missing = 0;
    for hash in hashes {
        match blobs.get_text(&hash) {
            Ok(body) => {
                println!("// {}  {}", name, short_hash(&hash));
                print!("{body}");
                if !body.ends_with('\n') {
                    println!();
                }
            }
            Err(e) => {
                eprintln!("{}  {}: {e}", name, short_hash(&hash));
                missing += 1;
            }
        }
    }
    if missing > 0 {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn usage() -> ExitCode {
    eprintln!("usage: get <namespace.loro> <name>");
    eprintln!("       get <namespace.loro> <blobs/> <name>");
    ExitCode::from(2)
}
