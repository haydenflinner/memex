//! Resolve a name conflict. Usage:
//! `cargo run -p literate-store --example resolve -- ns.loro NAME HASH`

use literate_store::Namespace;
use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(path) = args.next() else {
        return usage();
    };
    let Some(name) = args.next() else {
        return usage();
    };
    let Some(hash) = args.next() else {
        return usage();
    };

    let mut ns = match Namespace::load_file(&path) {
        Ok(ns) => ns,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    if let Err(e) = ns.resolve(&name, &hash) {
        eprintln!("resolve: {e}");
        return ExitCode::from(1);
    }
    if let Err(e) = ns.save_file(&path) {
        eprintln!("{e}");
        return ExitCode::from(1);
    }
    match ns.binding(&name) {
        Ok(b) => println!("{} -> {}", b.name, b.hashes.join(" ")),
        Err(e) => println!("resolved {name} ({e})"),
    }
    ExitCode::SUCCESS
}

fn usage() -> ExitCode {
    eprintln!("usage: resolve <namespace.loro> <name> <hash>");
    ExitCode::from(2)
}
