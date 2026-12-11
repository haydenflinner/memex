//! Print counts for a page, namespace, or workspace Loro file.
//! `cargo run -p literate-store --example counts -- file.loro`

use literate_page::{Page, KIND as PAGE_KIND};
use literate_store::{
    namespace_counts_overlay, BlobDir, Namespace, Workspace, NAMESPACE_KIND, WORKSPACE_KIND,
};
use std::env;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let Some(path) = env::args().nth(1) else {
        eprintln!("usage: counts <file.loro>");
        return ExitCode::from(2);
    };
    match counts(&path) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}

fn counts(path: &str) -> Result<String, String> {
    match Page::peek_kind_file(path).as_deref() {
        Some(NAMESPACE_KIND) => {
            let ns = Namespace::load_file(path).map_err(|e| e.to_string())?;
            Ok(match BlobDir::beside(Path::new(path)) {
                Some(blobs) => namespace_counts_overlay(&ns, &blobs),
                None => ns.counts_overlay(),
            })
        }
        Some(WORKSPACE_KIND) => {
            let ws = Workspace::load_file(path).map_err(|e| e.to_string())?;
            Ok(ws.counts_overlay())
        }
        Some(PAGE_KIND) => {
            let page = Page::load_file(path).map_err(|e| e.to_string())?;
            Ok(page.counts_overlay())
        }
        Some(kind) => Err(format!("{path}: unknown kind {kind}")),
        None => Err(format!("{path}: not a Loro document with a kind field")),
    }
}
