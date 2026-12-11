//! Remove a name from the namespace. Blobs stay on disk.
//! `cargo run -p literate-store --example unbind -- ns.loro square`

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
    let mut ns = match Namespace::load_file(&path) {
        Ok(ns) => ns,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    match ns.unbind(&name) {
        Ok(true) => {}
        Ok(false) => {
            eprintln!("{name}: not bound");
            return ExitCode::from(1);
        }
        Err(e) => {
            eprintln!("unbind: {e}");
            return ExitCode::from(1);
        }
    }
    if let Err(e) = ns.save_file(&path) {
        eprintln!("{e}");
        return ExitCode::from(1);
    }
    println!("unbound {name}");
    ExitCode::SUCCESS
}

fn usage() -> ExitCode {
    eprintln!("usage: unbind <namespace.loro> <name>");
    ExitCode::from(2)
}
