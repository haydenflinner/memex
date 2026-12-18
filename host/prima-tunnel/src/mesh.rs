//! The `memex/mesh/0` host and dialer over iroh.
//!
//! The pure parts live in [`crate::wire`], [`crate::gate`],
//! [`crate::flows`] and [`crate::handshake`]. This module only moves
//! bytes between iroh streams, iroh datagrams and sockets.
//!
//! Every endpoint comes from [`literate_netpaths::builder`], so the mesh
//! uses only the relay and discovery server its configuration names.

use crate::flows::{Limits, Load, Slot};
use crate::gate::{self, Admit, Denied, Directory, Keys};
use crate::handshake::{self, HandshakeError};
use crate::registry::Registry;
use crate::route::{route_host, Route, RouteError};
use crate::wire::{decode_datagram, encode_datagram, Open, Proto, Reply, Status, ALPN};
use bytes::Bytes;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::{Endpoint, EndpointAddr};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::AsyncReadExt;
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::mpsc;

/// A TCP flow as one byte stream: reads from the host, writes to it.
pub type MeshStream = tokio::io::Join<RecvStream, SendStream>;

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// The host's decision, behind a trait so a host can back it with its
/// own keeper state.
pub trait Gatekeeper: Send + Sync {
    fn admit(&self, reg: &Registry, open: &Open, peer: &str, now_ms: u64) -> Result<Admit, Denied>;
}

impl<T: Gatekeeper + ?Sized> Gatekeeper for Arc<T> {
    fn admit(&self, reg: &Registry, open: &Open, peer: &str, now_ms: u64) -> Result<Admit, Denied> {
        (**self).admit(reg, open, peer, now_ms)
    }
}

/// A directory the host can share between threads.
pub type SharedDirectory = Box<dyn Directory + Send + Sync>;

/// The account gate: one root secret, and a revocation set and a
/// directory of people, pages and circles that can both change while the
/// host runs.
pub struct AccountGate {
    pub secret: String,
    pub revoked: RwLock<BTreeSet<String>>,
    pub directory: RwLock<SharedDirectory>,
}

impl AccountGate {
    pub fn new(secret: String, revoked: BTreeSet<String>, directory: SharedDirectory) -> Self {
        AccountGate {
            secret,
            revoked: RwLock::new(revoked),
            directory: RwLock::new(directory),
        }
    }

    /// Swap the revocation set. Every `Open` after this sees it.
    pub fn set_revoked(&self, revoked: BTreeSet<String>) {
        *self.revoked.write().unwrap_or_else(|e| e.into_inner()) = revoked;
    }

    /// Swap the directory, after a keeper's rosters change.
    pub fn set_directory(&self, directory: SharedDirectory) {
        *self.directory.write().unwrap_or_else(|e| e.into_inner()) = directory;
    }
}

impl Gatekeeper for AccountGate {
    fn admit(&self, reg: &Registry, open: &Open, peer: &str, now_ms: u64) -> Result<Admit, Denied> {
        let revoked = self.revoked.read().unwrap_or_else(|e| e.into_inner());
        let directory = self.directory.read().unwrap_or_else(|e| e.into_inner());
        let keys = Keys {
            secret: &self.secret,
            revoked: &revoked,
        };
        gate::authorize(reg, open, peer, &keys, directory.as_ref(), now_ms)
    }
}

/// One host's published services and its gate.
pub struct Host {
    pub registry: RwLock<Registry>,
    pub gate: Box<dyn Gatekeeper>,
    pub limits: Limits,
    load: Mutex<Load>,
}

impl Host {
    pub fn new(registry: Registry, gate: Box<dyn Gatekeeper>, limits: Limits) -> Host {
        Host {
            registry: RwLock::new(registry),
            gate,
            limits,
            load: Mutex::new(Load::default()),
        }
    }

    /// Replace the registry, for example after the registry page
    /// changed. Open flows keep running; new opens see the new rows.
    pub fn reload(&self, registry: Registry) {
        *self.registry.write().unwrap_or_else(|e| e.into_inner()) = registry;
    }

    fn decide(&self, open: &Open, peer: &str) -> Result<Admit, Reply> {
        let admit = {
            let reg = self.registry.read().unwrap_or_else(|e| e.into_inner());
            self.gate
                .admit(&reg, open, peer, now_ms())
                .map_err(|d| Reply::no(d.status(), d.to_string()))?
        };
        let mut load = self.load.lock().unwrap_or_else(|e| e.into_inner());
        if !load.take(peer, slot_of(open.proto), &self.limits) {
            return Err(Reply::no(Status::Busy, "this peer has too many open flows"));
        }
        Ok(admit)
    }

