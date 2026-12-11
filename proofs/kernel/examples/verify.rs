//! Command-line verification of a `.mm` database against this kernel.
//!
//! `cargo run --example verify -- path/to/file.mm [theorem-label]` exits 0
//! when the database parses and verifies, and when the optional label names
//! a theorem in it. Used by the proof-artifact pipelines that generate
//! Metamath for Nina pages; the wasm entry points expose the same checks to
//! a browser.
use nina_proof_kernel::Database;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: verify <file.mm> [theorem-label]");
        std::process::exit(64);
    };
    let source = match std::fs::read_to_string(&path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("{path}: {error}");
            std::process::exit(66);
        }
    };
    match Database::parse(&source) {
        Ok(database) => {
            println!("{path}: verified, {} statements", database.statement_count());
            if let Some(label) = args.next() {
                match database.theorem(&label) {
                    Some(conclusion) => println!("theorem {label}: {}", conclusion.join(" ")),
                    None => {
                        eprintln!("{path}: no theorem `{label}`");
                        std::process::exit(3);
                    }
                }
            }
        }
        Err(error) => {
            eprintln!("{path}: {error}");
            std::process::exit(2);
        }
    }
}
