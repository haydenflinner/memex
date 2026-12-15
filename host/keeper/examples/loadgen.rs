//! Keeper load generator (docs/load-test-2026-11-28.md).
//!
//! Many headless clients in one process, each its own iroh endpoint
//! (its own device key, as a browser tab is), speaking the keeper wire
//! (`proto.rs`) with real rosters and sealed envelopes from
//! `literate-seal`. By default every client is relay-only, as a
//! browser is: all its bytes cross the iroh relay and reach the keeper
//! through the keeper's one relay connection. `--direct` dials the
//! keeper's UDP socket instead, which takes the relay out of the path.
//!
//! LOCAL KEEPERS ONLY. Never point this at nina.family or any
//! production host. `tools/keeper-load/run.sh` starts a scratch relay
//! and keeper and runs this against them.
//!
//!   loadgen <scenario> --ticket T --relay URL [--direct]
//!           [--keeper-pid N] [--relay-pid N] [--keeper-dir D]
//!           [--keeper-log F] [--out results.jsonl]
//!           [--steps a,b,c] [--hold SECS] [--ramp-rate N/s] ...
//!
//! Scenarios (each a staircase: every step grows the load to the next
//! target, holds it, and prints one JSON line of measurements):
//!
//!   readers  N readers, each subscribed to `--subs` of `--pages`
//!            public pages (weighted toward page 0), while one writer
//!            writes `--live-rate` envelopes a second to the top pages.
//!   writers  N writer streams at one put per `--rate-ms`, each on its
//!            own public-write page, with `--readers-per-page` readers.
//!   blobs    N uploaders putting `--blob-bytes` sealed blobs back to
//!            back, and `--fetchers` fetchers per uploader.
//!   signups  new persons at N per second: a fresh device dials, sends
//!            its person genesis and one page genesis.
//!   idle     N connected clients that only keep their link alive
//!            (`--subs 1` adds one page sub each).

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use iroh::endpoint::{presets, Connection, QuicTransportConfig};
use iroh::{Endpoint, EndpointAddr, RelayMode, RelayUrl, SecretKey, TransportAddr};
use literate_keeper::proto::{b64, unb64, Who};
use literate_keeper::{encode_bounded, read_frame, write_raw, Frame, ALPN};
use literate_seal::boxkey::{BoxKey, History};
use literate_seal::envelope::{self, Cite, PageKey};
use literate_seal::identity::IdentityKey;
use literate_seal::roster::{
    self, device_slot, keycard_slot, make_epoch, Access, Body, Draft, Mode, Op, Principal,
    Recipient, Roster, Signer,
};
use tokio::sync::{mpsc, Semaphore};
use tokio::task::JoinHandle;

// ── measurements ───────────────────────────────────────────────────

const KINDS: [&str; 11] = [
    "chunk", "wrote", "deny", "rosterok", "roster", "blob", "blobok", "noblob", "hi", "other",
    "unknown",
];

struct Stats {
    rx: [AtomicU64; 11],
    rx_bytes: AtomicU64,
    tx_frames: AtomicU64,
    tx_bytes: AtomicU64,
    live: AtomicI64,
    counts: Mutex<BTreeMap<String, u64>>,
    lat: Mutex<BTreeMap<&'static str, Vec<f64>>>,
}

fn st() -> &'static Stats {
    static S: OnceLock<Stats> = OnceLock::new();
    S.get_or_init(|| Stats {
        rx: Default::default(),
        rx_bytes: AtomicU64::new(0),
        tx_frames: AtomicU64::new(0),
        tx_bytes: AtomicU64::new(0),
        live: AtomicI64::new(0),
        counts: Mutex::new(BTreeMap::new()),
        lat: Mutex::new(BTreeMap::new()),
    })
}

fn count(k: impl Into<String>) {
    *st().counts.lock().unwrap().entry(k.into()).or_default() += 1;
}

fn lat(k: &'static str, since: Instant) {
    let ms = since.elapsed().as_secs_f64() * 1000.0;
    st().lat.lock().unwrap().entry(k).or_default().push(ms);
}

/// Live envelopes' send times by envelope id: a reader that sees one
/// in a chunk records write-to-reader latency, the writer's `wrote`
/// records the put's ack time.
fn sent() -> &'static RwLock<HashMap<[u8; 32], Instant>> {
    static S: OnceLock<RwLock<HashMap<[u8; 32], Instant>>> = OnceLock::new();
    S.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Every 25th client's connection, for QUIC frame counts per client.
fn probes() -> &'static Mutex<Vec<Connection>> {
    static P: OnceLock<Mutex<Vec<Connection>>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(Vec::new()))
}

/// Summed QUIC counters of the probe connections: datagrams and frames
/// by type, each direction, as `name -> count`.
fn probe_stats() -> (usize, BTreeMap<String, f64>) {
    let ps = probes().lock().unwrap();
    let mut out = BTreeMap::new();
    let mut n = 0;
    for c in ps.iter().filter(|c| c.close_reason().is_none()) {
        n += 1;
        let s = c.stats();
        *out.entry("udp_tx".to_string()).or_default() += s.udp_tx.datagrams as f64;
        *out.entry("udp_rx".to_string()).or_default() += s.udp_rx.datagrams as f64;
        for (dir, fs) in [("tx", format!("{:?}", s.frame_tx)), ("rx", format!("{:?}", s.frame_rx))] {
            for part in fs.split([',', '{', '}']) {
                if let Some((k, v)) = part.split_once(':') {
                    if let Ok(v) = v.trim().parse::<f64>() {
                        *out.entry(format!("{dir}_{}", k.trim())).or_default() += v;
                    }
                }
            }
        }
    }
    (n, out)
}

fn debug() -> bool {
    static D: OnceLock<bool> = OnceLock::new();
    *D.get_or_init(|| std::env::var_os("LOADGEN_DEBUG").is_some())
}

fn kind_ix(f: &Frame) -> usize {
    match f {
        Frame::Chunk { .. } => 0,
        Frame::Wrote { .. } => 1,
        Frame::Deny { .. } => 2,
        Frame::RosterOk { .. } => 3,
        Frame::Roster { .. } => 4,
        Frame::Blob { .. } => 5,
        Frame::BlobOk { .. } => 6,
        Frame::Noblob { .. } => 7,
        Frame::Hi { .. } => 8,
        Frame::Unknown => 10,
        _ => 9,
    }
}

/// Pseudo-random bytes (the content never matters: envelopes are
/// ciphertext and the keeper compresses nothing).
fn rand_bytes(n: usize) -> Vec<u8> {
    static CTR: AtomicU64 = AtomicU64::new(0);
    let mut h = blake3::Hasher::new();
    h.update(&CTR.fetch_add(1, Relaxed).to_le_bytes());
    h.update(&std::process::id().to_le_bytes());
    h.update(&(Instant::now().elapsed().as_nanos() as u64).to_le_bytes());
    h.update(&format!("{:?}", std::time::SystemTime::now()).into_bytes());
    let mut out = vec![0u8; n];
    h.finalize_xof().fill(&mut out);
    out
}

