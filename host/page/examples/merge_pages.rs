//! Merge two literate page files. Usage:
//! `cargo run -p literate-page --example merge_pages -- a.loro b.loro out.loro`

use literate_page::Page;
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

    let mut a = match Page::load_file(&a_path) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    };
    let mut b = match Page::load_file(&b_path) {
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
    println!("wrote {out}");
    ExitCode::SUCCESS
}
