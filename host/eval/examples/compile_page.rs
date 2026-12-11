fn main() {
    let own = std::fs::read_to_string("web/games/spline-lab.lina").unwrap();
    let root = std::path::PathBuf::from("web");
    let mut by_stem = std::collections::HashMap::new();
    for dir in ["games", "lessons"] {
        for e in std::fs::read_dir(root.join(dir)).unwrap().flatten() {
            let p = e.path();
            if p.extension().is_some_and(|e| e == "mimas") {
                by_stem.insert(
                    p.file_stem().unwrap().to_string_lossy().to_lowercase(),
                    std::fs::read_to_string(&p).unwrap(),
                );
            }
        }
    }
    let src = literate_eval::splice_includes(&own, |n| by_stem.get(&n.to_lowercase()).cloned()).unwrap();
    let rep = literate_eval::run_source(&src);
    println!("{}", rep.compile_error.clone().unwrap_or_else(|| rep.summary()));
    if let Some(e) = &rep.top_level_error { println!("top: {e}"); }
    println!("checks: {}/{}", rep.check_count() - rep.failed(), rep.check_count());
}
