//! The native side of the web UI's transport bridge.
//!
//! In a browser the web UI reaches the keeper through `literate-net`, iroh
//! compiled to wasm. A browser has no UDP socket, so every byte goes over
//! the relay's WebSocket. In the Android shell the same UI runs in a
//! WebView, and its `literate-net` import resolves to a shim
//! (`host/web/src/native/net.ts`) that forwards each call here. This crate
//! runs real iroh on a native tokio runtime: direct UDP paths, hole
//! punching, the relay only as a fallback.
//!
//! The surface is literate-net's, one op per method (`Endpoint`, `Conn`,
//! `Stream`, `verifySig`), with the same framing (u32 big-endian length,
//! 16 MiB ceiling), the same ALPN and the same idle timeout. Objects live
//! in a handle table; the shim holds the numbers.
//!
//! The wire between shim and bridge is JSON text, because a WebView's
//! JavaScript interface passes strings:
//!
//! - `call(msg)` starts an async op: `{"id": 7, "op": "connect", "h": 1,
//!   "ticket": "..."}`. Its answer arrives later from `next_batch` as
//!   `{"id": 7, "ok": ...}` or `{"id": 7, "err": "..."}`.
//! - `call_sync(msg)` runs a sync op (`ticket`, `sign`, `remote`, `path`,
//!   `dsend`, `close`, `free`, `reset`, `verify`) and returns `{"ok": ...}` or
//!   `{"err": ...}` at once.
//! - Bytes travel as standard base64 in a `b` field.
//!
//! Ordering: `send`, `recv` and `finish` on one stream are queued in the
//! order `call` receives them, and one task per stream half serves each
//! queue. A read never sits under a `select!` or a timeout, so it cannot
//! stop mid-frame (AGENTS.md, "Async stream cancel-safety").

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use data_encoding::{BASE64, BASE64URL_NOPAD, HEXLOWER, HEXLOWER_PERMISSIVE};
use iroh::endpoint::{presets, transports::{FourTuple, PathSelection, PathSelectionContext, PathSelector}, QuicTransportConfig};
use iroh::{EndpointAddr, EndpointId, RelayMode, RelayUrl, SecretKey, Signature, TransportAddr, Watcher};
use serde_json::{json, Value};
use tokio::sync::mpsc as tmpsc;


/// Emulator path policy: the relay is the only network shape the Android
/// emulator can be trusted to keep. Its virtual network can probe the
/// host's LAN and then blackhole frames during migration; when loopback
/// rewriting is active, choose the relay path whenever one is open.
/// Physical devices keep iroh's default direct-path selector.
#[derive(Debug)]
struct RelayOnLoopbackAlias;

impl PathSelector for RelayOnLoopbackAlias {
    fn select(&self, ctx: &PathSelectionContext<'_>) -> PathSelection {
        let mut out = PathSelection::none();
        if let Some(path) = ctx.paths().find(|p| matches!(p.network_path(), FourTuple::Relay { .. })) {
            out.set(&path);
        }
        out
    }
}

const ALPN: &[u8] = b"lit/page-sync/1";
/// The frame ceiling, the same as literate-net's and the keeper's.
const MAX_FRAME: u32 = 16 * 1024 * 1024;
/// Conn-level idle timeout. Negotiated min against the peer, so the
/// keeper sets the same value. 600s lives through two missed beats of the
/// keeper's 240s keep-alive, which is the only beat a lean client hears,
/// and through a backgrounded tab's once-a-minute timer throttle.
const CONN_MAX_IDLE: Duration = Duration::from_secs(600);
/// The conn-wide QUIC keep-alive. Longer than `CONN_MAX_IDLE`, so it never
/// fires: path keep-alives beat in the foreground (iroh's 5s), and a lean
/// endpoint relies on the keeper's beat (`Heartbeat`).
const CONN_KEEP_ALIVE: Duration = Duration::from_secs(3600);
/// How long a lean endpoint waits, with nothing from the relay, before
/// it pings the relay itself.
const LEAN_BEAT: Duration = Duration::from_secs(270);
/// The relay value that turns the relay off and skips address lookup.
/// Only tests use it: two bridges on one machine dial by direct address.
pub const NO_RELAY: &str = "-";
/// A batch from `next_batch` stops growing past this many bytes.
const BATCH_BYTES: usize = 4 << 20;

