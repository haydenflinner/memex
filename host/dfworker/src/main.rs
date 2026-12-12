//! memex-df command dispatch. One JSON object on stdout, logs on stderr.

use memex_dfworker::Fail;

fn main() {
    let code = match run() {
        Ok(()) => 0,
        Err(f) => {
            println!("{}", serde_json::json!({"error": f.kind, "detail": f.msg}));
            eprintln!("memex-df: {}", f.msg);
            f.code
        }
    };
    std::process::exit(code);
}

fn run() -> memex_dfworker::R<()> {
    let mut args = std::env::args_os();
    args.next();
    let cmd = args.next().ok_or_else(|| Fail::usage("expected a command (version, list, plan, exec, hash, info, window, ask, sql, gen, worker, distributed)"))?;
    let cmd = cmd.to_str().ok_or_else(|| Fail::usage("command is not utf-8"))?.to_string();
    let rest: Vec<std::ffi::OsString> = args.collect();
    match cmd.as_str() {
        "version" => memex_dfworker::cli::cmd_version(&rest),
        "list" => memex_dfworker::list::cmd_list(&rest),
        "plan" => memex_dfworker::plan::cmd_plan(&rest),
        "exec" => memex_dfworker::exec::cmd_exec(&rest),
        "hash" => memex_dfworker::hash::cmd_hash(&rest),
        "info" => memex_dfworker::info::cmd_info(&rest),
        "window" => memex_dfworker::window::cmd_window(&rest),
        "ask" => memex_dfworker::ask::cmd_ask(&rest),
        "sql" => memex_dfworker::sql::cmd_sql(&rest),
        "gen" => memex_dfworker::gen::cmd_gen(&rest),
        "worker" => memex_dfworker::distributed::cmd_worker(&rest),
        "distributed" => memex_dfworker::distributed::cmd_distributed(&rest),
        "--help" | "-h" | "help" => {
            eprintln!("memex-df <command>: version list plan exec hash info window ask sql gen worker distributed");
            Ok(())
        }
        _ => Err(Fail::usage(format!("unknown command `{cmd}`"))),
    }
}