fn rand32() -> [u8; 32] {
    rand_bytes(32).try_into().unwrap()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

// ── config ─────────────────────────────────────────────────────────

struct Cfg {
    addr: EndpointAddr,
    relay: Option<RelayUrl>,
    direct: bool,
    args: HashMap<String, String>,
}

impl Cfg {
    fn get<T: std::str::FromStr>(&self, k: &str, dflt: T) -> T {
        self.args
            .get(k)
            .and_then(|v| v.parse().ok())
            .unwrap_or(dflt)
    }
    fn list(&self, k: &str, dflt: &str) -> Vec<f64> {
        self.args
            .get(k)
            .map(String::as_str)
            .unwrap_or(dflt)
            .split(',')
            .filter_map(|s| s.trim().parse().ok())
            .collect()
    }
}

// ── one client link ────────────────────────────────────────────────

type Handler = Box<dyn FnMut(&Frame) + Send>;

struct Link {
    tx: mpsc::UnboundedSender<Vec<u8>>,
    conn: Connection,
    ep: Endpoint,
    tasks: Vec<JoinHandle<()>>,
    up: Arc<AtomicBool>,
}

impl Link {
    fn send(&self, f: &Frame) {
        if let Ok(b) = encode_bounded(f) {
            st().tx_frames.fetch_add(1, Relaxed);
            st().tx_bytes.fetch_add(b.len() as u64 + 4, Relaxed);
            let _ = self.tx.send(b);
        }
    }
    fn is_up(&self) -> bool {
        self.up.load(Relaxed)
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
        self.conn.close(0u32.into(), b"bye");
        let ep = self.ep.clone();
        tokio::spawn(async move { ep.close().await });
    }
}

/// Dial the keeper as device `secret`, say `hi`, wait for the keeper's,
/// then pump frames: each inbound frame goes to `h`, then to `fwd`.
async fn dial(
    cfg: &Cfg,
    secret: SecretKey,
    name: &str,
    mut h: Handler,
    fwd: Option<mpsc::UnboundedSender<Frame>>,
) -> Result<Link, String> {
    let t0 = Instant::now();
    let tc = QuicTransportConfig::builder()
        .max_idle_timeout(Some(Duration::from_secs(150).try_into().unwrap()))
        .build();
    let b = Endpoint::builder(presets::Minimal)
        .secret_key(secret)
        .transport_config(tc);
    let b = match (&cfg.relay, cfg.direct) {
        (_, true) | (None, _) => b.relay_mode(RelayMode::Disabled),
        (Some(r), false) => b
            .relay_mode(RelayMode::custom([r.clone()]))
            .clear_ip_transports(),
    };
    let ep = tokio::time::timeout(Duration::from_secs(15), b.bind())
        .await
        .map_err(|_| "bind-timeout".to_string())?
        .map_err(|e| format!("bind: {e}"))?;
    let conn = tokio::time::timeout(Duration::from_secs(15), ep.connect(cfg.addr.clone(), ALPN))
        .await
        .map_err(|_| "dial-timeout".to_string())?
        .map_err(|e| format!("dial: {e}"))?;
    let (mut send, mut recv) = tokio::time::timeout(Duration::from_secs(15), conn.open_bi())
        .await
        .map_err(|_| "open_bi-timeout".to_string())?
        .map_err(|e| format!("open_bi: {e}"))?;
    let hi = encode_bounded(&Frame::Hi {
        v: 8,
        who: Who {
            tab: name.into(),
            name: name.into(),
            hue: 0.0,
        },
        host: None,
        devnet: false,
        push: None,
        crypto: None,
    })
    .unwrap();
    tokio::time::timeout(Duration::from_secs(15), write_raw(&mut send, &hi))
        .await
        .map_err(|_| "hi-write-timeout".to_string())?
        .map_err(|e| format!("hi: {e}"))?;
    // The whole link is dropped on a timeout, so cutting a read short
    // here can't desync a stream anyone reads again.
    match tokio::time::timeout(Duration::from_secs(15), read_frame(&mut recv)).await {
        Ok(Ok(Some(Frame::Hi { .. }))) => {}
        Ok(Ok(Some(_))) => return Err("first-frame-not-hi".into()),
        Ok(Ok(None)) => return Err("eof-before-hi".into()),
        Ok(Err(e)) => return Err(format!("bad-hi: {e}")),
        Err(_) => return Err("hi-timeout".into()),
    }
    lat("connect", t0);
    if st().live.fetch_add(1, Relaxed) % 25 == 0 {
        probes().lock().unwrap().push(conn.clone());
    }
    let up = Arc::new(AtomicBool::new(true));
    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
    let writer = tokio::spawn(async move {
        while let Some(b) = rx.recv().await {
            if write_raw(&mut send, &b).await.is_err() {
                break;
            }
        }
    });
    let up2 = up.clone();
    let rconn = conn.clone();
    let reader = tokio::spawn(async move {
        let why = loop {
            match read_frame(&mut recv).await {
                Ok(Some(f)) => {
                    st().rx[kind_ix(&f)].fetch_add(1, Relaxed);
                    match &f {
                        Frame::Chunk { bytes, .. } | Frame::Blob { bytes, .. } => {
                            st().rx_bytes.fetch_add(bytes.len() as u64, Relaxed);
                        }
                        Frame::Deny { hint, key, .. } => {
                            let what = if key.starts_with("blob:") {
                                "blob"
                            } else if key.starts_with("roster:") {
                                "roster"
                            } else {
                                "page"
                            };
                            count(format!("deny:{what}:{}", hint.as_deref().unwrap_or("-")));
                        }
                        _ => {}
                    }
                    h(&f);
                    if let Some(fw) = &fwd {
                        let _ = fw.send(f);
                    }
                }
                Ok(None) => break "eof",
                Err(_) => break "bad-frame",
            }
        };
        if up2.swap(false, Relaxed) {
            st().live.fetch_sub(1, Relaxed);
            let reason = rconn
                .close_reason()
                .map(|r| {
                    let s = format!("{r}");
                    s.split(':').next().unwrap_or("").chars().take(40).collect::<String>()
                })
                .unwrap_or_default();
            count(format!("drop:{why}:{reason}"));
        }
    });
    // The web transport's keepalive: a datagram every 10 s.
    let kconn = conn.clone();
    let ka = tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(10)).await;
            if kconn.send_datagram(bytes::Bytes::from_static(b"ka")).is_err() {
                break;
            }
        }
    });
    Ok(Link {
        tx,
        conn,
        ep,
        tasks: vec![writer, reader, ka],
        up,
    })
}

