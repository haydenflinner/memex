use std::env;

fn arg(flag: &str) -> Option<String> {
    let argv: Vec<String> = env::args().collect();
    argv.iter().position(|a| a == flag).and_then(|i| argv.get(i + 1)).cloned()
}

#[tokio::main]
async fn main() {
    if env::args().any(|a| a == "--help" || a == "-h") {
        println!("usage: literate-ttyd [--port N] --token TOKEN\n\nLoopback PTY bridge for Nina tty cards. The vite dev proxy injects the token; never print it into page data.");
        return;
    }
    let port = arg("--port").or_else(|| env::var("NINA_TTY_PORT").ok()).and_then(|s| s.parse().ok()).unwrap_or(0);
    let token = arg("--token").or_else(|| env::var("NINA_TTY_TOKEN").ok()).unwrap_or_default();
    if token.len() < 16 {
        eprintln!("literate-ttyd: --token (or NINA_TTY_TOKEN) must be at least 16 characters");
        std::process::exit(2);
    }
    let port = literate_tty::server::serve(port, token).await.unwrap_or_else(|e| {
        eprintln!("literate-ttyd: serve: {e}");
        std::process::exit(1);
    });
    eprintln!("[ttyd] serve returned on :{port}");
}
