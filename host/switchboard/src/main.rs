//! `literate-switchboard <config.json>`: start the edge and run until
//! a signal. Secrets come from the environment (`SWITCHBOARD_*`).

use switchboard::server::{start, Config, Secrets};

#[tokio::main]
async fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: literate-switchboard <config.json>");
        std::process::exit(2);
    };
    let cfg: Config = match std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|s| serde_json::from_str(&s).map_err(|e| e.to_string()))
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{path}: {e}");
            std::process::exit(2);
        }
    };
    let secrets = Secrets::from_env();
    if secrets.hook.is_empty() {
        eprintln!("switchboard: SWITCHBOARD_HOOK_SECRET is not set, so /hook takes nothing");
    }
    match start(cfg, secrets).await {
        Ok(edge) => {
            println!(
                "switchboard: rules {} · listening on {}",
                switchboard::rules_hash(),
                edge.addr
            );
            let _ = tokio::signal::ctrl_c().await;
            edge.stop();
        }
        Err(e) => {
            eprintln!("switchboard: {e}");
            std::process::exit(1);
        }
    }
}
