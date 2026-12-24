fn main() {
    let page = literate_eval::shipped::find("spline-lab").expect("spline-lab");
    let src = literate_eval::shipped::splice_file(&page).unwrap();
    let rep = literate_eval::run_source(&src);
    println!("{}", rep.compile_error.clone().unwrap_or_else(|| rep.summary()));
    if let Some(e) = &rep.top_level_error { println!("top: {e}"); }
    println!("checks: {}/{}", rep.check_count() - rep.failed(), rep.check_count());
}
