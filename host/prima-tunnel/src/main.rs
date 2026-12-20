//! prima-tunnel: the `memex/mesh/0` service mesh, and the prima.cpp
//! spike's narrow TCP adapter.
//!
//! Mesh modes (see `docs/features/tier1-mesh-proxy.memex`):
//!   prima-tunnel mesh-host --relay URL --registry PAGE.memex --page shelf/page
//!       [--rosters DIR]
//!       publishes the page's `mesh_services` rows. Keycards are checked
//!       against the root secret in $MEMEX_MESH_SECRET; the page's
//!       `mesh_revoked` rows are refused. With --rosters, DIR holds one
//!       JSON array of roster ops per `*.json` file, as a keeper exports
//!       them, and the page's `mesh_rosters` card maps pages to roster ids:
//!       a device whose person is on a page's roster, directly or through
//!       a circle, then opens its services with no keycard. The page and
//!       DIR are read again when they change.
//!   prima-tunnel mesh-dial --relay URL --peers PAGE.memex [--default-peer NAME]
//!       [--socks 127.0.0.1:1080] [--http 127.0.0.1:8080] [--forward SPEC]...
//!       dials the peers in the page's `mesh_peers` card with the keycard in
//!       $MEMEX_KEY (none: circle membership). SPEC is
//!       `[udp:]127.0.0.1:PORT=service@peer`.
//!
//! Spike modes, kept for the prima.cpp evidence:
//!
//! prima.cpp speaks ZeroMQ TCP. The network speaks authenticated iroh
//! connections. This adapter carries one TCP listener or dial target
//! over reliable iroh bidirectional streams so the unmodified compute
//! substrate's traffic crosses the iroh path. It is deliberately not the
//! final design: the port should carry tensors on framed streams
//! directly, not tunnel TCP.
//!
//!   prima-tunnel listen --relay URL --target 127.0.0.1:PORT
//!       prints `prima-tunnel: ticket ...`; each inbound iroh stream is spliced
//!       to one fresh TCP connection to --target.
//!   prima-tunnel connect --relay URL --ticket T --listen 127.0.0.1:PORT
//!       each inbound TCP connection opens one iroh stream to the peer ticket.

use iroh::{Endpoint, EndpointAddr, RelayUrl, TransportAddr};
use std::net::SocketAddr;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};

const ALPN: &[u8] = b"nina/prima-tunnel/0";