/// The first forwarded frame `pred` takes, or the `deny` of the
/// request named `id` (a page, `roster:` + id or `blob:` + id).
async fn await_frame(
    rx: &mut mpsc::UnboundedReceiver<Frame>,
    secs: u64,
    id: &str,
    pred: impl Fn(&Frame) -> bool,
) -> Result<Frame, String> {
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, rx.recv()).await {
            Ok(Some(Frame::Deny { hint, key, .. }))
                if key == id || key.strip_prefix("roster:") == Some(id) || key.strip_prefix("blob:") == Some(id) =>
            {
                return Err(format!("deny:{}", hint.unwrap_or_default()))
            }
            Ok(Some(f)) if pred(&f) => return Ok(f),
            Ok(Some(_)) => {}
            Ok(None) => return Err("link closed".into()),
            Err(_) => return Err("timeout".into()),
        }
    }
}

// ── persons, pages, envelopes ──────────────────────────────────────

struct Me {
    dev: IdentityKey,
    ro: Roster,
}

impl Me {
    fn signer(&self) -> Signer {
        Signer::Device {
            device: self.dev.device_id(),
            person: self.ro.id.clone(),
            as_of: self.ro.seq(),
        }
    }
    fn secret(&self) -> SecretKey {
        SecretKey::from_bytes(&self.dev.seed_bytes())
    }
}

/// A new person's genesis op, built as a browser builds it.
fn new_person(name: &str) -> (Me, Op) {
    let keycard = IdentityKey::from_seed(&rand32());
    let dev = IdentityKey::from_seed(&rand32());
    let bk = BoxKey::mint(0);
    let to = [
        Recipient::ed(device_slot(&dev.device_id()), &dev.device_id()).unwrap(),
        Recipient::ed(keycard_slot(&keycard.device_id()), &keycard.device_id()).unwrap(),
    ];
    let key = make_epoch(
        &keycard.device_id(),
        0,
        bk.secret(),
        Some(bk.public()),
        &to,
        &History::default(),
        false,
    )
    .unwrap();
    let op = Draft::genesis(
        &keycard.device_id(),
        now_ms(),
        Body::Person {
            keycard: keycard.device_id(),
            device: dev.device_id(),
            name: name.into(),
            index: roster::new_id(),
            key,
            bot: false,
            controller: None,
        },
    )
    .sign(
        Signer::Keycard {
            keycard: keycard.device_id(),
        },
        &keycard,
    );
    let ro = Roster::genesis(&op, &roster::Alone, Mode::Replay).unwrap();
    (Me { dev, ro }, op)
}

/// A page `me` administers, opened to `access` (key published so any
/// reader opens it): the roster, its key, and the ops to send.
fn new_page(me: &Me, access: Access) -> (Roster, [u8; 32], Vec<Op>) {
    let mut res: BTreeMap<String, Roster> = BTreeMap::new();
    res.insert(me.ro.id.clone(), me.ro.clone());
    let id = roster::new_id();
    let k = PageKey::mint(0).key;
    let to = [Recipient::member(&Principal::Person(me.ro.id.clone()), &res).unwrap()];
    let key = make_epoch(&id, 0, &k, None, &to, &History::default(), false).unwrap();
    let g = Draft::genesis(
        &id,
        now_ms(),
        Body::Page {
            admin: me.ro.id.clone(),
            key,
        },
    )
    .sign(me.signer(), &me.dev);
    let mut pg = Roster::genesis(&g, &res, Mode::Replay).unwrap();
    let mut ops = vec![g];
    if access != Access::None {
        let op = pg
            .next(
                now_ms(),
                Body::Public {
                    access,
                    open: Some(b64(&k)),
                    rotate: None,
                },
            )
            .sign(me.signer(), &me.dev);
        pg.append(op.clone(), &res, Mode::Replay).unwrap();
        ops.push(op);
    }
    (pg, k, ops)
}

fn roster_frame(id: &str, ops: Vec<Op>) -> Frame {
    Frame::Roster {
        id: id.to_string(),
        ops,
        more: None,
        missing: None,
        wipe: None,
        capability: None,
        push: false,
    }
}

/// A sealed write of `pt` by `me` to page `pg`.
fn put_frame(me: &Me, pg: &Roster, k: &[u8; 32], pt: &[u8]) -> ([u8; 32], Frame) {
    let cite = Cite {
        person: me.ro.id.clone(),
        as_of: me.ro.seq(),
        roster: pg.seq(),
        via: None,
    };
    let env = envelope::seal(
        &PageKey {
            epoch: pg.key().epoch,
            key: *k,
        },
        &pg.id,
        &me.dev,
        &cite,
        pt,
    )
    .unwrap();
    let id = envelope::id_of(&env).unwrap();
    (
        id,
        Frame::Put {
            key: pg.id.clone(),
            bytes: b64(&env),
            capability: None,
            push: false,
        },
    )
}

/// A person on its own link with its genesis landed.
async fn person_link(cfg: &Cfg, name: &str) -> Result<(Me, Link, mpsc::UnboundedReceiver<Frame>), String> {
    let (me, g) = new_person(name);
    let (ftx, mut frx) = mpsc::unbounded_channel();
    let link = dial(cfg, me.secret(), name, writer_handler(), Some(ftx)).await?;
    link.send(&roster_frame(&me.ro.id, vec![g]));
    let id = me.ro.id.clone();
    await_frame(&mut frx, 30, &id, |f| matches!(f, Frame::RosterOk { id: i, .. } if *i == id)).await?;
    Ok((me, link, frx))
}

/// Send a page's ops and wait for `rosterok`.
async fn land_page(
    link: &Link,
    frx: &mut mpsc::UnboundedReceiver<Frame>,
    pg: &Roster,
    ops: Vec<Op>,
) -> Result<(), String> {
    link.send(&roster_frame(&pg.id, ops));
    let id = pg.id.clone();
    await_frame(frx, 30, &id, |f| matches!(f, Frame::RosterOk { id: i, .. } if *i == id))
        .await
        .map(|_| ())
}

/// The reader handler: catch-up latency per page (sub sent → the
/// serve's last chunk) and write-to-reader latency per live envelope.
fn reader_handler(pending: Arc<Mutex<HashMap<String, Instant>>>) -> Handler {
    Box::new(move |f| {
        if let Frame::Chunk { key, bytes, more, .. } = f {
            if debug() {
                eprintln!("chunk {} {} {:?}", &key[..8], bytes.len(), more);
            }
            // A chunk of the first serve is catch-up, not a live push:
            // its envelopes were written before this reader came.
            let catching_up = {
                let mut p = pending.lock().unwrap();
                match (p.contains_key(key), more.is_none()) {
                    (true, true) => {
                        lat("catchup", p.remove(key).unwrap());
                        true
                    }
                    (true, false) => true,
                    _ => false,
                }
            };
            if !catching_up {
                if let Ok(raw) = unb64(bytes) {
                    let s = sent().read().unwrap();
                    let mut i = 0;
                    while i + 4 <= raw.len() {
                        let n = u32::from_le_bytes(raw[i..i + 4].try_into().unwrap()) as usize;
                        if let Some(id) = raw.get(i + 4..i + 4 + n).and_then(envelope::id_of) {
                            if let Some(t0) = s.get(&id) {
                                lat("w2r", *t0);
                            }
                        }
                        i += 4 + n;
                    }
                }
            }
        }
    })
}

