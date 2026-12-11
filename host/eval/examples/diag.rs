// quick diagnostic driver: compile then run main() if present
fn main() {
    let src = std::fs::read_to_string(std::env::args().nth(1).unwrap()).unwrap();
    match lina::vm::Vm::compile(&src, |api| {
        lina::library::std(api);
        literate_eval::game::install(api);
    }) {
        Ok(mut vm) => {
            println!("compiled");
            if std::env::args().nth(2).is_some_and(|a| a == "-r") {
                match vm.call_fn_result("main") {
                    Ok(v) => println!("main() = {v:?}"),
                    Err(e) => println!("runtime: {e}"),
                }
            }
        }
        Err(e) => println!("{e:?}"),
    }
}