#[derive(Clone, Debug, Default)]
pub struct Config {
    /// The address at which this device reaches the build machine's
    /// loopback. The Android emulator sees the host's 127.0.0.1 as
    /// 10.0.2.2. When set, a loopback host in a relay URL or a ticket is
    /// rewritten to it, so the devnet's `library.json` (which names
    /// `127.0.0.1`) works unchanged from the emulator.
    pub loopback_alias: Option<IpAddr>,
}

pub struct Bridge {
    rt: tokio::runtime::Runtime,
    shared: Arc<Shared>,
    out_rx: Mutex<mpsc::Receiver<String>>,
}

struct Shared {
    out: mpsc::Sender<String>,
    objs: Mutex<Objs>,
    cfg: Config,
}

#[derive(Default)]
struct Objs {
    next: u64,
    map: HashMap<u64, Obj>,
}

#[derive(Clone)]
enum Obj {
    Ep(iroh::Endpoint),
    Conn(Arc<Conn>),
    Stream(Arc<Stream>),
}

type R = Result<Value, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

impl Bridge {
    pub fn new(cfg: Config) -> std::io::Result<Bridge> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("nina-bridge")
            .enable_all()
            .build()?;
        let (out, out_rx) = mpsc::channel();
        Ok(Bridge {
            rt,
            shared: Arc::new(Shared { out, objs: Mutex::new(Objs::default()), cfg }),
            out_rx: Mutex::new(out_rx),
        })
    }

    /// Start an async op. The answer comes back through `next_batch`.
    pub fn call(&self, msg: &str) {
        let v: Value = match serde_json::from_str(msg) {
            Ok(v) => v,
            Err(e) => {
                // No id to answer: the shim never sends bad JSON, so this
                // is a bug on its side. Say so on the outbox anyway.
                self.shared.reply(Value::Null, Err(format!("bridge: bad message: {e}")));
                return;
            }
        };
        let id = v.get("id").cloned().unwrap_or(Value::Null);
        // Stream ops queue in call order on the stream's own task.
        match op(&v) {
            "send" | "finish" => {
                let r = self.shared.stream(&v).and_then(|s| {
                    let item = if op(&v) == "send" {
                        WItem::Frame(bytes_of(&v)?, id.clone())
                    } else {
                        WItem::Finish(id.clone())
                    };
                    s.wtx.send(item).map_err(|_| "stream closed".to_string())
                });
                if let Err(e) = r {
                    self.shared.reply(id, Err(e));
                }
                return;
            }
            "recv" => {
                let r = self
                    .shared
                    .stream(&v)
                    .and_then(|s| s.rtx.send(id.clone()).map_err(|_| "stream closed".to_string()));
                if let Err(e) = r {
                    self.shared.reply(id, Err(e));
                }
                return;
            }
            _ => {}
        }
        let sh = self.shared.clone();
        self.rt.spawn(async move {
            let r = sh.run(&v).await;
            sh.reply(id, r);
        });
    }

    /// Run a sync op and return `{"ok": ...}` or `{"err": ...}`.
    pub fn call_sync(&self, msg: &str) -> String {
        let _g = self.rt.enter();
        let r = serde_json::from_str::<Value>(msg)
            .map_err(err)
            .and_then(|v| self.shared.run_sync(&v));
        match r {
            Ok(v) => json!({ "ok": v }).to_string(),
            Err(e) => json!({ "err": e }).to_string(),
        }
    }

    /// The answers that are ready, as one JSON array, or None after
    /// `timeout` with nothing ready. One reader at a time.
    pub fn next_batch(&self, timeout: Duration) -> Option<String> {
        let rx = self.out_rx.lock().unwrap();
        let first = rx.recv_timeout(timeout).ok()?;
        let mut s = String::with_capacity(first.len() + 2);
        s.push('[');
        s.push_str(&first);
        let mut total = first.len();
        while total < BATCH_BYTES {
            match rx.try_recv() {
                Ok(m) => {
                    s.push(',');
                    total += m.len();
                    s.push_str(&m);
                }
                Err(_) => break,
            }
        }
        s.push(']');
        Some(s)
    }
}

