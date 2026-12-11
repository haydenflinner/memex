//! Hash top-level functions from a `.mim` into blobs and a namespace.
//! `cargo run -p literate-store --example publish -- page.mim namespace.loro [blobs/] [name]`

use literate_page::Page;
use literate_store::{publish, publish_named, BlobDir, Namespace};
use std::env;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(src_path) = args.next() else {
        return usage();
    };
    let Some(ns_path) = args.next() else {
        return usage();
    };
    let third = args.next();
    let fourth = args.next();
    let (blobs, only) = blobs_and_name(&ns_path, third, fourth);

    let src = match Page::source_from_path(&src_path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let mut ns = if Path::new(&ns_path).exists() {
        match Namespace::load_file(&ns_path) {
            Ok(ns) => ns,
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::from(1);
            }
        }
    } else {
        match Namespace::new() {
            Ok(ns) => ns,
            Err(e) => {
                eprintln!("namespace: {e}");
                return ExitCode::from(1);
            }
        }
    };
    let report = match only.as_deref() {
        Some(name) => publish_named(&src, name, &mut ns, &blobs),
        None => publish(&src, &mut ns, &blobs),
    };
    let report = match report {
        Ok(r) => r,
        Err(e) => {
            eprintln!("publish: {e}");
            return ExitCode::from(1);
        }
    };
    if let Err(e) = ns.save_file(&ns_path) {
        eprintln!("{ns_path}: {e}");
        return ExitCode::from(1);
    }
    println!("{}", report.overlay());
    ExitCode::SUCCESS
}

fn blobs_and_name(
    ns_path: &str,
    third: Option<String>,
    fourth: Option<String>,
) -> (BlobDir, Option<String>) {
    match (third, fourth) {
        (Some(dir), name) if looks_like_dir(&dir) => (BlobDir::new(dir), name),
        (name, None) => (BlobDir::beside_or_create(Path::new(ns_path)), name),
        (Some(dir), name) => (BlobDir::new(dir), name),
        (None, _) => (BlobDir::beside_or_create(Path::new(ns_path)), None),
    }
}

fn looks_like_dir(s: &str) -> bool {
    s.contains('/') || s.contains('\\') || s == "blobs" || Path::new(s).is_dir()
}

fn usage() -> ExitCode {
    eprintln!("usage: publish <file.mim|page.loro> <namespace.loro> [blobs/] [name]");
    ExitCode::from(2)
}
