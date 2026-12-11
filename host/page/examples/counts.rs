//! Print page counts.
//! `cargo run -p literate-page --example counts -- page.loro`

use literate_page::Page;
use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: counts <page.loro>");
        return ExitCode::from(2);
    };
    match Page::load_file(&path) {
        Ok(page) => {
            println!("{}", page.counts_overlay());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(1);
        }
    }
}