fn op(v: &Value) -> &str {
    v.get("op").and_then(Value::as_str).unwrap_or("")
}

fn str_of<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or("")
}

fn bytes_of(v: &Value) -> Result<Vec<u8>, String> {
    BASE64.decode(str_of(v, "b").as_bytes()).map_err(err)
}

fn b64(b: &[u8]) -> Value {
    Value::String(BASE64.encode(b))
}

impl Shared {
    fn reply(&self, id: Value, r: R) {
        let m = match r {
            Ok(v) => json!({ "id": id, "ok": v }),
            Err(e) => json!({ "id": id, "err": e }),
        };
        // The receiver lives as long as the Bridge; a send after that has
        // nobody to tell.
        let _ = self.out.send(m.to_string());
    }

    fn insert(&self, o: Obj) -> u64 {
        let mut objs = self.objs.lock().unwrap();
        objs.next += 1;
        let h = objs.next;
        objs.map.insert(h, o);
        h
    }

    fn get(&self, v: &Value) -> Result<Obj, String> {
        let h = v.get("h").and_then(Value::as_u64).ok_or("bridge: no handle")?;
        self.objs.lock().unwrap().map.get(&h).cloned().ok_or_else(|| format!("bridge: handle {h} is gone"))
    }

    fn ep(&self, v: &Value) -> Result<iroh::Endpoint, String> {
        match self.get(v)? {
            Obj::Ep(e) => Ok(e),
            _ => Err("bridge: not an endpoint".into()),
        }
    }

    fn conn(&self, v: &Value) -> Result<Arc<Conn>, String> {
        match self.get(v)? {
            Obj::Conn(c) => Ok(c),
            _ => Err("bridge: not a conn".into()),
        }
    }

    fn stream(&self, v: &Value) -> Result<Arc<Stream>, String> {
        match self.get(v)? {
            Obj::Stream(s) => Ok(s),
            _ => Err("bridge: not a stream".into()),
        }
    }

