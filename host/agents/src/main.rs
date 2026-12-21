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
use memex_agents::pairing::{PairingManager, DEFAULT_PAIR_TTL_MS, PAIR_PROTOCOL};
use memex_agents::protocol::{now_ms, AGENTS_PROTOCOL};

struct CliArgs {
    socket: PathBuf,
    state_dir: PathBuf,
    http: Option<SocketAddr>,
    http_token: Option<String>,
    live_drivers: bool,
    health: bool,
    pair_qr: bool,
    peer_ticket: Option<String>,
    relay_url: Option<String>,
    pair_ttl_secs: Option<u64>,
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
    let mut pair_qr = false;
    let mut peer_ticket: Option<String> = None;
    let mut relay_url: Option<String> = None;
    let mut pair_ttl_secs: Option<u64> = None;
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
            "--pair-qr" => {
                pair_qr = true;
            }
            "--peer-ticket" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--peer-ticket requires an iroh ticket".to_owned())?;
                peer_ticket = Some(val);
            }
            "--relay-url" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--relay-url requires a URL".to_owned())?;
                relay_url = Some(val);
            }
            "--pair-ttl-secs" => {
                let val = args
                    .next()
                    .ok_or_else(|| "--pair-ttl-secs requires seconds".to_owned())?;
                let secs = val
                    .parse::<u64>()
                    .map_err(|e| format!("invalid --pair-ttl-secs '{val}': {e}"))?;
                pair_ttl_secs = Some(secs);
            }
            "--help" | "-h" => {
                println!(
                    "memex-agentsd --socket PATH --state-dir PATH [--http 127.0.0.1:PORT] [--http-token TOKEN] [--no-live-drivers] [--health] [--pair-qr [--peer-ticket TICKET] [--relay-url URL] [--pair-ttl-secs SECS]]"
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
        pair_qr,
        peer_ticket,
        relay_url,
        pair_ttl_secs,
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

    if cfg.pair_qr {
        let host_id = std::env::var("MEMEX_HOST_ID").unwrap_or_else(|_| "local-host".into());
        let mgr = PairingManager::ephemeral();
        let ttl_ms = cfg
            .pair_ttl_secs
            .map(|s| s.saturating_mul(1_000))
            .unwrap_or(DEFAULT_PAIR_TTL_MS);
        match mgr.mint(
            &host_id,
            cfg.peer_ticket.as_deref(),
            cfg.relay_url.as_deref(),
            Some(ttl_ms),
            now_ms(),
        ) {
            Ok(minted) => {
                let out = serde_json::json!({
                    "ok": true,
                    "protocol": PAIR_PROTOCOL,
                    "uri": minted.uri,
                    "share_url": minted.share_url,
                    "ticket_id": minted.payload.ticket_id,
                    "host_id": minted.payload.host_id,
                    "device_id": minted.payload.device_id,
                    "peer_ticket": minted.payload.peer_ticket,
                    "relay_url": minted.payload.relay_url,
                    "expires_at_ms": minted.payload.expires_at_ms,
                    "secret_commitment": minted.secret_commitment,
                });
                println!("{out}");
                return;
            }
            Err(e) => {
                eprintln!("memex-agentsd: failed to mint QR pairing ticket: {e}");
                std::process::exit(2);
            }
        }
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
