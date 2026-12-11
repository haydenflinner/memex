fn main() {
    // /tmp/min.mimas is the already-spliced mangled source the fuzzer printed.
    let src = std::fs::read_to_string("/tmp/min.lina").unwrap();
    let r = std::panic::catch_unwind(|| {
        match lina::vm::Vm::compile(&src, |api| {
            lina::library::std(api);
            literate_eval::game::install(api);
        }) {
            Ok(mut vm) => {
                vm.set_op_budget(2_000_000);
                let _ = vm.run();
                for name in vm.tests().to_vec() {
                    vm.set_op_budget(2_000_000);
                    let _ = vm.call_fn_result(&name);
                }
                "compiled".to_string()
            }
            Err(e) => format!("err: {}", e.to_string().lines().next().unwrap_or("")),
        }
    });
    match r {
        Ok(s) => println!("{s}"),
        Err(_) => println!("PANIC"),
    }
}