    fn run_sync(&self, v: &Value) -> R {
        match op(v) {
            "ticket" => {
                let addr = self.ep(v)?.addr();
                let bytes = postcard::to_allocvec(&addr).map_err(err)?;
                Ok(Value::String(BASE64URL_NOPAD.encode(&bytes)))
            }
            "sign" => Ok(b64(&self.ep(v)?.secret_key().sign(&bytes_of(v)?).to_bytes())),
            // r[impl net.heartbeat.lean]
            "lean" => {
                let lean = v.get("on").and_then(Value::as_bool).unwrap_or(false);
                self.ep(v)?.set_heartbeat(if lean {
                    iroh::endpoint::Heartbeat::Lean(LEAN_BEAT)
                } else {
                    iroh::endpoint::Heartbeat::Default
                });
                Ok(Value::Bool(lean))
            }
            // The shell's own switch for every endpoint, because a page in
            // the background can be frozen before it hears that it is hidden.
            // r[impl host.android.lean-shell]
            "lean-all" => {
                let lean = v.get("on").and_then(Value::as_bool).unwrap_or(false);
                let eps: Vec<iroh::Endpoint> = self
                    .objs
                    .lock()
                    .unwrap()
                    .map
                    .values()
                    .filter_map(|o| match o {
                        Obj::Ep(e) => Some(e.clone()),
                        _ => None,
                    })
                    .collect();
                for ep in &eps {
                    ep.set_heartbeat(if lean {
                        iroh::endpoint::Heartbeat::Lean(LEAN_BEAT)
                    } else {
                        iroh::endpoint::Heartbeat::Default
                    });
                }
                Ok(Value::from(eps.len()))
            }
            "remote" => {
                let c = self.conn(v)?;
                Ok(Value::String(c.state().remote_id(c.remote_hint).to_string()))
            }
            "path" => Ok(Value::String(self.conn(v)?.path_info())),
            "dsend" => {
                let data = bytes_of(v)?;
                self.conn(v)?.state().send_datagram(data.into()).map_err(err)?;
                Ok(Value::Null)
            }
            "close" => {
                self.conn(v)?.state().close(0u32.into(), b"lit-bye");
                Ok(Value::Null)
            }
            "free" => {
                let h = v.get("h").and_then(Value::as_u64).unwrap_or(0);
                self.objs.lock().unwrap().map.remove(&h);
                Ok(Value::Null)
            }
            // The page reloaded: close every endpoint and forget every
            // handle. Answers still in flight name ids the new page never
            // issued, so it ignores them.
            "reset" => {
                let map = std::mem::take(&mut self.objs.lock().unwrap().map);
                let n = map.len();
                for o in map.into_values() {
                    if let Obj::Ep(e) = o {
                        tokio::spawn(async move { e.close().await });
                    }
                }
                Ok(json!(n))
            }
            "verify" => {
                let sig = BASE64.decode(str_of(v, "sig").as_bytes()).map_err(err)?;
                Ok(Value::Bool(verify_sig(str_of(v, "pk"), &bytes_of(v)?, &sig)))
            }
            o => Err(format!("bridge: unknown sync op {o:?}")),
        }
    }

    async fn run(self: &Arc<Self>, v: &Value) -> R {
        match op(v) {
            "bind" => self.bind(str_of(v, "relay"), str_of(v, "secret")).await,
            "online" => {
                self.ep(v)?.online().await;
                Ok(Value::Null)
            }
            "offline" => {
                let ep = self.ep(v)?;
                let mut watcher = ep.home_relay_status();
                let mut value = watcher.get();
                loop {
                    if !value.is_empty() && !value.iter().any(|s| s.is_connected()) {
                        return Ok(Value::Null);
                    }
                    match watcher.updated().await {
                        Ok(v) => value = v,
                        Err(_) => return Ok(Value::Null),
                    }
                }
            }
            "connect" => {
                let ep = self.ep(v)?;
                let addr = alias_addr(parse_ticket(str_of(v, "ticket"))?, self.cfg.loopback_alias);
                let remote = addr.id;
                let connecting = ep.connect_with_opts(addr, ALPN, Default::default()).await.map_err(err)?;
                let state = match connecting.into_0rtt() {
                    Ok(z) => ConnState::Early(z),
                    Err(connecting) => ConnState::Live(connecting.await.map_err(err)?),
                };
                Ok(self.conn_obj(state, remote))
            }
            "accept" => {
                let ep = self.ep(v)?;
                loop {
                    let Some(incoming) = ep.accept().await else {
                        return Ok(Value::Null);
                    };
                    let Ok(accepting) = incoming.accept() else { continue };
                    let Ok(conn) = accepting.await else { continue };
                    let remote = conn.remote_id();
                    return Ok(self.conn_obj(ConnState::Live(conn), remote));
                }
            }
            "epclose" => {
                self.ep(v)?.close().await;
                Ok(Value::Null)
            }
            "settled" => self.conn(v)?.settled().await.map(Value::Bool),
            "open" => {
                let (send, recv) = self.conn(v)?.state().open_bi().await.map_err(err)?;
                Ok(self.stream_obj(send, recv))
            }
            "acceptstream" => {
                let (send, recv) = self.conn(v)?.state().accept_bi().await.map_err(err)?;
                Ok(self.stream_obj(send, recv))
            }
            "drecv" => {
                let b = self.conn(v)?.state().read_datagram().await.map_err(err)?;
                Ok(b64(&b))
            }
            "closed" => Err(self.conn(v)?.state().closed().await.to_string()),
            o => Err(format!("bridge: unknown op {o:?}")),
        }
    }

