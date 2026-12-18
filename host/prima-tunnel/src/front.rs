//! Local frontends: SOCKS5, HTTP CONNECT and localhost forwards.
//!
//! Each frontend is a plain socket on loopback. None of them installs a
//! TUN or UTUN device, a VPN profile, a route or a DNS setting, so the
//! mesh runs beside Tailscale or a corporate VPN without a conflict, and
//! on platforms where an app may not install a VPN at all. An app opts
//! in by pointing a client at the proxy or at a forwarded port.

use crate::connect::{self, parse_head};
use crate::flows::FlowTable;
use crate::handshake::{splice, write_frame};
use crate::mesh::{now_ms, DialError, Dialer, UdpFlow, UdpSender};
use crate::route::{check_listener, route_host, Route, RouteError};
use crate::socks::{self, rep, Command, Dest};
use crate::wire::Status;
use bytes::Bytes;
use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

/// Bind a loopback TCP listener; a non-loopback address is refused.
// r[impl mesh.proxy.loopback]
pub async fn bind_loopback(addr: SocketAddr) -> io::Result<TcpListener> {
    let addr = check_listener(addr)
        .map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e.to_string()))?;
    TcpListener::bind(addr).await
}

/// Bind a loopback UDP socket; a non-loopback address is refused.
pub async fn bind_loopback_udp(addr: SocketAddr) -> io::Result<UdpSocket> {
    let addr = check_listener(addr)
        .map_err(|e| io::Error::new(io::ErrorKind::PermissionDenied, e.to_string()))?;
    UdpSocket::bind(addr).await
}

/// Read until `parse` has a value, keeping the bytes it did not use.
async fn read_until<R, T, E, F>(
    r: &mut R,
    buf: &mut Vec<u8>,
    max: usize,
    parse: F,
) -> io::Result<Result<T, E>>
where
    R: AsyncRead + Unpin,
    F: Fn(&[u8]) -> Result<Option<(T, usize)>, E>,
{
    loop {
        match parse(buf.as_slice()) {
            Ok(Some((t, used))) => {
                buf.drain(..used);
                return Ok(Ok(t));
            }
            Err(e) => return Ok(Err(e)),
            Ok(None) => {}
        }
        if buf.len() >= max {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "request is too long",
            ));
        }
        let mut chunk = [0u8; 1024];
        let n = r.read(&mut chunk).await?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        buf.extend_from_slice(&chunk[..n]);
    }
}

/// Forward every connection on `listener` to one TCP service.
pub async fn forward_tcp(listener: TcpListener, route: Route, dialer: Arc<Dialer>) {
    while let Ok((mut tcp, _)) = listener.accept().await {
        let (route, dialer) = (route.clone(), dialer.clone());
        tokio::spawn(async move {
            let _ = tcp.set_nodelay(true);
            if let Ok(mut stream) = dialer.dial_tcp(&route).await {
                let _ = splice(&mut tcp, &mut stream).await;
            }
        });
    }
}

/// Give code that speaks only `std::net` a loopback port for a service.
/// The port lives as long as the returned task.
// r[impl mesh.dial.inapp]
pub async fn local_port(
    route: Route,
    dialer: Arc<Dialer>,
) -> io::Result<(SocketAddr, JoinHandle<()>)> {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
    let addr = listener.local_addr()?;
    Ok((addr, tokio::spawn(forward_tcp(listener, route, dialer))))
}

/// Loopback ports for `.mesh` URLs: one forward per service, kept while
/// this value lives. WebHost and `host/thin` hold one beside their
/// dialer and pass every connection URL through [`Forwards::rewrite`].
pub struct Forwards {
    dialer: Arc<Dialer>,
    ports: tokio::sync::Mutex<HashMap<Route, (SocketAddr, JoinHandle<()>)>>,
}

impl Forwards {
    pub fn new(dialer: Arc<Dialer>) -> Self {
        Forwards {
            dialer,
            ports: tokio::sync::Mutex::new(HashMap::new()),
        }
    }

    /// The dialer behind the forwards, for flows that need no port.
    pub fn dialer(&self) -> &Arc<Dialer> {
        &self.dialer
    }

    /// The loopback port for `route`. A forward whose task ended is
    /// opened again.
    // r[impl mesh.dial.url]
    pub async fn port(&self, route: &Route) -> io::Result<SocketAddr> {
        let mut ports = self.ports.lock().await;
        if let Some((addr, task)) = ports.get(route) {
            if !task.is_finished() {
                return Ok(*addr);
            }
        }
        let (addr, task) = local_port(route.clone(), self.dialer.clone()).await?;
        ports.insert(route.clone(), (addr, task));
        Ok(addr)
    }

    /// `url` with a `.mesh` host swapped for a loopback forward. Any
    /// other URL comes back as it is.
    pub async fn rewrite(&self, url: &str) -> Result<String, String> {
        let found =
            crate::url::mesh_url(url, self.dialer.default_peer()).map_err(|e| e.to_string())?;
        let Some(m) = found else {
            return Ok(url.to_string());
        };
        let addr = self
            .port(&m.route)
            .await
            .map_err(|e| format!("{}.{}.mesh: {e}", m.route.service, m.route.peer))?;
        Ok(m.at(addr.port()))
    }
}