fn writer_handler() -> Handler {
    Box::new(|f| {
        if let Frame::Wrote { id: Some(id), .. } = f {
            if let Ok(raw) = literate_seal::unhex(id) {
                if let Ok(id) = <[u8; 32]>::try_from(raw.as_slice()) {
                    if let Some(t0) = sent().read().unwrap().get(&id) {
                        lat("put_ack", *t0);
                    }
                }
            }
        }
    })
}

/// A reader: an anonymous device that subscribes to `pages`.
async fn spawn_reader(cfg: Arc<Cfg>, pages: Vec<String>, n: usize) -> Result<Link, String> {
    let pending = Arc::new(Mutex::new(HashMap::new()));
    let name = format!("r{n}");
    let link = dial(&cfg, SecretKey::from_bytes(&rand32()), &name, reader_handler(pending.clone()), None).await?;
    for p in pages {
        pending.lock().unwrap().insert(p.clone(), Instant::now());
        link.send(&Frame::Sub {
            key: p,
            tip: String::new(),
            link: None,
        });
    }
    Ok(link)
}

/// One live writer stream: a put every `period` until `stop`.
fn spawn_writer(link: Arc<Link>, me: Arc<Me>, pg: Arc<(Roster, [u8; 32])>, period: Duration, bytes: usize, stop: Arc<AtomicBool>) {
    tokio::spawn(async move {
        // Jitter the phase so streams don't fire in lockstep.
        let j = (rand32()[0] as u64 * period.as_millis() as u64) / 256;
        tokio::time::sleep(Duration::from_millis(j)).await;
        let mut iv = tokio::time::interval(period);
        iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            iv.tick().await;
            if stop.load(Relaxed) || !link.is_up() {
                break;
            }
            let (id, f) = put_frame(&me, &pg.0, &pg.1, &rand_bytes(bytes));
            sent().write().unwrap().insert(id, Instant::now());
            link.send(&f);
        }
    });
}

// ── system sampling ────────────────────────────────────────────────

fn sh(cmd: &str) -> String {
    std::process::Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

/// (cumulative CPU seconds, RSS MB) of a pid, from `ps`.
fn proc_sample(pid: u32) -> Option<(f64, f64)> {
    let out = sh(&format!("ps -o time=,rss= -p {pid}"));
    let mut it = out.split_whitespace();
    let t = it.next()?;
    let rss: f64 = it.next()?.parse().ok()?;
    let mut secs = 0.0;
    for part in t.split(':') {
        secs = secs * 60.0 + part.replace('-', "").parse::<f64>().ok()?;
    }
    Some((secs, rss / 1024.0))
}

fn fds(pid: u32) -> u64 {
    sh(&format!("lsof -n -P -p {pid} 2>/dev/null | wc -l"))
        .trim()
        .parse::<u64>()
        .unwrap_or(1)
        .saturating_sub(1)
}

fn threads(pid: u32) -> u64 {
    sh(&format!("ps -M -p {pid} | wc -l"))
        .trim()
        .parse::<u64>()
        .unwrap_or(1)
        .saturating_sub(1)
}

fn mem_free_pct() -> f64 {
    let out = sh("memory_pressure 2>/dev/null | grep 'free percentage'");
    out.split(':')
        .nth(1)
        .and_then(|s| s.trim().trim_end_matches('%').parse().ok())
        .unwrap_or(100.0)
}

fn dir_bytes(dir: &str) -> (u64, u64) {
    let len = |f: &str| std::fs::metadata(format!("{dir}/{f}")).map(|m| m.len()).unwrap_or(0);
    (len("keeper.db"), len("keeper.db-wal"))
}

/// Keeper log lines since `from`, bucketed by kind.
fn log_kinds(path: &str, from: &mut u64) -> BTreeMap<String, u64> {
    let mut out = BTreeMap::new();
    let Ok(all) = std::fs::read(path) else {
        return out;
    };
    let start = (*from as usize).min(all.len());
    *from = all.len() as u64;
    for line in String::from_utf8_lossy(&all[start..]).lines() {
        let k = if line.contains("conn from") || line.contains("hi from") {
            continue;
        } else if let Some(i) = line.find(" down (") {
            let r = &line[i + 7..];
            format!("down:{}", r.split(')').next().unwrap_or(""))
        } else if line.contains("f/s sustained") {
            "rate-cap".into()
        } else if line.contains("stopped reading") {
            "write-stall".into()
        } else if line.contains("accept_bi") {
            "accept_bi".into()
        } else if line.contains("handshake failed") {
            "handshake".into()
        } else if line.contains("re-dialed") {
            "redial".into()
        } else if line.contains("write to") {
            "write-failed".into()
        } else {
            // Ids and numbers vary per line; keep the words.
            let words: Vec<&str> = line
                .split_whitespace()
                .filter(|w| !(w.len() >= 8 && w.chars().all(|c| c.is_ascii_hexdigit())))
                .filter(|w| !w.chars().any(|c| c.is_ascii_digit()))
                .take(6)
                .collect();
            format!("other:{}", words.join(" "))
        };
        *out.entry(k).or_default() += 1;
    }
    out
}

struct Mon {
    keeper: Option<u32>,
    relay: Option<u32>,
    dir: Option<String>,
    log: Option<String>,
    log_at: u64,
    out: Option<String>,
    scenario: String,
    relay_metrics: Option<String>,
}

/// The relay's Prometheus counters (`relayserver_*_total`).
fn scrape(url: &str) -> BTreeMap<String, f64> {
    sh(&format!("curl -s --max-time 2 {url}"))
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let (k, v) = l.split_once(' ')?;
            let k = k.strip_prefix("relayserver_")?.strip_suffix("_total")?;
            Some((k.to_string(), v.trim().parse().ok()?))
        })
        .collect()
}

struct Snap {
    t: Instant,
    k: Option<(f64, f64)>,
    r: Option<(f64, f64)>,
    me: Option<(f64, f64)>,
    rx: u64,
    rx_by: [u64; 11],
    rx_bytes: u64,
    tx: u64,
    tx_bytes: u64,
    db: (u64, u64),
    counts: BTreeMap<String, u64>,
    relay_m: BTreeMap<String, f64>,
    probe: (usize, BTreeMap<String, f64>),
}

