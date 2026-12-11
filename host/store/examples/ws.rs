//! Print the workspace map.
//! `cargo run -p literate-store --example ws -- workspace.loro [current-file]`

use literate_store::Workspace;
use std::env;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("usage: ws <workspace.loro> [current-file]");
        return ExitCode::from(2);
    };
    let current = args.next().unwrap_or_default();
    match Workspace::load_file(&path) {
        Ok(ws) => {
            println!("{}", ws.overlay(&current));
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}
