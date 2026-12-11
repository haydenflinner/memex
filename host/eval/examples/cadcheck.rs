fn main() {
    let src = std::fs::read_to_string("/Users/wow/code/dsa/host/web/lessons/cad.lina").unwrap();
    let rep = literate_eval::run_source(&src);
    if let Some(e) = &rep.compile_error { println!("COMPILE:\n{e}"); }
    for r in &rep.results { if !r.ok { println!("FAIL: {}", r.message); } }
    println!("done ({} results)", rep.results.len());
}
