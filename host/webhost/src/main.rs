//! `literate-webhost`: serve a Nina page + ejected static site on embedded Laravel for Rust.
//!
//! Usage:
//!   literate-webhost [--bind 127.0.0.1:8088] [--assets vannevar/dist]
//!                    [--db ./webhost.sqlite] [--page path/to/site.mimas]
//!                    [--tls self-signed] [--tls-san host.local]
//!                    [--tls-cert cert.pem --tls-key key.pem]
//!                    [--ro-mount name=/path/to/db.sqlite[:tbl1,tbl2]]
//!                    [--storage-dir ./storage]
//!
//! Environment:
//!   SALT / WEBHOST_SALT     Secret salt for daily IP-hash rate limiting
//!   FORM_TO / FORM_FROM     Owner notification recipient and sender addresses
//!   MAIL_MAILER             Laravel mailer (`log`, `resend`, `ses`; default `log`)
//!   WEBHOST_KEYCARD_SECRET  Account secret that signs admin keycards; turns on `/_admin`
//!   WEBHOST_KEYCARD_REVOKED Comma-separated keycard ids the owner revoked
//!   NINA_BRIDGE_URL         Optional `thin` bridge base URL for page write-back
//!   NINA_BRIDGE_TOKEN       Bearer token for the `thin` bridge
//!   NINA_WAITLIST_PAGE      Target Nina page name for waitlist `table_append`
//!   NINA_WAITLIST_CARD      Target `data` card ID on that page

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use webhost::{
    BridgeConfig, FedIdentity, MailConfig, RoMountConfig, TlsConfig, WebHost, WebHostConfig,
    DEFAULT_CALL_BUDGET, VANNEVAR_SITE_MIMAS,
};

