//! `memex-agentsd` supervised daemon entry point.
//!
//! Supports `--socket PATH`, `--state-dir PATH`, `--http 127.0.0.1:PORT`,
//! `--http-token TOKEN`, `--no-live-drivers`, and `--health`.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use memex_agents::accounts::AccountStore;
use memex_agents::auth::GateConfig;
use memex_agents::http::serve_http;
use memex_agents::ipc::{serve_unix, DaemonState};
use memex_agents::protocol::AGENTS_PROTOCOL;

struct CliArgs {
    socket: PathBuf,
    state_dir: PathBuf,
    http: Option<SocketAddr>,
    http_token: Option<String>,
    live_drivers: bool,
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
    let mut http: Option<SocketAddr> = None;
    let mut http_token: Option<String> = std::env::var("MEMEX_AGENTS_HTTP_TOKEN")
        .ok()
        .filter(|s| !s.trim().is_empty());
    let mut live_drivers = true;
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
            "--http" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--http requires a loopback host:port".to_owned())?;
                let parsed: SocketAddr = val
                    .parse()
                    .map_err(|e| format!("invalid --http address '{val}': {e}"))?;
                if !parsed.ip().is_loopback() {
                    return Err(format!("--http must bind to loopback, got '{val}'"));
                }
                http = Some(parsed);
            }
            "--http-token" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--http-token requires a token value".to_owned())?;
                http_token = Some(val);
            }
            "--no-live-drivers" => {
                live_drivers = false;
            }
            "--health" => {
                health = true;
            }
            "--help" | "-h" => {
                println!(
                    "memex-agentsd --socket PATH --state-dir PATH [--http 127.0.0.1:PORT] [--http-token TOKEN] [--no-live-drivers] [--health]"
                );
                std::process::exit(0);
            }
            other => return Err(format!("unknown flag: {other}")),
        }
    }
    Ok(CliArgs {
        socket,
        state_dir,
        http,
        http_token,
        live_drivers,
        health,
    })
}

async fn wait_shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut sigterm = signal(SignalKind::terminate()).ok();
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = async {
                if let Some(ref mut s) = sigterm {
                    s.recv().await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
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
            "http": cfg.http.map(|a| a.to_string()),
            "live_drivers": cfg.live_drivers,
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
    let state = if cfg.live_drivers {
        DaemonState::new_live(host_id, gate, accounts)
    } else {
        DaemonState::new(host_id, gate, accounts)
    };

    let ready = serde_json::json!({
        "ok": true,
        "protocol": AGENTS_PROTOCOL,
        "socket": cfg.socket,
        "http": cfg.http.map(|a| format!("http://{a}")),
        "live_drivers": cfg.live_drivers,
    });
    eprintln!("memex-agentsd ready: {ready}");

    let unix_state = Arc::clone(&state);
    let sock_path = cfg.socket.clone();
    let unix_fut = serve_unix(unix_state, sock_path.clone());

    let res = if let Some(http_addr) = cfg.http {
        let http_state = Arc::clone(&state);
        let http_fut = serve_http(http_state, http_addr, cfg.http_token);
        tokio::select! {
            r = unix_fut => r,
            r = http_fut => r,
            _ = wait_shutdown() => Ok(()),
        }
    } else {
        tokio::select! {
            r = unix_fut => r,
            _ = wait_shutdown() => Ok(()),
        }
    };

    state.shutdown_all();
    let _ = std::fs::remove_file(&sock_path);

    if let Err(e) = res {
        eprintln!("memex-agentsd: server error: {e}");
        std::process::exit(1);
    }
}