    fn give(&self, peer: &str, slot: Slot) {
        self.load
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .give(peer, slot);
    }
}

fn slot_of(p: Proto) -> Slot {
    match p {
        Proto::Tcp => Slot::Stream,
        Proto::Udp => Slot::Flow,
    }
}

/// Gives a load slot back when a flow ends, however it ends.
struct SlotGuard {
    host: Arc<Host>,
    peer: String,
    slot: Slot,
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        self.host.give(&self.peer, self.slot);
    }
}

type FlowSinks = Arc<Mutex<HashMap<u32, mpsc::Sender<Bytes>>>>;

/// Accept mesh connections on `ep` until it closes. Use
/// [`serve_connection`] instead when another loop owns the endpoint and
/// routes by ALPN.
pub async fn serve(ep: Endpoint, host: Arc<Host>) {
    while let Some(incoming) = ep.accept().await {
        let Ok(accepting) = incoming.accept() else {
            continue;
        };
        let host = host.clone();
        tokio::spawn(async move {
            if let Ok(conn) = accepting.await {
                if conn.alpn() == ALPN {
                    serve_connection(conn, host).await;
                }
            }
        });
    }
}

/// Serve one dialer's connection: a stream per flow, datagrams for UDP.
// r[impl mesh.mux.streams]
pub async fn serve_connection(conn: Connection, host: Arc<Host>) {
    // The QUIC handshake proved this key. It is the device id rosters use.
    let peer = conn.remote_id().to_string();
    let sinks: FlowSinks = Arc::new(Mutex::new(HashMap::new()));
    let pump = tokio::spawn(datagrams_to_flows(conn.clone(), sinks.clone()));
    while let Ok((send, recv)) = conn.accept_bi().await {
        tokio::spawn(serve_stream(
            conn.clone(),
            send,
            recv,
            host.clone(),
            peer.clone(),
            sinks.clone(),
        ));
    }
    pump.abort();
}

/// Route each datagram to its flow's queue. A full queue drops the
/// datagram: UDP backpressure is loss, never a stall of other flows.
// r[impl mesh.mux.datagram]
async fn datagrams_to_flows(conn: Connection, sinks: FlowSinks) {
    while let Ok(d) = conn.read_datagram().await {
        let Some((flow, _)) = decode_datagram(&d) else {
            continue;
        };
        let tx = sinks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&flow)
            .cloned();
        if let Some(tx) = tx {
            let _ = tx.try_send(d.slice(4..));
        }
    }
}

async fn until(deadline: Option<Duration>) {
    match deadline {
        Some(d) => tokio::time::sleep(d).await,
        None => std::future::pending::<()>().await,
    }
}

fn deadline(admit: &Admit) -> Option<Duration> {
    admit
        .until_ms
        .map(|u| Duration::from_millis(u.saturating_sub(now_ms())))
}

async fn serve_stream(
    conn: Connection,
    mut send: SendStream,
    mut recv: RecvStream,
    host: Arc<Host>,
    peer: String,
    sinks: FlowSinks,
) {
    let timeout = Duration::from_millis(host.limits.open_timeout_ms);
    let got = handshake::accept(&mut recv, &mut send, timeout, |open: &Open| {
        host.decide(open, &peer)
    })
    .await;
    let Ok((open, admit)) = got else {
        let _ = send.finish();
        return;
    };
    let _slot = SlotGuard {
        host: host.clone(),
        peer: peer.clone(),
        slot: slot_of(open.proto),
    };
    match open.proto {
        Proto::Tcp => serve_tcp(send, recv, &admit, timeout).await,
        Proto::Udp => serve_udp(conn, send, recv, open.flow, &admit, &host.limits, sinks).await,
    }
}

async fn refuse(send: &mut SendStream, status: Status, why: String) {
    let _ = handshake::write_frame(send, &Reply::no(status, why).encode()).await;
    let _ = send.finish();
}