    async fn bind(&self, relay: &str, secret: &str) -> R {
        let key = if secret.is_empty() {
            SecretKey::generate()
        } else {
            let raw = HEXLOWER_PERMISSIVE.decode(secret.as_bytes()).map_err(err)?;
            let raw: [u8; 32] = raw.try_into().map_err(|_| "secret key must be 32 bytes".to_string())?;
            SecretKey::from_bytes(&raw)
        };
        let transport = QuicTransportConfig::builder()
            .max_idle_timeout(Some(CONN_MAX_IDLE.try_into().map_err(err)?))
            .keep_alive_interval(CONN_KEEP_ALIVE)
            .build();
        let ep = if relay == NO_RELAY {
            iroh::Endpoint::builder(presets::Minimal)
                .secret_key(key)
                .transport_config(transport)
                .alpns(vec![ALPN.to_vec()])
                .relay_mode(RelayMode::Disabled)
                .clear_ip_transports()
                .bind_addr("127.0.0.1:0")
                .map_err(err)?
                .bind()
                .await
                .map_err(err)?
        } else {
            let mut b = iroh::Endpoint::builder(presets::N0)
                .secret_key(key)
                .transport_config(transport)
                .alpns(vec![ALPN.to_vec()]);
            let relay = alias_url(relay, self.cfg.loopback_alias);
            if !relay.is_empty() {
                let url: RelayUrl = relay.parse().map_err(err)?;
                b = b.relay_mode(RelayMode::custom([url]));
            }
            if self.cfg.loopback_alias.is_some() {
                b = b.path_selector(Arc::new(RelayOnLoopbackAlias));
            }
            b.bind().await.map_err(err)?
        };
        let id = ep.id().to_string();
        let secret = HEXLOWER.encode(&ep.secret_key().to_bytes());
        let h = self.insert(Obj::Ep(ep));
        Ok(json!({ "h": h, "id": id, "secret": secret }))
    }

    fn conn_obj(&self, state: ConnState, remote: EndpointId) -> Value {
        let c = Arc::new(Conn { state: Mutex::new(state), remote_hint: remote });
        let remote = c.state().remote_id(remote).to_string();
        let h = self.insert(Obj::Conn(c));
        json!({ "h": h, "remote": remote })
    }

    /// A stream and its two queue tasks. Must run inside the runtime.
    fn stream_obj(self: &Arc<Self>, mut send: iroh::endpoint::SendStream, mut recv: iroh::endpoint::RecvStream) -> Value {
        let (wtx, mut wrx) = tmpsc::unbounded_channel::<WItem>();
        let (rtx, mut rrx) = tmpsc::unbounded_channel::<Value>();
        let sh = self.clone();
        tokio::spawn(async move {
            while let Some(item) = wrx.recv().await {
                match item {
                    WItem::Frame(data, id) => {
                        let r = write_frame(&mut send, &data).await.map(|_| Value::Null);
                        sh.reply(id, r);
                    }
                    WItem::Finish(id) => {
                        let r = async {
                            send.finish().map_err(err)?;
                            send.stopped().await.map_err(err)?;
                            Ok(Value::Null)
                        }
                        .await;
                        sh.reply(id, r);
                    }
                }
            }
        });
        let sh = self.clone();
        tokio::spawn(async move {
            // One whole frame per request, never cancelled.
            while let Some(id) = rrx.recv().await {
                let r = read_frame(&mut recv).await.map(|o| o.map(|b| b64(&b)).unwrap_or(Value::Null));
                sh.reply(id, r);
            }
        });
        let h = self.insert(Obj::Stream(Arc::new(Stream { wtx, rtx })));
        json!({ "h": h })
    }
}

enum WItem {
    Frame(Vec<u8>, Value),
    Finish(Value),
}

