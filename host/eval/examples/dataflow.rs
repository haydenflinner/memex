//! Print a function's straight-line dataflow overlay.
//! `cargo run -p literate-eval --example dataflow -- file.mim square`

use literate_eval::{dataflow_with_counts, source_from_path};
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
    let src = match source_from_path(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{path}: {e}");
            return ExitCode::from(1);
        }
    };
    match dataflow_with_counts(&src, &name) {
        Ok((text, counts)) => {
            println!("{counts}\n\n{text}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{name}: {e}");
            ExitCode::from(1)
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("usage: dataflow <file.mim|page.loro> <name>");
    ExitCode::from(2)
}
