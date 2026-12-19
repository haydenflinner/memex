//! `memex-agentsd` supervised daemon entry point.
//!
//! Supports `--socket PATH`, `--state-dir PATH`, and `--health`.

use std::path::PathBuf;

use memex_agents::accounts::AccountStore;
use memex_agents::auth::GateConfig;
use memex_agents::ipc::{serve_unix, DaemonState};
use memex_agents::protocol::AGENTS_PROTOCOL;

struct CliArgs {
    socket: PathBuf,
    state_dir: PathBuf,
    health: bool,
}

fn default_socket_path() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".memex")
        .join("agents.sock")
}

fn parse_args() -> Result<CliArgs, String> {
    let mut socket = default_socket_path();
    let mut state_dir = AccountStore::default_root();
    let mut health = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--socket" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--socket requires a path".to_owned())?;
                socket = PathBuf::from(val);
            }
            "--state-dir" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--state-dir requires a path".to_owned())?;
                state_dir = PathBuf::from(val);
            }
            "--health" => {
                health = true;
            }
            "--help" | "-h" => {
                println!("memex-agentsd --socket PATH --state-dir PATH [--health]");
                std::process::exit(0);
            }
            other => return Err(format!("unknown flag: {other}")),
        }
    }
    Ok(CliArgs {
        socket,
        state_dir,
        health,
    })
}

#[tokio::main]
async fn main() {
    let cfg = match parse_args() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("memex-agentsd: {e}");
            std::process::exit(2);
        }
    };

    if cfg.health {
        let status = serde_json::json!({
            "ok": true,
            "protocol": AGENTS_PROTOCOL,
            "socket": cfg.socket,
            "state_dir": cfg.state_dir,
        });
        println!("{status}");
        return;
    }

    let accounts = match AccountStore::open(cfg.state_dir.clone()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("memex-agentsd: failed to open account store: {e}");
            std::process::exit(1);
        }
    };

    let root_secret = std::env::var("MEMEX_KEYCARD_SECRET").unwrap_or_default();
    let gate = if root_secret.is_empty() {
        GateConfig::dev_loopback("dev-ephemeral-secret")
    } else {
        GateConfig::strict(root_secret)
    };
    let host_id = std::env::var("MEMEX_HOST_ID").unwrap_or_else(|_| "local-host".into());
    let state = DaemonState::new(host_id, gate, accounts);

    if let Err(e) = serve_unix(state, cfg.socket).await {
        eprintln!("memex-agentsd: ipc server error: {e}");
        std::process::exit(1);
    }
}
