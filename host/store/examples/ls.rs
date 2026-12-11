//! Print the namespace overlay.
//! `cargo run -p literate-store --example ls -- ns.loro [name]`
//!
//! If `blobs/` sits next to the namespace file, missing and orphan hashes
//! are listed under the bindings.

use literate_store::{namespace_disk_overlay, BlobDir, Namespace};
use std::env;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: ls <namespace.loro> [name]");
        return ExitCode::from(2);
    };
    let name = args.next();
    match Namespace::load_file(&path) {
        Ok(ns) => {
            println!("{}", overlay(&ns, &path, name.as_deref()));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}

fn overlay(ns: &Namespace, path: &str, name: Option<&str>) -> String {
    if let Some(n) = name {
        return ns.binding_overlay(n);
    }
    if let Some(blobs) = BlobDir::beside(Path::new(path)) {
        if let Ok(text) = namespace_disk_overlay(ns, &blobs) {
            return text;
        }
    }
    ns.overlay()
}
