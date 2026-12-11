//! Print `kind` of a saved document (Loro).
//! `cargo run -p literate-page --example kind -- file.loro`

use literate_page::Page;
use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(path) = env::args().nth(1) else {
        eprintln!("usage: kind <file.loro>");
        return ExitCode::from(2);
    };
    match Page::peek_kind_file(&path) {
        Some(kind) => {
            println!("{kind}");
            ExitCode::SUCCESS
        }
        None => {
            eprintln!("{path}: not a document with a kind field");
            ExitCode::from(1)
        }
    }
}
