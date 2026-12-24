// Compile the artist-first-run program stages natively:
//   cargo run -p literate-eval --example filmcheck -- ../../film/artist-first-run/prog0-sparse.lina ...
fn main() {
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
        let src = literate_eval::splice_includes(&own, literate_eval::shipped::resolver_from(std::path::Path::new(&f))).unwrap();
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