fn usage() -> ! {
    eprintln!(
        "usage:\n  prima-tunnel mesh-host --relay <url> --registry <page.memex> --page <shelf/page> [--rosters <dir>]\n  prima-tunnel mesh-dial --relay <url> --peers <page.memex> [--default-peer <name>] [--socks <addr>] [--http <addr>] [--forward <spec>]...\n  prima-tunnel invite --as <name> --page <shelf/page> [--ttl-sec <1..300>] [--qr]\n  prima-tunnel listen --relay <url> --target <host:port>\n  prima-tunnel connect --relay <url> --ticket <ticket> --listen <host:port>"
    );
    std::process::exit(2);
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn args_all(args: &[String], name: &str) -> Vec<String> {
    args.iter()
        .enumerate()
        .filter(|(_, a)| *a == name)
        .filter_map(|(i, _)| args.get(i + 1).cloned())
        .collect()
}

fn parse_addr(s: &str, flag: &str) -> SocketAddr {
    s.parse().unwrap_or_else(|e| {
        eprintln!("prima-tunnel: bad {flag} {s:?}: {e}");
        std::process::exit(2)
    })
}

async fn endpoint(relay: &str) -> Result<Endpoint, String> {
    let url: RelayUrl = relay
        .parse()
        .map_err(|e| format!("bad relay {relay:?}: {e}"))?;
    literate_netpaths::builder(Some(url), None)
        .alpns(vec![ALPN.to_vec()])
        .bind()
        .await
        .map_err(|e| format!("endpoint bind: {e}"))
}

fn ticket(ep: &Endpoint) -> String {
    // The spike's evidence claim is relayed iroh transport. A native
    // endpoint's full address also carries local IP addresses, which would
    // let two adapters on one machine upgrade to a direct loopback path and
    // make the claim ambiguous. Advertise only the relay address here; the
    // final port should make path selection an explicit policy instead.
    let mut addr = ep.addr();
    addr.addrs.retain(|a| matches!(a, TransportAddr::Relay(_)));
    data_encoding::BASE64URL_NOPAD.encode(&postcard::to_allocvec(&addr).unwrap_or_default())
}

fn path_summary(conn: &iroh::endpoint::Connection) -> String {
    let kind = |p: iroh::endpoint::Path| match p.remote_addr() {
        TransportAddr::Ip(a) => format!("ip:{a}"),
        TransportAddr::Relay(u) => format!("relay:{u}"),
        TransportAddr::Custom(c) => format!("custom:{c}"),
        _ => "?".to_string(),
    };
    let paths = conn.paths();
    let selected = paths
        .iter()
        .find(|p| p.is_selected())
        .map(kind)
        .unwrap_or_else(|| "none".into());
    format!(
        "selected={selected} open={}",
        paths.iter().map(kind).collect::<Vec<_>>().join(",")
    )
}

fn unticket(s: &str) -> Result<EndpointAddr, String> {
    let bytes = data_encoding::BASE64URL_NOPAD
        .decode(s.as_bytes())
        .map_err(|e| format!("bad ticket base64: {e}"))?;
    postcard::from_bytes(&bytes).map_err(|e| format!("bad ticket addr: {e}"))
}

async fn splice(
    tcp: TcpStream,
    mut send: iroh::endpoint::SendStream,
    mut recv: iroh::endpoint::RecvStream,
) -> Result<(), String> {
    let (mut tr, mut tw) = tcp.into_split();
    let up = tokio::spawn(async move {
        let r = tokio::io::copy(&mut tr, &mut send).await;
        let _ = send.finish();
        r.map_err(|e| e.to_string())
    });
    let down = tokio::spawn(async move {
        let r = tokio::io::copy(&mut recv, &mut tw).await;
        let _ = tw.shutdown().await;
        r.map_err(|e| e.to_string())
    });
    let (a, b) = tokio::try_join!(up, down).map_err(|e| format!("splice task: {e}"))?;
    let up_bytes = a?;
    let down_bytes = b?;
    eprintln!("prima-tunnel: splice complete tcp→iroh={up_bytes}B iroh→tcp={down_bytes}B");
    Ok(())
}

async fn serve_conn(conn: iroh::endpoint::Connection, target: SocketAddr) {
    loop {
        let (send, recv) = match conn.accept_bi().await {
            Ok(x) => x,
            Err(_) => return,
        };
        tokio::spawn(async move {
            match TcpStream::connect(target).await {
                Ok(tcp) => {
                    let _ = tcp.set_nodelay(true);
                    if let Err(e) = splice(tcp, send, recv).await {
                        eprintln!("prima-tunnel: stream splice ended: {e}");
                    }
                }
                Err(e) => eprintln!("prima-tunnel: target {target}: {e}"),
            }
        });
    }
}

async fn listen_mode(relay: String, target: SocketAddr) -> Result<(), String> {
    let ep = endpoint(&relay).await?;
    ep.online().await;
    println!("prima-tunnel: id {}", ep.id());
    println!("prima-tunnel: ticket {}", ticket(&ep));
    println!("prima-tunnel: target {target}");
    while let Some(incoming) = ep.accept().await {
        let accepting = match incoming.accept() {
            Ok(a) => a,
            Err(e) => {
                eprintln!("prima-tunnel: incoming accept: {e}");
                continue;
            }
        };
        tokio::spawn(async move {
            match accepting.await {
                Ok(conn) => {
                    println!("prima-tunnel: accept-path {}", path_summary(&conn));
                    serve_conn(conn, target).await
                }
                Err(e) => eprintln!("prima-tunnel: connection: {e}"),
            }
        });
    }
    Ok(())
}

async fn connect_mode(relay: String, ticket_s: String, listen: SocketAddr) -> Result<(), String> {
    let ep = endpoint(&relay).await?;
    ep.online().await;
    let addr = unticket(&ticket_s)?;
    let conn = ep
        .connect(addr, ALPN)
        .await
        .map_err(|e| format!("connect peer: {e}"))?;
    println!("prima-tunnel: id {}", ep.id());
    println!("prima-tunnel: connected {}", conn.remote_id());
    println!("prima-tunnel: connect-path {}", path_summary(&conn));
    let listener = TcpListener::bind(listen)
        .await
        .map_err(|e| format!("listen {listen}: {e}"))?;
    println!("prima-tunnel: listening {listen}");
    loop {
        let (tcp, peer) = listener
            .accept()
            .await
            .map_err(|e| format!("tcp accept: {e}"))?;
        let conn = conn.clone();
        tokio::spawn(async move {
            match conn.open_bi().await {
                Ok((send, recv)) => {
                    let _ = tcp.set_nodelay(true);
                    if let Err(e) = splice(tcp, send, recv).await {
                        eprintln!("prima-tunnel: stream from {peer} ended: {e}");
                    }
                }
                Err(e) => eprintln!("prima-tunnel: open stream for {peer}: {e}"),
            }
        });
    }
}

struct HostPage {
    registry: prima_tunnel::registry::Registry,
    revoked: std::collections::BTreeSet<String>,
    rosters: std::collections::BTreeMap<String, String>,
}

fn read_host_page(path: &str, page: &str) -> Result<HostPage, String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("read {path}: {e}"))?;
    let registry =
        prima_tunnel::registry::parse_services(&src, page).map_err(|e| format!("{path}: {e}"))?;
    let revoked =
        prima_tunnel::registry::parse_revoked(&src).map_err(|e| format!("{path}: {e}"))?;
    let rosters =
        prima_tunnel::registry::parse_rosters(&src).map_err(|e| format!("{path}: {e}"))?;
    Ok(HostPage {
        registry,
        revoked,
        rosters,
    })
}

