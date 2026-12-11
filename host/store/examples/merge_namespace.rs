//! Merge two namespace files. Usage:
//! `cargo run -p literate-store --example merge_namespace -- a.loro b.loro out.loro`

use literate_store::{BlobDir, Namespace};
use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(a_path) = args.next() else {
        eprintln!("usage: merge <a.loro> <b.loro> [out.loro]");
        return ExitCode::from(2);
    };
    let Some(b_path) = args.next() else {
        eprintln!("usage: merge <a.loro> <b.loro> [out.loro]");
        return ExitCode::from(2);
    };
    let out = args.next().unwrap_or_else(|| a_path.clone());

    let mut a = match Namespace::load_file(&a_path) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let mut b = match Namespace::load_file(&b_path) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    if let Err(e) = a.merge(&mut b) {
        eprintln!("merge: {e}");
        return ExitCode::from(1);
    }
    if let Err(e) = a.save_file(&out) {
        eprintln!("{e}");
        return ExitCode::from(1);
    }
    let dst = BlobDir::beside_or_create(&out);
    let mut copied = 0;
    if let Some(src) = BlobDir::beside(&a_path) {
        copied += dst.copy_missing_from(&src);
    }
    if let Some(src) = BlobDir::beside(&b_path) {
        copied += dst.copy_missing_from(&src);
    }
    let blobs = if copied == 0 {
        String::new()
    } else {
        format!("  {copied} blob(s)")
    };
    let names = a.conflict_names();
    if names.is_empty() {
        println!("wrote {out}{blobs}");
    } else {
        println!(
            "wrote {out} with {} name conflict(s): {}{blobs}",
            names.len(),
            names.join(", ")
        );
    }
    ExitCode::SUCCESS
}