// r[impl mesh.admit.deadline]
async fn serve_tcp(mut send: SendStream, recv: RecvStream, admit: &Admit, timeout: Duration) {
    let target = admit.service.target;
    let mut tcp = match tokio::time::timeout(timeout, TcpStream::connect(target)).await {
        Ok(Ok(t)) => t,
        Ok(Err(e)) => {
            return refuse(
                &mut send,
                Status::Unreachable,
                format!("{}: {e}", admit.service.name),
            )
            .await
        }
        Err(_) => {
            return refuse(
                &mut send,
                Status::Unreachable,
                format!("{}: connect timed out", admit.service.name),
            )
            .await
        }
    };
    let _ = tcp.set_nodelay(true);
    if handshake::write_frame(&mut send, &Reply::ok().encode())
        .await
        .is_err()
    {
        return;
    }
    let mut stream = tokio::io::join(recv, send);
    tokio::select! {
        _ = handshake::splice(&mut stream, &mut tcp) => {}
        _ = until(deadline(admit)) => {}
    }
}

fn local_bind_for(target: SocketAddr) -> SocketAddr {
    match (target.is_ipv4(), target.ip().is_loopback()) {
        (true, true) => SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        (true, false) => SocketAddr::from((Ipv4Addr::UNSPECIFIED, 0)),
        (false, true) => SocketAddr::from((Ipv6Addr::LOCALHOST, 0)),
        (false, false) => SocketAddr::from((Ipv6Addr::UNSPECIFIED, 0)),
    }
}

async fn serve_udp(
    conn: Connection,
    mut send: SendStream,
    mut recv: RecvStream,
    flow: u32,
    admit: &Admit,
    limits: &Limits,
    sinks: FlowSinks,
) {
    let target = admit.service.target;
    let sock = match UdpSocket::bind(local_bind_for(target)).await {
        Ok(s) => s,
        Err(e) => return refuse(&mut send, Status::Unreachable, format!("udp bind: {e}")).await,
    };
    if let Err(e) = sock.connect(target).await {
        return refuse(
            &mut send,
            Status::Unreachable,
            format!("{}: {e}", admit.service.name),
        )
        .await;
    }
    let (tx, mut rx) = mpsc::channel::<Bytes>(limits.queue_per_flow.max(1));
    let taken = {
        let mut s = sinks.lock().unwrap_or_else(|e| e.into_inner());
        if s.contains_key(&flow) {
            true
        } else {
            s.insert(flow, tx);
            false
        }
    };
    if taken {
        return refuse(
            &mut send,
            Status::BadFrame,
            format!("flow {flow} is already open"),
        )
        .await;
    }
    if handshake::write_frame(&mut send, &Reply::ok().encode())
        .await
        .is_ok()
    {
        let to_service = async {
            while let Some(p) = rx.recv().await {
                let _ = sock.send(&p).await;
            }
        };
        let from_service = async {
            let mut buf = vec![0u8; 65_535];
            while let Ok(n) = sock.recv(&mut buf).await {
                // Too large for the path: dropped, as a router would.
                let _ = conn.send_datagram(Bytes::from(encode_datagram(flow, &buf[..n])));
            }
        };
        // The flow lives as long as the dialer keeps its stream open.
        let lifetime = async {
            let mut sink = [0u8; 64];
            while let Ok(n) = AsyncReadExt::read(&mut recv, &mut sink).await {
                if n == 0 {
                    break;
                }
            }
        };
        tokio::select! {
            _ = to_service => {}
            _ = from_service => {}
            _ = lifetime => {}
            _ = until(deadline(admit)) => {}
        }
    }
    sinks
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&flow);
    let _ = send.finish();
}

/// Why a dial failed.
#[derive(Debug)]
pub enum DialError {
    UnknownPeer(String),
    Route(RouteError),
    Connect(String),
    Handshake(HandshakeError),
}