fn modified(path: &str) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// The `*.json` files in `dir`, sorted, each with its modified time.
fn chain_files(dir: &str) -> Vec<(std::path::PathBuf, Option<std::time::SystemTime>)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<_> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .map(|p| {
            let t = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
            (p, t)
        })
        .collect();
    out.sort();
    out
}

/// The directory for `pages`: the keycard-only one with no --rosters,
/// else the replayed chains in `dir`. A chain that does not replay is
/// left out and named on stderr.
fn directory(
    dir: Option<&str>,
    pages: std::collections::BTreeMap<String, String>,
) -> Result<prima_tunnel::mesh::SharedDirectory, String> {
    use prima_tunnel::gate::{parse_chain, KeycardsOnly, RosterDirectory};
    let Some(dir) = dir else {
        return Ok(Box::new(KeycardsOnly));
    };
    let mut chains = Vec::new();
    for (path, _) in chain_files(dir) {
        let src =
            std::fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
        chains.push(parse_chain(&src).map_err(|e| format!("{}: {e}", path.display()))?);
    }
    let (found, unloaded) = RosterDirectory::replay(chains, pages);
    for u in unloaded {
        eprintln!("prima-tunnel: roster {} left out: {}", u.roster, u.why);
    }
    println!("prima-tunnel: {} rosters from {dir}", found.rosters().len());
    Ok(Box::new(found))
}

async fn mesh_host(
    relay: String,
    path: String,
    page: String,
    rosters: Option<String>,
) -> Result<(), String> {
    use prima_tunnel::{flows::Limits, mesh};
    use std::sync::Arc;
    let secret = std::env::var("MEMEX_MESH_SECRET")
        .map_err(|_| "set MEMEX_MESH_SECRET to the account's keycard root secret".to_string())?;
    let first = read_host_page(&path, &page)?;
    let dir = directory(rosters.as_deref(), first.rosters)?;
    let gate = Arc::new(mesh::AccountGate::new(secret, first.revoked, dir));
    let host = Arc::new(mesh::Host::new(
        first.registry,
        Box::new(gate.clone()),
        Limits::default(),
    ));
    let url = literate_netpaths::parse_relay(&relay)?;
    let ep = mesh::endpoint(url, None, None).await?;
    ep.online().await;
    println!("prima-tunnel: mesh id {}", ep.id());
    println!(
        "prima-tunnel: mesh ticket {}",
        prima_tunnel::ticket::encode(&ep.addr())
    );
    for name in host
        .registry
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .names()
    {
        println!("prima-tunnel: service {name}");
    }
    let watch = {
        let host = host.clone();
        tokio::spawn(async move {
            let stamp = || {
                let chains = rosters.as_deref().map(chain_files).unwrap_or_default();
                (modified(&path), chains)
            };
            let mut seen = stamp();
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                let now = stamp();
                if now == seen {
                    continue;
                }
                seen = now;
                let next = read_host_page(&path, &page)
                    .and_then(|p| Ok((directory(rosters.as_deref(), p.rosters.clone())?, p)));
                match next {
                    Ok((dir, p)) => {
                        host.reload(p.registry);
                        gate.set_revoked(p.revoked);
                        gate.set_directory(dir);
                        eprintln!("prima-tunnel: reloaded {path}");
                    }
                    Err(e) => eprintln!("prima-tunnel: kept the old registry: {e}"),
                }
            }
        })
    };
    mesh::serve(ep, host).await;
    watch.abort();
    Ok(())
}