impl Drop for Forwards {
    fn drop(&mut self) {
        for (_, task) in self.ports.get_mut().values() {
            task.abort();
        }
    }
}

/// Forward datagrams on `sock` to one UDP service, one flow per source.
/// A flow idle for `idle` ends.
// r[impl mesh.mux.datagram]
pub async fn forward_udp(
    sock: UdpSocket,
    route: Route,
    dialer: Arc<Dialer>,
    max_flows: usize,
    idle: Duration,
) {
    let sock = Arc::new(sock);
    let mut table = FlowTable::new(max_flows);
    let mut flows: HashMap<u32, (UdpSender, JoinHandle<()>)> = HashMap::new();
    let mut buf = vec![0u8; 65_535];
    let mut sweep = tokio::time::interval(idle.max(Duration::from_millis(100)) / 2);
    loop {
        tokio::select! {
            got = sock.recv_from(&mut buf) => {
                // A failed receive (an ICMP error on some platforms) is
                // about one datagram, not the socket.
                let Ok((n, src)) = got else { continue };
                let Ok((id, new)) = table.flow_for(src, now_ms()) else { continue };
                if new {
                    match dialer.dial_udp(&route).await {
                        Ok(UdpFlow { tx, rx }) => {
                            let back = replies_to(rx, sock.clone(), src);
                            flows.insert(id, (tx, back));
                        }
                        Err(_) => {
                            table.close(id);
                            continue;
                        }
                    }
                }
                if let Some((tx, _)) = flows.get(&id) {
                    tx.send(&buf[..n]);
                }
            }
            _ = sweep.tick() => {
                for id in table.expire(now_ms(), idle.as_millis() as u64) {
                    // Dropping the sender ends the flow on the host.
                    if let Some((_, back)) = flows.remove(&id) {
                        back.abort();
                    }
                }
            }
        }
    }
}

/// Copy a flow's replies back to its source until the flow ends.
fn replies_to(
    mut rx: mpsc::Receiver<Bytes>,
    sock: Arc<UdpSocket>,
    src: SocketAddr,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(p) = rx.recv().await {
            let _ = sock.send_to(&p, src).await;
        }
    })
}

fn socks_code(e: &DialError) -> u8 {
    match e {
        DialError::Route(_) => rep::NOT_ALLOWED,
        DialError::UnknownPeer(_) => rep::HOST_UNREACHABLE,
        DialError::Connect(_) => rep::NET_UNREACHABLE,
        DialError::Handshake(_) => match e.status() {
            Some(Status::Forbidden) => rep::NOT_ALLOWED,
            Some(Status::UnknownService) => rep::HOST_UNREACHABLE,
            Some(Status::Unreachable) => rep::REFUSED,
            _ => rep::FAILURE,
        },
    }
}

fn http_refusal(e: &DialError) -> &'static [u8] {
    match e {
        DialError::Route(_) => connect::FORBIDDEN,
        DialError::UnknownPeer(_) => connect::NOT_FOUND,
        DialError::Connect(_) => connect::BAD_GATEWAY,
        DialError::Handshake(_) => match e.status() {
            Some(Status::Forbidden) => connect::FORBIDDEN,
            Some(Status::UnknownService) => connect::NOT_FOUND,
            Some(Status::Busy) => connect::UNAVAILABLE,
            _ => connect::BAD_GATEWAY,
        },
    }
}

/// Serve SOCKS5 on `listener`. CONNECT reaches TCP services and UDP
/// ASSOCIATE reaches UDP services, both by `.mesh` name only.
// r[impl mesh.proxy.socks5]
pub async fn socks5(listener: TcpListener, dialer: Arc<Dialer>) {
    while let Ok((tcp, _)) = listener.accept().await {
        let dialer = dialer.clone();
        tokio::spawn(async move {
            let _ = socks5_one(tcp, dialer).await;
        });
    }
}

async fn socks5_one(mut tcp: TcpStream, dialer: Arc<Dialer>) -> io::Result<()> {
    let local = tcp.local_addr()?;
    let mut buf = Vec::new();
    let no_auth = match read_until(&mut tcp, &mut buf, 512, socks::parse_greeting).await? {
        Ok(v) => v,
        Err(_) => return Ok(()),
    };
    write_frame(&mut tcp, &socks::method_reply(no_auth)).await?;
    if !no_auth {
        return Ok(());
    }
    let req = match read_until(&mut tcp, &mut buf, 512, socks::parse_request).await? {
        Ok(r) => r,
        Err(e) => return write_frame(&mut tcp, &socks::reply(e.rep, local)).await,
    };
    let route = match &req.dest {
        Dest::Name(host, _) => route_host(host, dialer.default_peer()),
        Dest::Ip(a) => Err(RouteError::Outside(a.to_string())),
    };
    let route = match route {
        Ok(r) => r,
        Err(_) => return write_frame(&mut tcp, &socks::reply(rep::NOT_ALLOWED, local)).await,
    };
    match req.command {
        Command::Connect => {
            let mut stream = match dialer.dial_tcp(&route).await {
                Ok(s) => s,
                Err(e) => return write_frame(&mut tcp, &socks::reply(socks_code(&e), local)).await,
            };
            write_frame(&mut tcp, &socks::reply(rep::SUCCEEDED, local)).await?;
            if !buf.is_empty() {
                stream.write_all(&buf).await?;
            }
            let _ = tcp.set_nodelay(true);
            splice(&mut tcp, &mut stream).await.map(|_| ())
        }
        Command::UdpAssociate => socks5_udp(tcp, route, req.dest.clone(), dialer).await,
    }
}