impl Mon {
    fn snap(&self) -> Snap {
        let rx_by: [u64; 11] = std::array::from_fn(|i| st().rx[i].load(Relaxed));
        Snap {
            t: Instant::now(),
            k: self.keeper.and_then(proc_sample),
            r: self.relay.and_then(proc_sample),
            me: proc_sample(std::process::id()),
            rx: rx_by.iter().sum(),
            rx_by,
            rx_bytes: st().rx_bytes.load(Relaxed),
            tx: st().tx_frames.load(Relaxed),
            tx_bytes: st().tx_bytes.load(Relaxed),
            db: self.dir.as_deref().map(dir_bytes).unwrap_or((0, 0)),
            counts: st().counts.lock().unwrap().clone(),
            relay_m: self.relay_metrics.as_deref().map(scrape).unwrap_or_default(),
            probe: probe_stats(),
        }
    }

    fn keeper_alive(&self) -> bool {
        self.keeper.map_or(true, |p| proc_sample(p).is_some())
    }

    /// Hold the load for `hold`, watching memory and the keeper. Returns
    /// (end snapshot, peak keeper RSS, min free %, why it stopped early).
    async fn hold(&self, hold: Duration) -> (f64, f64, Option<String>) {
        let end = Instant::now() + hold;
        let mut peak = 0.0f64;
        let mut minfree = 100.0f64;
        while Instant::now() < end {
            tokio::time::sleep(Duration::from_secs(2)).await;
            if let Some((_, rss)) = self.keeper.and_then(proc_sample) {
                peak = peak.max(rss);
            } else if self.keeper.is_some() {
                return (peak, minfree, Some("keeper died".into()));
            }
            let f = mem_free_pct();
            minfree = minfree.min(f);
            if f < 30.0 {
                return (peak, minfree, Some(format!("machine free memory {f}% < 30%")));
            }
        }
        (peak, minfree, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn report(
        &mut self,
        step: f64,
        c0: &BTreeMap<String, u64>,
        a: &Snap,
        b: &Snap,
        ramp_s: f64,
        peak: f64,
        minfree: f64,
        stop: &Option<String>,
        extra: serde_json::Value,
    ) -> serde_json::Value {
        let dt = b.t.duration_since(a.t).as_secs_f64().max(0.001);
        let cpu = |x: Option<(f64, f64)>, y: Option<(f64, f64)>| match (x, y) {
            (Some(x), Some(y)) => serde_json::json!({
                "cpu_pct": ((y.0 - x.0) / dt * 1000.0).round() / 10.0,
                "rss_mb": (y.1 * 10.0).round() / 10.0,
            }),
            _ => serde_json::Value::Null,
        };
        let mut lats = serde_json::Map::new();
        for (k, mut v) in std::mem::take(&mut *st().lat.lock().unwrap()) {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let q = |p: f64| {
                let i = ((v.len() as f64 - 1.0) * p).round() as usize;
                (v[i.min(v.len() - 1)] * 10.0).round() / 10.0
            };
            lats.insert(
                k.to_string(),
                serde_json::json!({"n": v.len(), "p50": q(0.5), "p95": q(0.95), "p99": q(0.99), "max": q(1.0)}),
            );
        }
        let mut counts = serde_json::Map::new();
        for (k, v) in &b.counts {
            let d = v - c0.get(k).copied().unwrap_or(0);
            if d > 0 {
                counts.insert(k.clone(), d.into());
            }
        }
        let mut rx_kinds = serde_json::Map::new();
        for i in 0..KINDS.len() {
            let d = b.rx_by[i] - a.rx_by[i];
            if d > 0 {
                rx_kinds.insert(KINDS[i].into(), ((d as f64 / dt * 10.0).round() / 10.0).into());
            }
        }
        let mut relay_m = serde_json::Map::new();
        for (k, v) in &b.relay_m {
            let d = v - a.relay_m.get(k).copied().unwrap_or(0.0);
            if d > 0.0 {
                relay_m.insert(format!("{k}_per_s"), ((d / dt * 10.0).round() / 10.0).into());
            }
        }
        // Per probed client per second, the busiest QUIC counters.
        let mut probe = serde_json::Map::new();
        if b.probe.0 > 0 {
            let mut d: Vec<(String, f64)> = b
                .probe
                .1
                .iter()
                .map(|(k, v)| (k.clone(), (v - a.probe.1.get(k).copied().unwrap_or(0.0)) / dt / b.probe.0 as f64))
                .filter(|(_, v)| *v > 0.01)
                .collect();
            d.sort_by(|x, y| y.1.partial_cmp(&x.1).unwrap());
            for (k, v) in d.into_iter().take(8) {
                probe.insert(k, ((v * 100.0).round() / 100.0).into());
            }
            probe.insert("probes".into(), b.probe.0.into());
        }
        let logk = self
            .log
            .clone()
            .map(|p| log_kinds(&p, &mut self.log_at))
            .unwrap_or_default();
        let v = serde_json::json!({
            "scenario": self.scenario,
            "step": step,
            "live": st().live.load(Relaxed),
            "ramp_s": (ramp_s * 10.0).round() / 10.0,
            "hold_s": (dt * 10.0).round() / 10.0,
            "keeper": cpu(a.k, b.k),
            "keeper_peak_rss_mb": peak,
            "keeper_fds": self.keeper.map(fds),
            "keeper_threads": self.keeper.map(threads),
            "relay": cpu(a.r, b.r),
            "relay_fds": self.relay.map(fds),
            "relay_metrics": relay_m,
            "client_quic_per_s": probe,
            "driver": cpu(a.me, b.me),
            "rx_fps": ((b.rx - a.rx) as f64 / dt).round(),
            "rx_by_kind_fps": rx_kinds,
            "tx_fps": ((b.tx - a.tx) as f64 / dt).round(),
            "rx_payload_mbps": (((b.rx_bytes - a.rx_bytes) as f64 / dt / 1e6) * 100.0).round() / 100.0,
            "tx_mbps": (((b.tx_bytes - a.tx_bytes) as f64 / dt / 1e6) * 100.0).round() / 100.0,
            "db_mb": ((b.db.0 + b.db.1) as f64 / 1e5).round() / 10.0,
            "wal_mb": (b.db.1 as f64 / 1e5).round() / 10.0,
            "db_growth_kbps": ((((b.db.0 + b.db.1) as f64) - ((a.db.0 + a.db.1) as f64)) / dt / 1e3 * 10.0).round() / 10.0,
            "lat_ms": lats,
            "events": counts,
            "keeper_log": logk,
            "mem_free_min_pct": minfree,
            "stopped": stop,
            "extra": extra,
        });
        println!("{v}");
        if let Some(path) = &self.out {
            use std::io::Write;
            if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                let _ = writeln!(f, "{v}");
            }
        }
        v
    }
}

/// Grow `have` toward `target` clients with `make`, at most `rate` new
/// dials a second and 64 in flight. Returns failures by reason.
async fn ramp<F, Fut>(target: usize, have: &mut Vec<Arc<Link>>, rate: f64, make: F)
where
    F: Fn(usize) -> Fut,
    Fut: std::future::Future<Output = Result<Link, String>> + Send + 'static,
{
    ramp_n(target, have, rate, inflight(), make).await
}

fn inflight() -> usize {
    std::env::var("LOADGEN_INFLIGHT").ok().and_then(|v| v.parse().ok()).unwrap_or(64)
}

async fn ramp_n<F, Fut>(target: usize, have: &mut Vec<Arc<Link>>, rate: f64, inflight: usize, make: F)
where
    F: Fn(usize) -> Fut,
    Fut: std::future::Future<Output = Result<Link, String>> + Send + 'static,
{
    let start = have.len();
    if target <= start {
        return;
    }
    let sem = Arc::new(Semaphore::new(inflight));
    let (tx, mut rx) = mpsc::unbounded_channel();
    let gap = Duration::from_secs_f64(1.0 / rate.max(0.1));
    let mut next = Instant::now();
    let spawned = Arc::new(AtomicU64::new(0));
    let sp = spawned.clone();
    let futs: Vec<Fut> = (start..target).map(&make).collect();
    tokio::spawn(async move {
        for fut in futs {
            let now = Instant::now();
            if next > now {
                tokio::time::sleep(next - now).await;
            }
            next += gap;
            let permit = sem.clone().acquire_owned().await.unwrap();
            sp.fetch_add(1, Relaxed);
            let tx = tx.clone();
            tokio::spawn(async move {
                let r = fut.await;
                drop(permit);
                let _ = tx.send(r);
            });
        }
    });
    let mut fails: BTreeMap<String, u64> = BTreeMap::new();
    let mut done = 0usize;
    let mut last = Instant::now();
    while done < target - start {
        match tokio::time::timeout(Duration::from_secs(5), rx.recv()).await {
            Ok(Some(Ok(l))) => {
                done += 1;
                have.push(Arc::new(l));
            }
            Ok(Some(Err(e))) => {
                done += 1;
                let k = format!("dialfail:{}", e.split(':').next().unwrap_or(&e));
                *fails.entry(k.clone()).or_default() += 1;
                count(k);
            }
            Ok(None) => break,
            Err(_) => {}
        }
        if last.elapsed() > Duration::from_secs(5) {
            last = Instant::now();
            eprintln!(
                "loadgen: ramp {} of {target} up, {} dials started, failed {fails:?}",
                have.len(),
                start as u64 + spawned.load(Relaxed)
            );
        }
    }
}

// ── scenarios ──────────────────────────────────────────────────────

/// Weighted page choice: page i with weight 1/(i+1), `k` distinct.
fn pick_pages(pages: &[String], k: usize, seed: u8) -> Vec<String> {
    let mut chosen = Vec::new();
    let w: Vec<f64> = (0..pages.len()).map(|i| 1.0 / (i as f64 + 1.0)).collect();
    let mut r = seed as u64 * 2654435761 + 12345;
    while chosen.len() < k.min(pages.len()) {
        r = r.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let total: f64 = (0..pages.len()).filter(|i| !chosen.contains(i)).map(|i| w[i]).sum();
        let mut x = (r >> 11) as f64 / (1u64 << 53) as f64 * total;
        for i in 0..pages.len() {
            if chosen.contains(&i) {
                continue;
            }
            x -= w[i];
            if x <= 0.0 {
                chosen.push(i);
                break;
            }
        }
    }
    chosen.into_iter().map(|i| pages[i].clone()).collect()
}

async fn run(cfg: Arc<Cfg>, scenario: &str, mut mon: Mon) {
    let steps = cfg.list("steps", "10,50");
    let hold = Duration::from_secs(cfg.get("hold", 20u64));
    let rate: f64 = cfg.get("ramp-rate", 100.0);
    let stop_p95: f64 = cfg.get("stop-p95-ms", 10_000.0);
    let stop_all = Arc::new(AtomicBool::new(false));
    let mut clients: Vec<Arc<Link>> = Vec::new();

    match scenario {
        "readers" | "idle" => {
            let npages: usize = cfg.get("pages", if scenario == "idle" { 1 } else { 10 });
            let history: usize = cfg.get("history", if scenario == "idle" { 1 } else { 20 });
            let hbytes: usize = cfg.get("history-bytes", 16 * 1024);
            let subs: usize = cfg.get("subs", if scenario == "idle" { 0 } else { 3 });
            let live_rate: f64 = cfg.get("live-rate", if scenario == "idle" { 0.0 } else { 1.0 });
            let live_bytes: usize = cfg.get("live-bytes", 400);
            let (me, wlink, mut frx) = person_link(&cfg, "author").await.expect("author");
            let mut pages = Vec::new();
            for _ in 0..npages {
                let (pg, k, ops) = new_page(&me, Access::Read);
                land_page(&wlink, &mut frx, &pg, ops).await.expect("page");
                for _ in 0..history {
                    let (_, f) = put_frame(&me, &pg, &k, &rand_bytes(hbytes));
                    wlink.send(&f);
                    await_frame(&mut frx, 30, &pg.id, |f| matches!(f, Frame::Wrote { .. }))
                        .await
                        .expect("history put");
                }
                pages.push((pg, k));
            }
            eprintln!("loadgen: {npages} pages × {history} envelopes of {hbytes} B written");
            drop(frx);
            let wlink = Arc::new(wlink);
            let me = Arc::new(me);
            // Live writes round-robin over the top 3 pages from one
            // device: the per-person-per-page cap is 120 a minute.
            if live_rate > 0.0 {
                let top: Vec<Arc<(Roster, [u8; 32])>> =
                    pages.iter().take(3).map(|p| Arc::new(p.clone())).collect();
                let per = Duration::from_secs_f64(top.len() as f64 / live_rate);
                for p in top {
                    spawn_writer(wlink.clone(), me.clone(), p, per, live_bytes, stop_all.clone());
                }
            }
            let ids: Arc<Vec<String>> = Arc::new(pages.iter().map(|p| p.0.id.clone()).collect());
            for &s in &steps {
                let a0 = Instant::now();
                let c0 = st().counts.lock().unwrap().clone();
                let cfg2 = cfg.clone();
                let ids2 = ids.clone();
                ramp(s as usize, &mut clients, rate, move |i| {
                    let cfg = cfg2.clone();
                    let mine = pick_pages(&ids2, subs, (i % 251) as u8);
                    async move { spawn_reader(cfg, mine, i).await }
                })
                .await;
                let ramp_s = a0.elapsed().as_secs_f64();
                let a = mon.snap();
                let (peak, minfree, stop) = mon.hold(hold).await;
                let b = mon.snap();
                let v = mon.report(s, &c0, &a, &b, ramp_s, peak, minfree, &stop, serde_json::json!({
                    "pages": npages, "history": history, "history_bytes": hbytes, "subs": subs,
                    "live_rate": live_rate, "live_bytes": live_bytes, "direct": cfg.direct,
                }));
                if stop.is_some() || knee(&v, stop_p95) {
                    break;
                }
            }
        }
        "writers" => {
            let rpp: usize = cfg.get("readers-per-page", 5);
            let period = Duration::from_millis(cfg.get("rate-ms", 800u64));
            let bytes: usize = cfg.get("live-bytes", 400);
            let spp: usize = cfg.get("streams-per-person", 4);
            let mut persons: Vec<(Arc<Me>, Arc<Link>, mpsc::UnboundedReceiver<Frame>)> = Vec::new();
            let mut streams = 0usize;
            for &s in &steps {
                let a0 = Instant::now();
                let c0 = st().counts.lock().unwrap().clone();
                let target = s as usize;
                let mut new_pages = Vec::new();
                while streams < target {
                    if persons.len() * spp <= streams {
                        match person_link(&cfg, &format!("w{}", persons.len())).await {
                            Ok((me, link, frx)) => {
                                persons.push((Arc::new(me), Arc::new(link), frx));
                            }
                            Err(e) => {
                                count(format!("person:{e}"));
                                eprintln!("loadgen: person failed: {e}");
                                break;
                            }
                        }
                    }
                    let (me, link, frx) = persons.last_mut().unwrap();
                    let (me, link) = (me.clone(), link.clone());
                    let (pg, k, ops) = new_page(&me, Access::Write);
                    // Readers sub only once the page exists: a sub that
                    // lands first is refused and never served.
                    if let Err(e) = land_page(&link, frx, &pg, ops).await {
                        count(format!("page:{e}"));
                        eprintln!("loadgen: page failed: {e}");
                        break;
                    }
                    let pg = Arc::new((pg, k));
                    new_pages.push(pg.0.id.clone());
                    // Readers first, so the first writes are live ones.
                    let cfg2 = cfg.clone();
                    let id = pg.0.id.clone();
                    let base = clients.len();
                    ramp(base + rpp, &mut clients, rate, move |i| {
                        let cfg = cfg2.clone();
                        let id = id.clone();
                        async move { spawn_reader(cfg, vec![id], i).await }
                    })
                    .await;
                    spawn_writer(link.clone(), me.clone(), pg, period, bytes, stop_all.clone());
                    streams += 1;
                }
                let ramp_s = a0.elapsed().as_secs_f64();
                let a = mon.snap();
                let (peak, minfree, stop) = mon.hold(hold).await;
                let b = mon.snap();
                let v = mon.report(s, &c0, &a, &b, ramp_s, peak, minfree, &stop, serde_json::json!({
                    "streams": streams, "persons": persons.len(), "readers_per_page": rpp,
                    "period_ms": period.as_millis() as u64, "live_bytes": bytes, "direct": cfg.direct,
                    "puts_per_s_offered": streams as f64 * 1000.0 / period.as_millis() as f64,
                }));
                if stop.is_some() || knee(&v, stop_p95) {
                    break;
                }
            }
        }
        "blobs" => {
            let bsize: usize = cfg.get("blob-bytes", 1 << 20);
            let fetchers: usize = cfg.get("fetchers", 4);
            let seed_blobs: usize = cfg.get("seed-blobs", 32);
            let ids: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
            // Seed blobs to fetch from one uploader.
            {
                let (ftx, mut frx) = mpsc::unbounded_channel();
                let l = dial(&cfg, SecretKey::from_bytes(&rand32()), "seed", Box::new(|_| {}), Some(ftx)).await.expect("seed");
                for _ in 0..seed_blobs {
                    let id = format!("s{}", literate_seal::hex_lower(&rand32()));
                    l.send(&Frame::Blob { hash: id.clone(), bytes: b64(&rand_bytes(bsize)), part: None, parts: None, tag: Some("t".into()), capability: None, push: false });
                    let id2 = id.clone();
                    await_frame(&mut frx, 60, &id2, |f| matches!(f, Frame::BlobOk { hash } if *hash == id2)).await.expect("seed blob");
                    ids.lock().unwrap().push(id);
                }
            }
            let mut uploaders = 0usize;
            for &s in &steps {
                let a0 = Instant::now();
                let c0 = st().counts.lock().unwrap().clone();
                while uploaders < s as usize {
                    let ids2 = ids.clone();
                    let stop = stop_all.clone();
                    let cfg2 = cfg.clone();
                    let n = uploaders;
                    // Uploader: put, wait for blobok, repeat.
                    tokio::spawn(async move {
                        let (ftx, mut frx) = mpsc::unbounded_channel();
                        let Ok(l) = dial(&cfg2, SecretKey::from_bytes(&rand32()), &format!("u{n}"), Box::new(|_| {}), Some(ftx)).await else {
                            count("dialfail:uploader");
                            return;
                        };
                        let payload = b64(&rand_bytes(bsize));
                        while !stop.load(Relaxed) && l.is_up() {
                            let id = format!("s{}", literate_seal::hex_lower(&rand32()));
                            let t0 = Instant::now();
                            l.send(&Frame::Blob { hash: id.clone(), bytes: payload.clone(), part: None, parts: None, tag: Some("t".into()), capability: None, push: false });
                            let id2 = id.clone();
                            match await_frame(&mut frx, 60, &id2, |f| matches!(f, Frame::BlobOk { hash } if *hash == id2)).await {
                                Ok(_) => {
                                    lat("blob_put", t0);
                                    count("blob:put");
                                    ids2.lock().unwrap().push(id);
                                }
                                Err(e) => {
                                    count(format!("blobput:{e}"));
                                    tokio::time::sleep(Duration::from_secs(1)).await;
                                }
                            }
                        }
                    });
                    for f in 0..fetchers {
                        let ids2 = ids.clone();
                        let stop = stop_all.clone();
                        let cfg2 = cfg.clone();
                        tokio::spawn(async move {
                            let (ftx, mut frx) = mpsc::unbounded_channel();
                            let Ok(l) = dial(&cfg2, SecretKey::from_bytes(&rand32()), &format!("f{n}-{f}"), Box::new(|_| {}), Some(ftx)).await else {
                                count("dialfail:fetcher");
                                return;
                            };
                            let mut k = (n * 7 + f * 13) as u64;
                            while !stop.load(Relaxed) && l.is_up() {
                                let id = {
                                    let v = ids2.lock().unwrap();
                                    k = k.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                                    v[(k >> 33) as usize % v.len()].clone()
                                };
                                let t0 = Instant::now();
                                l.send(&Frame::Getblob { hash: id.clone() });
                                let id2 = id.clone();
                                match await_frame(&mut frx, 60, &id2, |f| matches!(f, Frame::Blob { hash, .. } | Frame::Noblob { hash } if *hash == id2)).await {
                                    Ok(Frame::Blob { .. }) => {
                                        lat("blob_get", t0);
                                        count("blob:get");
                                    }
                                    Ok(_) => count("blob:noblob"),
                                    Err(e) => count(format!("blobget:{e}")),
                                }
                                // The keeper ignores a repeat getblob of one id
                                // within 2 s, so a fetcher re-asks only later.
                                tokio::time::sleep(Duration::from_millis(50)).await;
                            }
                        });
                    }
                    uploaders += 1;
                }
                tokio::time::sleep(Duration::from_secs(2)).await;
                let ramp_s = a0.elapsed().as_secs_f64();
                let a = mon.snap();
                let (peak, minfree, stop) = mon.hold(hold).await;
                let b = mon.snap();
                let v = mon.report(s, &c0, &a, &b, ramp_s, peak, minfree, &stop, serde_json::json!({
                    "uploaders": uploaders, "fetchers_per_uploader": fetchers, "blob_bytes": bsize,
                    "blobs_held": ids.lock().unwrap().len(), "direct": cfg.direct,
                }));
                if stop.is_some() || knee(&v, stop_p95) {
                    break;
                }
            }
        }
        "signups" => {
            let mut n = 0usize;
            for &s in &steps {
                let a = mon.snap();
                let t_end = Instant::now() + hold;
                let gap = Duration::from_secs_f64(1.0 / s.max(0.01));
                let mut next = Instant::now();
                let mut handles = Vec::new();
                while Instant::now() < t_end {
                    let now = Instant::now();
                    if next > now {
                        tokio::time::sleep(next - now).await;
                    }
                    next += gap;
                    let cfg2 = cfg.clone();
                    let i = n;
                    n += 1;
                    handles.push(tokio::spawn(async move {
                        let t0 = Instant::now();
                        match person_link(&cfg2, &format!("new{i}")).await {
                            Ok((me, link, mut frx)) => {
                                let (pg, _, ops) = new_page(&me, Access::None);
                                match land_page(&link, &mut frx, &pg, ops).await {
                                    Ok(()) => {
                                        lat("signup", t0);
                                        count("signup:ok");
                                    }
                                    Err(e) => count(format!("signup:page:{e}")),
                                }
                            }
                            Err(e) => count(format!("signup:person:{e}")),
                        }
                    }));
                }
                for h in handles {
                    let _ = h.await;
                }
                let b = mon.snap();
                let stop = if mon.keeper_alive() { None } else { Some("keeper died".to_string()) };
                let v = mon.report(s, &a.counts.clone(), &a, &b, 0.0, 0.0, mem_free_pct(), &stop, serde_json::json!({
                    "offered_per_s": s, "direct": cfg.direct,
                }));
                if stop.is_some() || knee(&v, stop_p95) {
                    break;
                }
            }
        }
        other => {
            eprintln!("loadgen: unknown scenario {other}");
            std::process::exit(2);
        }
    }
    stop_all.store(true, Relaxed);
    drop(clients);
    tokio::time::sleep(Duration::from_millis(500)).await;
}

/// Past the knee: the step's main latency p95 crossed the stop line,
/// or a tenth of its dials failed.
fn knee(v: &serde_json::Value, stop_p95: f64) -> bool {
    let lat = &v["lat_ms"];
    for k in ["catchup", "w2r", "put_ack", "blob_get", "blob_put", "connect"] {
        if lat[k]["p95"].as_f64().is_some_and(|p| p > stop_p95) {
            eprintln!("loadgen: {k} p95 over {stop_p95} ms — stopping the staircase");
            return true;
        }
    }
    let fails: u64 = v["events"]
        .as_object()
        .map(|m| m.iter().filter(|(k, _)| k.starts_with("dialfail")).map(|(_, v)| v.as_u64().unwrap_or(0)).sum())
        .unwrap_or(0);
    let step = v["step"].as_f64().unwrap_or(0.0);
    if step > 0.0 && fails as f64 > step * 0.1 && v["scenario"] != "signups" {
        eprintln!("loadgen: {fails} dial failures — stopping the staircase");
        return true;
    }
    false
}

fn main() {
    let mut argv = std::env::args().skip(1);
    let scenario = argv.next().unwrap_or_else(|| {
        eprintln!("usage: loadgen <readers|writers|blobs|signups|idle> --ticket T --relay URL [...]");
        std::process::exit(2);
    });
    let mut args = HashMap::new();
    let mut direct = false;
    let rest: Vec<String> = argv.collect();
    let mut i = 0;
    while i < rest.len() {
        let k = rest[i].trim_start_matches("--").to_string();
        if k == "direct" {
            direct = true;
            i += 1;
            continue;
        }
        let v = rest.get(i + 1).cloned().unwrap_or_default();
        args.insert(k, v);
        i += 2;
    }
    let ticket = args.get("ticket").cloned().unwrap_or_else(|| {
        eprintln!("loadgen: --ticket is required");
        std::process::exit(2);
    });
    let mut addr: EndpointAddr = postcard::from_bytes(
        &data_encoding::BASE64URL_NOPAD
            .decode(ticket.as_bytes())
            .expect("ticket b64"),
    )
    .expect("ticket addr");
    let relay: Option<RelayUrl> = args.get("relay").map(|r| r.parse().expect("relay url"));
    // Local keepers only: direct dials go to loopback or private
    // addresses, relay dials to a loopback relay.
    let local = |ip: &std::net::SocketAddr| match ip.ip() {
        std::net::IpAddr::V4(v4) => v4.is_loopback() || v4.is_private(),
        std::net::IpAddr::V6(v6) => v6.is_loopback(),
    };
    if let Some(r) = &relay {
        let host = r.host_str().unwrap_or("");
        if host != "localhost" && host != "127.0.0.1" && host != "[::1]" {
            eprintln!("loadgen: refusing relay {r}: local keepers only");
            std::process::exit(2);
        }
    }
    if direct {
        addr.addrs.retain(|a| matches!(a, TransportAddr::Ip(ip) if local(ip)));
        if addr.addrs.is_empty() {
            eprintln!("loadgen: the ticket names no loopback or private address: local keepers only");
            std::process::exit(2);
        }
    } else if let Some(r) = &relay {
        addr.addrs.retain(|a| !matches!(a, TransportAddr::Ip(_)));
        addr.addrs.insert(TransportAddr::Relay(r.clone()));
    }
    let mon = Mon {
        keeper: args.get("keeper-pid").and_then(|p| p.parse().ok()),
        relay: args.get("relay-pid").and_then(|p| p.parse().ok()),
        dir: args.get("keeper-dir").cloned(),
        log: args.get("keeper-log").cloned(),
        log_at: 0,
        out: args.get("out").cloned(),
        scenario: scenario.clone(),
        relay_metrics: args.get("relay-metrics").cloned(),
    };
    let threads: usize = args.get("threads").and_then(|t| t.parse().ok()).unwrap_or(8);
    let cfg = Arc::new(Cfg { addr, relay, direct, args });
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(threads)
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(run(cfg, &scenario, mon));
    rt.shutdown_timeout(Duration::from_secs(2));
}