struct Stream {
    wtx: tmpsc::UnboundedSender<WItem>,
    rtx: tmpsc::UnboundedSender<Value>,
}

/// Verify an `Endpoint::sign` signature under the endpoint id `pk`.
pub fn verify_sig(pk: &str, data: &[u8], sig: &[u8]) -> bool {
    let Ok(id) = pk.parse::<EndpointId>() else { return false };
    let Ok(sig) = Signature::try_from(sig) else { return false };
    id.verify(data, &sig).is_ok()
}

fn parse_ticket(ticket: &str) -> Result<EndpointAddr, String> {
    match ticket.parse::<EndpointId>() {
        Ok(id) => Ok(id.into()),
        Err(_) => {
            let bytes = BASE64URL_NOPAD.decode(ticket.as_bytes()).map_err(err)?;
            postcard::from_bytes(&bytes).map_err(err)
        }
    }
}

/// `url` with a loopback host (`localhost`, `127.0.0.1`, `[::1]`)
/// replaced by `alias`. Any other URL comes back unchanged.
pub fn alias_url(url: &str, alias: Option<IpAddr>) -> String {
    let Some(alias) = alias else { return url.to_string() };
    let Some((scheme, rest)) = url.split_once("://") else { return url.to_string() };
    let host_len = if rest.starts_with('[') {
        rest.find(']').map(|i| i + 1).unwrap_or(rest.len())
    } else {
        rest.find(['/', ':', '?']).unwrap_or(rest.len())
    };
    let host = &rest[..host_len];
    if !matches!(host, "localhost" | "127.0.0.1" | "[::1]") {
        return url.to_string();
    }
    let alias = match alias {
        IpAddr::V4(a) => a.to_string(),
        IpAddr::V6(a) => format!("[{a}]"),
    };
    format!("{scheme}://{alias}{}", &rest[host_len..])
}

/// A dial address with every loopback IP and loopback relay host moved
/// to `alias`. Other addresses stay as they are.
pub fn alias_addr(addr: EndpointAddr, alias: Option<IpAddr>) -> EndpointAddr {
    let Some(a) = alias else { return addr };
    // Loopback mode means the Android emulator. The host's LAN
    // interfaces inside a ticket are not the emulator's network, yet the
    // transport can probe one and park the conn on that black hole for
    // tens of seconds. Keep the relay and any rewritten loopback direct
    // path; physical devices keep the LAN paths they can actually use.
    let addrs = addr
        .addrs
        .into_iter()
        .filter(|t| !matches!(t, TransportAddr::Ip(sa) if !sa.ip().is_loopback()))
        .map(|t| match t {
            TransportAddr::Ip(sa) if sa.ip().is_loopback() => TransportAddr::Ip(SocketAddr::new(a, sa.port())),
            TransportAddr::Relay(u) => {
                let moved = alias_url(u.as_str(), Some(a));
                TransportAddr::Relay(moved.parse().unwrap_or(u))
            }
            other => other,
        })
        .collect();
    EndpointAddr { id: addr.id, addrs }
}

/// The same two states as literate-net's: an outgoing 0-RTT conn until
/// `settled`, then a live one.
#[derive(Clone)]
enum ConnState {
    Early(iroh::endpoint::OutgoingZeroRttConnection),
    Live(iroh::endpoint::Connection),
}

struct Conn {
    state: Mutex<ConnState>,
    remote_hint: EndpointId,
}

impl Conn {
    fn state(&self) -> ConnState {
        self.state.lock().unwrap().clone()
    }

    async fn settled(&self) -> Result<bool, String> {
        let ConnState::Early(z) = self.state() else { return Ok(true) };
        let (conn, accepted) = match z.handshake_completed().await.map_err(err)? {
            iroh::endpoint::ZeroRttStatus::Accepted(c) => (c, true),
            iroh::endpoint::ZeroRttStatus::Rejected(c) => (c, false),
        };
        *self.state.lock().unwrap() = ConnState::Live(conn);
        Ok(accepted)
    }

