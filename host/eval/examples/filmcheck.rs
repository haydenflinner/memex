// Compile the artist-first-run program stages natively:
//   cargo run -p literate-eval --example filmcheck -- ../../film/artist-first-run/prog0-sparse.mimas ...
use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().is_some_and(|e| e == "mimas") {
            out.push(p);
        }
    }
}

fn main() {
    let root = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../web"));
    let mut by_stem: HashMap<String, String> = HashMap::new();
    for dir in ["games", "lessons", "evalworld"] {
        let d = root.join(dir);
        if d.is_dir() {
            let mut ps = Vec::new();
            walk(&d, &mut ps);
            for p in ps {
                by_stem
                    .entry(p.file_stem().unwrap().to_string_lossy().to_lowercase())
                    .or_insert_with(|| std::fs::read_to_string(p).unwrap());
            }
        }
    }
    let mut bad = false;
    for f in std::env::args().skip(1) {
        let own = std::fs::read_to_string(&f).unwrap();
        // `page.X` names sprite cards, which only the app plants — stub
        // the four handles the film programs draw, like the host's own
        // card_handles test does.
        let own = format!(
            "struct Page {{ hero: Sprite, ball: Sprite, rival: Sprite, court: Sprite }}\n\
             let page = Page {{ hero = Sprite {{ name = \"hero\" }}, ball = Sprite {{ name = \"ball\" }}, rival = Sprite {{ name = \"rival\" }}, court = Sprite {{ name = \"court\" }} }}\n\
             {own}"
        );
        let src = literate_eval::splice_includes(&own, |n| by_stem.get(&n.to_lowercase()).cloned()).unwrap();
        let rep = literate_eval::run_source(&src);
        if let Some(e) = &rep.compile_error {
            bad = true;
            println!("{f}: COMPILE-FAIL\n{e}");
        } else if let Some(e) = &rep.top_level_error {
            bad = true;
            println!("{f}: RUNTIME-FAIL {e}");
        } else {
            println!("{f}: ok ({} checks, {} failed)", rep.check_count(), rep.failed());
        }
    }
    std::process::exit(bad as i32);
}