impl std::fmt::Display for DialError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DialError::UnknownPeer(p) => write!(f, "no peer named {p}"),
            DialError::Route(e) => write!(f, "{e}"),
            DialError::Connect(e) => write!(f, "connect: {e}"),
            DialError::Handshake(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for DialError {}

impl DialError {
    /// The host's refusal status, when the host answered.
    pub fn status(&self) -> Option<Status> {
        match self {
            DialError::Handshake(HandshakeError::Refused(r)) => Some(r.status),
            _ => None,
        }
    }
}

type ClientSinks = Arc<Mutex<HashMap<u32, mpsc::Sender<Bytes>>>>;

/// The dialing side. One per app: it keeps one iroh connection per peer
/// and opens a stream per flow on it.
pub struct Dialer {
    ep: Endpoint,
    peers: BTreeMap<String, EndpointAddr>,
    default_peer: Option<String>,
    keycard: String,
    conns: tokio::sync::Mutex<HashMap<String, Connection>>,
    sinks: ClientSinks,
    next_flow: AtomicU32,
    queue: usize,
}

impl Dialer {
    /// `keycard` is sent with every open; empty asks by circle
    /// membership instead.
    pub fn new(
        ep: Endpoint,
        peers: BTreeMap<String, EndpointAddr>,
        default_peer: Option<String>,
        keycard: String,
        limits: &Limits,
    ) -> Dialer {
        Dialer {
            ep,
            peers,
            default_peer,
            keycard,
            conns: tokio::sync::Mutex::new(HashMap::new()),
            sinks: Arc::new(Mutex::new(HashMap::new())),
            next_flow: AtomicU32::new(1),
            queue: limits.queue_per_flow.max(1),
        }
    }

    pub fn default_peer(&self) -> Option<&str> {
        self.default_peer.as_deref()
    }

    /// Route a host name with this dialer's default peer.
    pub fn route(&self, host: &str) -> Result<Route, DialError> {
        route_host(host, self.default_peer()).map_err(DialError::Route)
    }

    async fn connection(&self, peer: &str) -> Result<Connection, DialError> {
        let mut conns = self.conns.lock().await;
        if let Some(c) = conns.get(peer) {
            if c.close_reason().is_none() {
                return Ok(c.clone());
            }
        }
        let addr = self
            .peers
            .get(peer)
            .cloned()
            .ok_or_else(|| DialError::UnknownPeer(peer.to_string()))?;
        let c = self
            .ep
            .connect(addr, ALPN)
            .await
            .map_err(|e| DialError::Connect(e.to_string()))?;
        let (reader, sinks) = (c.clone(), self.sinks.clone());
        tokio::spawn(async move {
            while let Ok(d) = reader.read_datagram().await {
                let Some((flow, _)) = decode_datagram(&d) else {
                    continue;
                };
                let tx = sinks
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&flow)
                    .cloned();
                if let Some(tx) = tx {
                    let _ = tx.try_send(d.slice(4..));
                }
            }
        });
        conns.insert(peer.to_string(), c.clone());
        Ok(c)
    }

    // r[impl mesh.mux.streams]
    async fn open(
        &self,
        route: &Route,
        proto: Proto,
        flow: u32,
    ) -> Result<(Connection, SendStream, RecvStream), DialError> {
        let conn = self.connection(&route.peer).await?;
        let (mut send, mut recv) = conn
            .open_bi()
            .await
            .map_err(|e| DialError::Connect(e.to_string()))?;
        let open = Open {
            proto,
            flow,
            service: route.service.clone(),
            keycard: self.keycard.clone(),
        };
        handshake::dial(&mut recv, &mut send, &open)
            .await
            .map_err(DialError::Handshake)?;
        Ok((conn, send, recv))
    }

    /// Open a TCP flow to a service.
    pub async fn dial_tcp(&self, route: &Route) -> Result<MeshStream, DialError> {
        let (_, send, recv) = self.open(route, Proto::Tcp, 0).await?;
        Ok(tokio::io::join(recv, send))
    }

    /// Open a TCP flow by name, `postgres.laptop.mesh`. This is the
    /// in-app hook: a page's DB Explorer, `host/thin` or WebHost calls it
    /// where it would call `TcpStream::connect`.
    // r[impl mesh.dial.inapp]
    pub async fn connect_name(&self, host: &str) -> Result<MeshStream, DialError> {
        let route = self.route(host)?;
        self.dial_tcp(&route).await
    }

    /// Open a UDP flow to a service.
    pub async fn dial_udp(&self, route: &Route) -> Result<UdpFlow, DialError> {
        let mut id = self.next_flow.fetch_add(1, Ordering::Relaxed);
        if id == 0 {
            id = self.next_flow.fetch_add(1, Ordering::Relaxed);
        }
        let (tx, rx) = mpsc::channel(self.queue);
        self.sinks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(id, tx);
        match self.open(route, Proto::Udp, id).await {
            Ok((conn, send, recv)) => Ok(UdpFlow {
                tx: UdpSender {
                    id,
                    conn,
                    control: Some((send, recv)),
                    sinks: self.sinks.clone(),
                },
                rx,
            }),
            Err(e) => {
                self.sinks
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
                Err(e)
            }
        }
    }
}

/// An open UDP flow: a sender and the queue of payloads from the
/// service. Split it to send from one task and receive in another.
pub struct UdpFlow {
    pub tx: UdpSender,
    pub rx: mpsc::Receiver<Bytes>,
}