#[tokio::main]
async fn main() {
    if std::env::args().nth(1).as_deref() == Some("x402") {
        if let Err(e) = webhost::x402::command(std::env::args().skip(2).collect()).await {
            eprintln!("x402: {e}");
            std::process::exit(1);
        }
        return;
    }
    let mut bind: SocketAddr = "127.0.0.1:8088".parse().expect("valid default bind");
    let mut assets_dir: Option<PathBuf> = None;
    let mut sqlite_path = ":memory:".to_owned();
    let mut page_path: Option<PathBuf> = None;
    let mut fed_host: Option<String> = None;
    let mut fed_name: Option<String> = None;
    let mut fed_url: Option<String> = None;
    let mut tls_mode: Option<String> = None;
    let mut tls_sans: Vec<String> = Vec::new();
    let mut tls_cert: Option<PathBuf> = None;
    let mut tls_key: Option<PathBuf> = None;
    let mut storage_dir: Option<PathBuf> = None;
    let mut ro_mounts: Vec<RoMountConfig> = Vec::new();

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bind" => {
                let raw = args.next().unwrap_or_else(|| usage_exit("missing --bind value"));
                bind = raw.parse().unwrap_or_else(|e| usage_exit(&format!("invalid --bind: {e}")));
            }
            "--assets" => {
                let raw = args.next().unwrap_or_else(|| usage_exit("missing --assets value"));
                assets_dir = Some(PathBuf::from(raw));
            }
            "--db" => {
                sqlite_path = args.next().unwrap_or_else(|| usage_exit("missing --db value"));
            }
            "--page" => {
                let raw = args.next().unwrap_or_else(|| usage_exit("missing --page value"));
                page_path = Some(PathBuf::from(raw));
            }
            "--fed-host" => {
                fed_host = Some(args.next().unwrap_or_else(|| usage_exit("missing --fed-host value")));
            }
            "--fed-name" => {
                fed_name = Some(args.next().unwrap_or_else(|| usage_exit("missing --fed-name value")));
            }
            "--fed-url" => {
                fed_url = Some(args.next().unwrap_or_else(|| usage_exit("missing --fed-url value")));
            }
            "--tls" => {
                tls_mode = Some(args.next().unwrap_or_else(|| usage_exit("missing --tls value")));
            }
            "--tls-san" => {
                tls_sans.push(args.next().unwrap_or_else(|| usage_exit("missing --tls-san value")));
            }
            "--tls-cert" => {
                tls_cert = Some(PathBuf::from(
                    args.next().unwrap_or_else(|| usage_exit("missing --tls-cert value")),
                ));
            }
            "--tls-key" => {
                tls_key = Some(PathBuf::from(
                    args.next().unwrap_or_else(|| usage_exit("missing --tls-key value")),
                ));
            }
            "--storage-dir" => {
                storage_dir = Some(PathBuf::from(
                    args.next()
                        .unwrap_or_else(|| usage_exit("missing --storage-dir value")),
                ));
            }
            "--ro-mount" => {
                let spec = args.next().unwrap_or_else(|| usage_exit("missing --ro-mount value"));
                let (name, rest) = spec
                    .split_once('=')
                    .unwrap_or_else(|| usage_exit("invalid --ro-mount (expected name=path[:tbl1,tbl2])"));
                let (path_str, tables_opt) = match rest.rsplit_once(':') {
                    Some((p, t)) if !p.is_empty() && !t.contains('/') => (p, Some(t)),
                    _ => (rest, None),
                };
                let mut m = RoMountConfig::new(name, path_str);
                if let Some(tbls) = tables_opt {
                    m = m.with_allowed_tables(tbls.split(',').map(str::trim).filter(|s| !s.is_empty()));
                }
                ro_mounts.push(m);
            }
            "-h" | "--help" => {
                println!(
                    "usage: literate-webhost [--bind 127.0.0.1:8088] [--assets DIR] [--db SQLITE] [--page FILE.mimas] [--tls self-signed | --tls-cert PEM --tls-key PEM] [--tls-san HOST] [--ro-mount NAME=PATH[:T1,T2]] [--fed-host HOST] [--fed-name NAME] [--fed-url URL]"
                );
                return;
            }
            other => usage_exit(&format!("unknown argument: {other}")),
        }
    }

    let tls_cfg: Option<TlsConfig> = match (tls_mode.as_deref(), tls_cert, tls_key) {
        (Some("self-signed"), None, None) => Some(TlsConfig::self_signed_with_sans(tls_sans)),
        (Some(other), _, _) => usage_exit(&format!("unsupported --tls mode `{other}` (use `self-signed`)")),
        (None, Some(cert_path), Some(key_path)) => Some(TlsConfig::PemFiles {
            cert_path,
            key_path,
        }),
        (None, Some(_), None) | (None, None, Some(_)) => {
            usage_exit("--tls-cert and --tls-key must be provided together")
        }
        (None, None, None) => None,
    };
    let scheme = if tls_cfg.is_some() { "https" } else { "http" };

    let page_source = match &page_path {
        Some(p) => std::fs::read_to_string(p).unwrap_or_else(|e| {
            eprintln!("failed to read {}: {e}", p.display());
            std::process::exit(2);
        }),
        None => VANNEVAR_SITE_MIMAS.to_owned(),
    };

    let rate_limit_salt = std::env::var("WEBHOST_SALT")
        .or_else(|_| std::env::var("SALT"))
        .ok()
        .filter(|s| !s.is_empty());

    let mail = MailConfig {
        mailer: std::env::var("MAIL_MAILER").ok().filter(|s| !s.is_empty()),
        form_to: std::env::var("FORM_TO").ok().filter(|s| !s.is_empty()),
        form_from: std::env::var("FORM_FROM").ok().filter(|s| !s.is_empty()),
    };

    let bridge = match (
        std::env::var("NINA_BRIDGE_URL").ok().filter(|s| !s.is_empty()),
        std::env::var("NINA_BRIDGE_TOKEN").ok().filter(|s| !s.is_empty()),
    ) {
        (Some(url), Some(token)) => Some(BridgeConfig {
            url,
            token,
            waitlist_page: std::env::var("NINA_WAITLIST_PAGE").ok().filter(|s| !s.is_empty()),
            waitlist_card: std::env::var("NINA_WAITLIST_CARD").ok().filter(|s| !s.is_empty()),
        }),
        _ => None,
    };

    let federation = fed_host.map(|host| {
        let display = fed_name.clone().unwrap_or_else(|| host.clone());
        let base_url = fed_url.clone().unwrap_or_else(|| format!("{scheme}://{bind}"));
        if let Ok(hex_seed) = std::env::var("WEBHOST_FED_KEY_HEX") {
            let bytes = webhost::federation::hex_decode(hex_seed.trim()).unwrap_or_else(|e| {
                eprintln!("invalid WEBHOST_FED_KEY_HEX: {e}");
                std::process::exit(2);
            });
            let seed: [u8; 32] = bytes.try_into().unwrap_or_else(|_| {
                eprintln!("WEBHOST_FED_KEY_HEX must decode to 32 bytes");
                std::process::exit(2);
            });
            FedIdentity::from_seed(host, display, base_url, seed)
        } else {
            FedIdentity::generate(host, display, base_url).unwrap_or_else(|e| {
                eprintln!("failed to generate federation key: {e}");
                std::process::exit(1);
            })
        }
    });

    let cfg = WebHostConfig {
        page_source,
        extra_includes: BTreeMap::new(),
        call_budget: DEFAULT_CALL_BUDGET,
        sqlite_path: sqlite_path.clone(),
        assets_dir: assets_dir.clone(),
        rate_limit_salt,
        mail,
        mail_hook: None,
        bridge,
        app_url: format!("{scheme}://{bind}"),
        federation,
        ro_mounts,
        storage_dir,
        admin_keycard_secret: std::env::var("WEBHOST_KEYCARD_SECRET").ok().filter(|s| !s.is_empty()),
        admin_revoked: std::env::var("WEBHOST_KEYCARD_REVOKED")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect(),
        ..WebHostConfig::default()
    };

    let host = match WebHost::build(cfg).await {
        Ok(h) => h,
        Err(e) => {
            eprintln!("webhost: {e}");
            std::process::exit(1);
        }
    };

    let hash = host.page_hash().await.unwrap_or_else(|_| "?".into());
    let server = match tls_cfg {
        Some(tls) => match host.serve_tls(bind, tls).await {
            Ok(s) => s,
            Err(e) => {
                eprintln!("webhost tls: {e}");
                std::process::exit(1);
            }
        },
        None => match host.serve(bind).await {
            Ok(s) => s,
            Err(e) => {
                eprintln!("webhost: {e}");
                std::process::exit(1);
            }
        },
    };

    println!(
        "literate-webhost (laravel-rust {}) · page {} · db {} · listening on {scheme}://{}",
        webhost::laravel_version(),
        hash,
        sqlite_path,
        server.addr
    );
    if let Some(dir) = assets_dir {
        println!("  static assets: {}", dir.display());
    }

    let _ = tokio::signal::ctrl_c().await;
    server.stop().await;
}

fn usage_exit(msg: &str) -> ! {
    eprintln!("error: {msg}");
    std::process::exit(2);
}
