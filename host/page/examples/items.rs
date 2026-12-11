//! Print hashed item pointers on a page.
//! `cargo run -p literate-page --example items -- page.loro [name]`

use literate_page::Page;
use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: items <page.loro> [name]");
        return ExitCode::from(2);
    };
    let name = args.next();
    match Page::load_file(&path) {
        Ok(page) => {
            match name.as_deref() {
                Some(n) => println!("{}", page.item_overlay(n)),
                None => println!("{}", page.items_overlay()),
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}
