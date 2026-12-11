//! prima-tunnel — the spike's narrow TCP adapter over Nina endpoint networking.
//!
//! prima.cpp speaks ZeroMQ TCP. Nina speaks authenticated iroh connections.
//! This binary adapts one TCP listener or dial target onto reliable iroh
//! bidirectional streams so the unmodified compute substrate's network traffic
//! crosses the Nina path. It is deliberately not the final design: the port
//! should carry tensors on framed Nina streams directly, not tunnel TCP.
//!
//! Modes:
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
        "usage:\n  prima-tunnel listen --relay <url> --target <host:port>\n  prima-tunnel connect --relay <url> --ticket <ticket> --listen <host:port>"
    );
    std::process::exit(2);
}

fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1))
        .cloned()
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
    // The spike's evidence claim is relayed Nina transport. A native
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

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mode = args.first().map(String::as_str).unwrap_or("");
    let relay = arg(&args, "--relay").unwrap_or_else(|| "http://localhost:3340".into());
    let r = match mode {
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
