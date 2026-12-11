fn main() {
    let src = "use game;\nuse host;\nhost::say(\"hi\");\n";
    match literate_eval::game::Game::compile(src) {
        Ok(_) => println!("OK"),
        Err(e) => println!("ERR {e}"),
    }
    let src2 = "use game;\nhost::say(\"hi\");\n";
    match literate_eval::game::Game::compile(src2) {
        Ok(_) => println!("OK2"),
        Err(e) => println!("ERR2 {e}"),
    }
}