    fn path_info(&self) -> String {
        let ConnState::Live(conn) = self.state() else {
            return "selected=handshaking open=[]".to_string();
        };
        let paths = conn.paths();
        let kind = |p: iroh::endpoint::Path| match p.remote_addr() {
            TransportAddr::Ip(a) => format!("ip:{a}"),
            TransportAddr::Relay(u) => format!("relay:{u}"),
            TransportAddr::Custom(c) => format!("custom:{c}"),
            _ => "?".to_string(),
        };
        let open: Vec<String> = paths.iter().map(kind).collect();
        let selected = paths.iter().find(|p| p.is_selected()).map(kind).unwrap_or_else(|| "none".into());
        format!("selected={selected} open=[{}]", open.join(","))
    }
}

impl ConnState {
    fn open_bi(&self) -> iroh::endpoint::OpenBi<'_> {
        match self {
            Self::Early(c) => c.open_bi(),
            Self::Live(c) => c.open_bi(),
        }
    }

    fn accept_bi(&self) -> iroh::endpoint::AcceptBi<'_> {
        match self {
            Self::Early(c) => c.accept_bi(),
            Self::Live(c) => c.accept_bi(),
        }
    }

    fn read_datagram(&self) -> iroh::endpoint::ReadDatagram<'_> {
        match self {
            Self::Early(c) => c.read_datagram(),
            Self::Live(c) => c.read_datagram(),
        }
    }

    fn send_datagram(&self, data: bytes::Bytes) -> Result<(), iroh::endpoint::SendDatagramError> {
        match self {
            Self::Early(c) => c.send_datagram(data),
            Self::Live(c) => c.send_datagram(data),
        }
    }

    async fn closed(&self) -> iroh::endpoint::ConnectionError {
        match self {
            Self::Early(c) => c.closed().await,
            Self::Live(c) => c.closed().await,
        }
    }

    fn close(&self, code: iroh::endpoint::VarInt, reason: &[u8]) {
        match self {
            Self::Early(c) => c.close(code, reason),
            Self::Live(c) => c.close(code, reason),
        }
    }

    fn remote_id(&self, hint: EndpointId) -> EndpointId {
        match self {
            Self::Early(c) => c.remote_id().unwrap_or(hint),
            Self::Live(c) => c.remote_id(),
        }
    }
}

async fn write_frame(send: &mut iroh::endpoint::SendStream, data: &[u8]) -> Result<(), String> {
    let len = u32::try_from(data.len()).map_err(err)?;
    if len > MAX_FRAME {
        return Err(format!("frame too large: {len}"));
    }
    send.write_all(&len.to_be_bytes()).await.map_err(err)?;
    send.write_all(data).await.map_err(err)
}

/// The next frame, or None when the peer finished the stream at a frame
/// boundary.
async fn read_frame(recv: &mut iroh::endpoint::RecvStream) -> Result<Option<Vec<u8>>, String> {
    let mut hdr = [0u8; 4];
    if !read_full(recv, &mut hdr).await? {
        return Ok(None);
    }
    let len = u32::from_be_bytes(hdr);
    if len > MAX_FRAME {
        return Err(format!("frame too large: {len}"));
    }
    let mut buf = vec![0u8; len as usize];
    if !read_full(recv, &mut buf).await? && len > 0 {
        return Err("stream ended mid-frame".into());
    }
    Ok(Some(buf))
}

/// Fill `buf`. `Ok(false)` when the stream ended before the first byte.
async fn read_full(recv: &mut iroh::endpoint::RecvStream, buf: &mut [u8]) -> Result<bool, String> {
    let mut n = 0;
    while n < buf.len() {
        match recv.read(&mut buf[n..]).await.map_err(err)? {
            None | Some(0) if n == 0 => return Ok(false),
            None | Some(0) => return Err("stream truncated mid-frame".into()),
            Some(m) => n += m,
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests;
