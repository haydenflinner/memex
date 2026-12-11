//! Print the full compile diagnostic for a .mim file.
//! `cargo run -p literate-eval --example err -- file.mim`

use literate_eval::source_from_path;
use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let path = env::args().nth(1).expect("usage: err <file.mim>");
    let src = source_from_path(&path).expect("read source");
    let report = literate_eval::run_source(&src);
    if let Some(e) = report.compile_error {
        println!("{e}");
        return ExitCode::from(1);
    }
    println!("compiled clean");
    ExitCode::SUCCESS
}