async fn mesh_dial(relay: String, args: &[String]) -> Result<(), String> {
    use prima_tunnel::{flows::Limits, front, mesh, route};
    let env = mesh::DialEnv {
        peers_page: arg(args, "--peers").unwrap_or_else(|| usage()),
        default_peer: arg(args, "--default-peer"),
        keycard: std::env::var("MEMEX_KEY").unwrap_or_default(),
        relay,
    };
    let limits = Limits::default();
    let dialer = env.dialer(None).await?;
    let mut tasks = Vec::new();
    if let Some(a) = arg(args, "--socks") {
        let l = front::bind_loopback(parse_addr(&a, "--socks"))
            .await
            .map_err(|e| format!("--socks {a}: {e}"))?;
        println!("prima-tunnel: socks5 {a}");
        tasks.push(tokio::spawn(front::socks5(l, dialer.clone())));
    }
    if let Some(a) = arg(args, "--http") {
        let l = front::bind_loopback(parse_addr(&a, "--http"))
            .await
            .map_err(|e| format!("--http {a}: {e}"))?;
        println!("prima-tunnel: http-connect {a}");
        tasks.push(tokio::spawn(front::http_connect(l, dialer.clone())));
    }
    for spec in args_all(args, "--forward") {
        let f = route::parse_forward(&spec).map_err(|e| e.to_string())?;
        println!(
            "prima-tunnel: forward {} {} -> {}.{}.mesh",
            f.proto.name(),
            f.listen,
            f.route.service,
            f.route.peer
        );
        match f.proto {
            prima_tunnel::wire::Proto::Tcp => {
                let l = front::bind_loopback(f.listen)
                    .await
                    .map_err(|e| format!("{spec}: {e}"))?;
                tasks.push(tokio::spawn(front::forward_tcp(l, f.route, dialer.clone())));
            }
            prima_tunnel::wire::Proto::Udp => {
                let s = front::bind_loopback_udp(f.listen)
                    .await
                    .map_err(|e| format!("{spec}: {e}"))?;
                let idle = std::time::Duration::from_millis(limits.flow_idle_ms);
                tasks.push(tokio::spawn(front::forward_udp(
                    s,
                    f.route,
                    dialer.clone(),
                    limits.flows_per_peer,
                    idle,
                )));
            }
        }
    }
    if tasks.is_empty() {
        return Err("give --socks, --http or --forward".into());
    }
    for t in tasks {
        let _ = t.await;
    }
    Ok(())
}

fn invite_mode(args: &[String]) -> Result<(), String> {
    use prima_tunnel::ephemeral::{
        render_ascii_qr_card, ReverseInviteStore, ONE_TIME_QR_TTL_MS,
    };
    let name = arg(args, "--as").unwrap_or_else(|| usage());
    let page = arg(args, "--page").unwrap_or_else(|| "parts/tunnel".into());
    let ttl_ms = match arg(args, "--ttl-sec") {
        Some(raw) => {
            let secs: u64 = raw
                .parse()
                .map_err(|e| format!("bad --ttl-sec {raw:?}: {e}"))?;
            Some(secs.saturating_mul(1000))
        }
        None => Some(ONE_TIME_QR_TTL_MS),
    };
    let show_qr = args.iter().any(|a| a == "--qr");
    let now = prima_tunnel::mesh::now_ms();
    let salt = std::env::var("MEMEX_MESH_SECRET").unwrap_or_else(|_| format!("cli-{now}"));
    let mut store = ReverseInviteStore::new(salt);
    let inv = store
        .issue_invite(&name, &page, "cli", ttl_ms, now)
        .map_err(|e| e.to_string())?;
    println!("prima-tunnel: invite-id {}", inv.id);
    println!("prima-tunnel: invite-as {}", inv.slug);
    println!("prima-tunnel: invite-page {}", inv.page);
    println!("prima-tunnel: invite-token {}", inv.token);
    println!("prima-tunnel: invite-rebind-secret {}", inv.rebind_secret);
    println!("prima-tunnel: invite-expires-ms {}", inv.expires_at_ms);
    println!("prima-tunnel: invite-uri {}", inv.qr_uri);
    if show_qr {
        println!("{}", render_ascii_qr_card(&inv.qr_uri));
    }
    Ok(())
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("");
    let relay = arg(&args, "--relay").unwrap_or_else(|| "http://localhost:3340".into());
    let r = match mode {
        "mesh-host" => {
            let registry = arg(&args, "--registry").unwrap_or_else(|| usage());
            let page = arg(&args, "--page").unwrap_or_else(|| usage());
            mesh_host(relay, registry, page, arg(&args, "--rosters")).await
        }
        "mesh-dial" => mesh_dial(relay, &args).await,
        "invite" => invite_mode(&args),
        "listen" => {
            let target = parse_addr(
                &arg(&args, "--target").unwrap_or_else(|| usage()),
                "--target",
            );
            listen_mode(relay, target).await
        }
        "connect" => {
            let ticket = arg(&args, "--ticket").unwrap_or_else(|| usage());
            let listen = parse_addr(
                &arg(&args, "--listen").unwrap_or_else(|| usage()),
                "--listen",
            );
            connect_mode(relay, ticket, listen).await
        }
        _ => usage(),
    };
    if let Err(e) = r {
        eprintln!("prima-tunnel: {e}");
        std::process::exit(1);
    }
}