/// The sending half of a UDP flow. Dropping it ends the flow on the
/// host, and the receiver then sees the end.
pub struct UdpSender {
    pub id: u32,
    conn: Connection,
    control: Option<(SendStream, RecvStream)>,
    sinks: ClientSinks,
}

impl UdpSender {
    /// Send one payload. `false` when the path cannot carry it now (too
    /// large, or the connection closed): UDP drops it.
    pub fn send(&self, payload: &[u8]) -> bool {
        self.conn
            .send_datagram(Bytes::from(encode_datagram(self.id, payload)))
            .is_ok()
    }
}

impl Drop for UdpSender {
    fn drop(&mut self) {
        self.sinks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.id);
        if let Some((mut send, _recv)) = self.control.take() {
            let _ = send.finish();
        }
    }
}

/// What an app reads to dial the mesh, from its environment:
///
/// - `MEMEX_MESH_PEERS`: a page file with a `mesh_peers` card. Unset or
///   empty, the app has no mesh and connects to every URL as written.
/// - `MEMEX_MESH_DEFAULT_PEER`: the peer for `<service>.mesh`.
/// - `MEMEX_KEY`: a keycard for every flow. Empty asks by circle
///   membership of the endpoint's device key.
/// - `MEMEX_MESH_RELAY`: the relay when the dialer binds its own
///   endpoint. Empty means no relay: direct addresses only.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DialEnv {
    pub peers_page: String,
    pub default_peer: Option<String>,
    pub keycard: String,
    pub relay: String,
}

impl DialEnv {
    /// The settings from the process environment, or `None` with no
    /// `MEMEX_MESH_PEERS`.
    pub fn from_env() -> Option<DialEnv> {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        Some(DialEnv {
            peers_page: var("MEMEX_MESH_PEERS")?,
            default_peer: var("MEMEX_MESH_DEFAULT_PEER"),
            keycard: var("MEMEX_KEY").unwrap_or_default(),
            relay: var("MEMEX_MESH_RELAY").unwrap_or_default(),
        })
    }

    /// Build the dialer. `ep` is the app's own endpoint when it has one:
    /// its device key then counts for circle membership. With `None` the
    /// dialer binds a fresh endpoint, which only a keycard admits.
    pub async fn dialer(&self, ep: Option<Endpoint>) -> Result<Arc<Dialer>, String> {
        let page = &self.peers_page;
        let src = std::fs::read_to_string(page).map_err(|e| format!("read {page}: {e}"))?;
        let mut peers = BTreeMap::new();
        for (name, t) in crate::registry::parse_peers(&src).map_err(|e| format!("{page}: {e}"))? {
            let addr = crate::ticket::decode(&t).map_err(|e| format!("peer {name}: {e}"))?;
            peers.insert(name, addr);
        }
        let ep = match ep {
            Some(ep) => ep,
            None => endpoint(literate_netpaths::parse_relay(&self.relay)?, None, None).await?,
        };
        Ok(Arc::new(Dialer::new(
            ep,
            peers,
            self.default_peer.clone(),
            self.keycard.clone(),
            &Limits::default(),
        )))
    }
}

/// Build a mesh endpoint through `host/netpaths`, with only the mesh
/// ALPN.
pub async fn endpoint(
    relay: Option<iroh::RelayUrl>,
    discovery: Option<literate_netpaths::Url>,
    secret: Option<iroh::SecretKey>,
) -> Result<Endpoint, String> {
    let mut b = literate_netpaths::builder(relay, discovery).alpns(vec![ALPN.to_vec()]);
    if let Some(k) = secret {
        b = b.secret_key(k);
    }
    b.bind().await.map_err(|e| format!("endpoint bind: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn udp_sockets_bind_on_the_target_side() {
        assert_eq!(
            local_bind_for("127.0.0.1:53".parse().unwrap()),
            "127.0.0.1:0".parse().unwrap()
        );
        assert_eq!(
            local_bind_for("10.0.0.2:53".parse().unwrap()),
            "0.0.0.0:0".parse().unwrap()
        );
        assert_eq!(
            local_bind_for("[::1]:53".parse().unwrap()),
            "[::1]:0".parse().unwrap()
        );
        assert_eq!(
            local_bind_for("[fd00::2]:53".parse().unwrap()),
            "[::]:0".parse().unwrap()
        );
    }
}
