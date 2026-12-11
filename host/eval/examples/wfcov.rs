use literate_eval::coverage;
use literate_eval::wgame::WasmGame;
fn read_game(name: &str) -> Option<String> {
    for dir in ["games", "lessons", "story", "mel"] {
        let p = format!("{}/../web/{dir}/{name}.lina", env!("CARGO_MANIFEST_DIR"));
        if let Ok(s) = std::fs::read_to_string(&p) {
            return Some(s);
        }
    }
    None
}
fn main() {
    let game = std::env::args().nth(1).unwrap_or("racer".into());
    let own = read_game(&game).unwrap();
    let spliced = literate_eval::splice_includes(&own, |inc| read_game(inc)).unwrap();
    let plan = coverage::instrument(&spliced, None).unwrap();
    match WasmGame::compile_cov(&plan) {
        Ok(_) => println!("OK"),
        Err(e) => println!("FAIL:\n{e}"),
    }
}
