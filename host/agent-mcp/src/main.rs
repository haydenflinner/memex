//! literate-agent-mcp [--port N] — the live-app agent bridge. `--port 0`
//! binds a free port; the `:N bound — serving as bridge` line names it.
//!
//!   app:  open http://localhost:5173/?agent=4311
//!   mcp:  agent-mcp            (stdio)
//!
//! A second instance on a held port becomes a stdio proxy: it forwards
//! tool calls to the bound bridge's /agent/issue and promotes to the
//! bridge when the holder dies — agent-mcp.ts's tryBind/proxy split.

use literate_agent_mcp::auth::{Auth, KEY_ENV};
use literate_agent_mcp::inspect::get_json;
use literate_agent_mcp::mcp::{self, Mcp};
use literate_agent_mcp::state::Bridge;
use std::sync::Arc;
use tokio::net::TcpListener;

fn arg(flag: &str) -> Option<String> {
    let argv: Vec<String> = std::env::args().collect();
    argv.iter().position(|a| a == flag).and_then(|i| argv.get(i + 1)).cloned()
}

/// What `--help` prints. An unknown flag prints it too, on stderr, and
/// exits 2: any flag this binary does not know must not fall through to
/// a server on 4311, the production pin port.
// r[impl app.agent-mcp.help]
const USAGE: &str = "usage: literate-agent-mcp [--port N] [--dev-no-auth]

The live-app agent bridge. It serves the /agent HTTP surface on
127.0.0.1:N and speaks MCP (JSON-RPC, one message per line) on stdio.
The app attaches from http://localhost:5173/?agent=N.

  --port N       port to serve (default: $NINA_AGENT_PORT, else 4311, the
                 production pin; use 0 for a free port, a test bridge
                 must not meet another checkout's bridge)
  --dev-no-auth  serve without keycards: local development and tests
                 only (the same as MEMEX_DEV_NO_AUTH=1)
  -h, --help     print this and exit

Every caller shows a keycard, minted with `tools/memex key mint`. An
MCP client sets MEMEX_KEY in this process's environment. An HTTP caller
sends `authorization: Bearer <key>`. The bridge verifies the key against
$MEMEX_KEYCARDS_DIR (default ~/.memex/keycards) and refuses an op the
key's scope or powers do not cover.

A second instance on a held port becomes a stdio proxy: it forwards
tool calls to the bound bridge's /agent/issue and takes the port over
when the holder dies.
";

/// `Some(exit code)` when the arguments ask for usage or carry a flag
/// this binary does not take; `None` to serve.
fn usage_exit(argv: &[String]) -> Option<i32> {
    let mut i = 1;
    while i < argv.len() {
        match argv[i].as_str() {
            "-h" | "--help" | "help" => {
                print!("{USAGE}");
                return Some(0);
            }
            "--port" => i += 2,
            "--dev-no-auth" => i += 1,
            other => {
                eprintln!("literate-agent-mcp: unknown argument {other:?}\n\n{USAGE}");
                return Some(2);
            }
        }
    }
    None
}

/// Try to bind :PORT. `false` while another process holds it.
async fn try_bind(port: u16) -> Option<TcpListener> {
    TcpListener::bind(("127.0.0.1", port)).await.ok()
}

async fn holder_line(port: u16) -> String {
    let h = get_json(&format!("http://127.0.0.1:{port}/agent/health"), 3_000).await.ok();
    Mcp::holder_line(h.as_ref())
}

#[tokio::main]
async fn main() {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|s| s == "sso") {
        match literate_agent_mcp::sso::admin(&args[1..]) {
            Ok(v) => println!("{v:#}"),
            Err(e) => { eprintln!("SSO administration failed ({e})"); std::process::exit(1); }
        }
        return;
    }
    let argv: Vec<String> = std::env::args().collect();
    if let Some(code) = usage_exit(&argv) {
        std::process::exit(code);
    }
    let port: u16 = arg("--port")
        .or_else(|| std::env::var("NINA_AGENT_PORT").ok())
        .and_then(|s| s.parse().ok())
        .unwrap_or(literate_agent_mcp::DEFAULT_PORT);
    let auth = Auth::from_env(argv.iter().any(|a| a == "--dev-no-auth"));
    let key = std::env::var(KEY_ENV).ok();

    match try_bind(port).await {
        Some(listener) => {
            // `--port 0` takes a free port (a test bridge must not meet
            // another checkout's bridge on a fixed one); the hints name
            // the port it got.
            let port = listener.local_addr().map(|a| a.port()).unwrap_or(port);
            // Serving as the bridge: MCP stdio AND the httpd share the
            // one Bridge state. Stdio is a task, not main's future:
            // agent-mcp.ts ran the line loop off to the side, and a
            // bridge under nohup (the society bodies) serves the port
            // after stdin's EOF. Exiting on EOF would kill the body.
            let bridge = Bridge::new(port);
            let mcp = Arc::new(Mcp::new(Some(bridge.clone()), port, auth.clone(), key));
            tokio::spawn(mcp::run(mcp));
            if let Err(e) = literate_agent_mcp::serve(listener, bridge, auth).await {
                eprintln!("[agent-mcp] serve: {e}");
            }
        }
        None => {
            eprintln!(
                "[agent-mcp] :{port} already served — stdio proxy mode (holder: {})",
                holder_line(port).await
            );
            // Proxy: MCP calls forward over /agent/issue. A dead holder
            // promotes us to the bridge — this loop watches for it, and
            // issue_op promotes on a refused conn itself.
            let mcp = Arc::new(Mcp::new(None, port, auth, key));
            {
                let mcp = mcp.clone();
                tokio::spawn(async move {
                    loop {
                        if get_json(&format!("http://127.0.0.1:{port}/agent/health"), 2_000)
                            .await
                            .is_err()
                        {
                            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                            if mcp.try_promote().await {
                                return;
                            }
                        }
                        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    }
                });
            }
            mcp::run(mcp).await;
            // The client (or nohup's /dev/null) closed stdio. A proxy
            // is a parked backup bridge: stay alive for the promotion
            // watch, same as agent-mcp.ts.
            std::future::pending::<()>().await;
        }
    }
}