/// UDP ASSOCIATE: one relay socket on loopback for the association.
/// Its life is the TCP connection's, as RFC 1928 says. Each datagram
/// names its service; each service gets its own flow.
async fn socks5_udp(
    mut tcp: TcpStream,
    first: Route,
    first_dest: Dest,
    dialer: Arc<Dialer>,
) -> io::Result<()> {
    let relay = UdpSocket::bind(SocketAddr::new(tcp.local_addr()?.ip(), 0)).await?;
    let bound = relay.local_addr()?;
    let (back_tx, mut back_rx) = mpsc::channel::<(Dest, Bytes)>(256);
    let mut flows: HashMap<Route, (UdpSender, JoinHandle<()>)> = HashMap::new();
    match dialer.dial_udp(&first).await {
        Ok(f) => {
            flows.insert(first, start_reader(f, first_dest, back_tx.clone()));
        }
        Err(e) => return write_frame(&mut tcp, &socks::reply(socks_code(&e), bound)).await,
    }
    write_frame(&mut tcp, &socks::reply(rep::SUCCEEDED, bound)).await?;
    let mut client: Option<SocketAddr> = None;
    let mut buf = vec![0u8; 65_535];
    let mut tcp_sink = [0u8; 64];
    loop {
        tokio::select! {
            got = relay.recv_from(&mut buf) => {
                let Ok((n, from)) = got else { continue };
                // Only the first sender may use the association.
                if *client.get_or_insert(from) != from {
                    continue;
                }
                let Ok(d) = socks::parse_udp(&buf[..n]) else { continue };
                let Dest::Name(host, _) = &d.dest else { continue };
                let Ok(route) = route_host(host, dialer.default_peer()) else { continue };
                if !flows.contains_key(&route) {
                    let Ok(f) = dialer.dial_udp(&route).await else { continue };
                    flows.insert(route.clone(), start_reader(f, d.dest.clone(), back_tx.clone()));
                }
                if let Some((tx, _)) = flows.get(&route) {
                    tx.send(d.payload);
                }
            }
            back = back_rx.recv() => {
                if let (Some((dest, p)), Some(to)) = (back, client) {
                    let _ = relay.send_to(&socks::encode_udp(&dest, &p), to).await;
                }
            }
            n = tcp.read(&mut tcp_sink) => {
                if !matches!(n, Ok(k) if k > 0) {
                    break;
                }
            }
        }
    }
    for (_, (_, reader)) in flows.drain() {
        reader.abort();
    }
    Ok(())
}

/// Tag each reply of a flow with the name the client asked for.
fn start_reader(
    f: UdpFlow,
    dest: Dest,
    back: mpsc::Sender<(Dest, Bytes)>,
) -> (UdpSender, JoinHandle<()>) {
    let UdpFlow { tx, mut rx } = f;
    let reader = tokio::spawn(async move {
        while let Some(p) = rx.recv().await {
            if back.send((dest.clone(), p)).await.is_err() {
                break;
            }
        }
    });
    (tx, reader)
}

/// Serve HTTP CONNECT on `listener`, by `.mesh` name only.
// r[impl mesh.proxy.connect]
pub async fn http_connect(listener: TcpListener, dialer: Arc<Dialer>) {
    while let Ok((tcp, _)) = listener.accept().await {
        let dialer = dialer.clone();
        tokio::spawn(async move {
            let _ = http_connect_one(tcp, dialer).await;
        });
    }
}

async fn http_connect_one(mut tcp: TcpStream, dialer: Arc<Dialer>) -> io::Result<()> {
    let mut buf = Vec::new();
    let target = match read_until(&mut tcp, &mut buf, connect::MAX_HEAD + 1, parse_head).await? {
        Ok(t) => t,
        Err(e) => return write_frame(&mut tcp, e.response()).await,
    };
    let route = match route_host(&target.host, dialer.default_peer()) {
        Ok(r) => r,
        Err(_) => return write_frame(&mut tcp, connect::FORBIDDEN).await,
    };
    let mut stream = match dialer.dial_tcp(&route).await {
        Ok(s) => s,
        Err(e) => return write_frame(&mut tcp, http_refusal(&e)).await,
    };
    write_frame(&mut tcp, connect::ESTABLISHED).await?;
    if !buf.is_empty() {
        stream.write_all(&buf).await?;
    }
    let _ = tcp.set_nodelay(true);
    splice(&mut tcp, &mut stream).await.map(|_| ())
}
