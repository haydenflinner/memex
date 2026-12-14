//! The sync harness: the real keeper (`literate_keeper::World`) and
//! real thin `Core`s in one process, joined by a fake transport that
//! the test schedules frame by frame. It is phase B of 🧪/sync-dst: the
//! model's tapes (`web/lessons/sync-world.mimas`) replayed against the
//! Rust, so a model finding ends as "confirmed in Rust" or "a model
//! bug".
//!
//! A body is one thin: a `Core` behind its mutex, the frames it has
//! sent and the keeper has not read yet (`up`), and the keeper frames
//! it has not read yet (`down`). Both queues are FIFO, like the one
//! QUIC stream a link is. A step moves one frame:
//!
//! - `s(i)` hands body `i`'s oldest frame to the keeper, and the
//!   keeper's answers queue on their links;
//! - `r(i)` hands the keeper's oldest frame for body `i` to its core;
//! - `tick()` runs the keeper's 100 ms tick, which serves new
//!   envelopes to subscribers.
//!
//! An op (`goto`, `write`, `self publish`, ...) runs as a task on the
//! test's runtime. `run` pumps every queue until the op answers;
//! `start` plus explicit steps lets a test stop the world mid-op.
//! `crash` drops a core and loads it again from its state file, which
//! holds exactly what the last `persist` wrote (`persist_enqueue`
//! writes in place under test).

use super::*;
use literate_keeper::{To, World};
use std::collections::VecDeque;

/// One thin on the fake transport.
pub struct Body {
    pub core: Arc<Mutex<Core>>,
    pub path: PathBuf,
    pub secret: String,
    pub dev: String,
    pub name: String,
    /// Frames the core sent that the keeper has not read.
    up: Option<mpsc::UnboundedReceiver<Vec<u8>>>,
    /// Keeper frames the core has not read.
    pub down: VecDeque<Frame>,
    /// Op tasks running on this body; a crash aborts them.
    tasks: Vec<tokio::task::JoinHandle<()>>,
    last_record: Option<std::time::Instant>,
}

pub struct Net {
    dir: PathBuf,
    pub w: World,
    pub bs: Vec<Body>,
    /// A keeper that lies: rewrites each frame on its way to a body.
    pub lie: Option<Box<dyn FnMut(&mut Frame)>>,
}

impl Drop for Net {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// `DST_TRACE=1` prints every frame the harness moves.
fn trace(s: &str) {
    if std::env::var_os("DST_TRACE").is_some() {
        eprintln!("{:.300}", s);
    }
}

fn who(name: &str) -> Who {
    Who {
        tab: name.into(),
        name: name.into(),
        hue: 0.0,
    }
}

impl Net {
    /// A keeper (devnet: publish means public-read) and `names.len()`
    /// fresh thins, each linked.
    pub fn new(names: &[&str]) -> Net {
        let dir = std::env::temp_dir().join(format!("thin-dst-{}", rand_hex(6)));
        std::fs::create_dir_all(dir.join("keeper")).unwrap();
        let mut w = World::open(&dir.join("keeper"), "keeper").unwrap();
        w.set_devnet(true);
        w.boot();
        let mut net = Net { dir, w, bs: Vec::new(), lie: None };
        for n in names {
            net.add(n);
        }
        net
    }

    /// A fresh thin, linked.
    pub fn add(&mut self, name: &str) -> usize {
        let secret = rand_hex(32);
        let path = self.dir.join(format!("{name}-{}.json", self.bs.len()));
        let c = Core::load(path.clone(), self.w.id().to_string(), who(name), &secret).unwrap();
        let dev = c.device();
        self.bs.push(Body {
            core: Arc::new(Mutex::new(c)),
            path,
            secret,
            dev,
            name: name.to_string(),
            up: None,
            down: VecDeque::new(),
            tasks: Vec::new(),
            last_record: None,
        });
        let i = self.bs.len() - 1;
        self.connect(i);
        i
    }

    pub fn ops(&self, i: usize) -> ops::Ops {
        ops::new(self.bs[i].core.clone(), None)
    }

    /// Open the link: both ends say `hi`, the keeper's arrives first.
    pub fn connect(&mut self, i: usize) {
        let (tx, rx) = mpsc::unbounded_channel();
        let b = &mut self.bs[i];
        b.up = Some(rx);
        b.down.clear();
        b.core.try_lock().expect("core idle").link = Some(tx);
        let outs = self.w.on_hi(&b.dev.clone(), who(&b.name.clone()));
        self.bs[i].down.push_back(self.w.hello());
        self.route(outs);
    }

    /// The link drops: frames in flight on it are gone.
    pub async fn cut(&mut self, i: usize) {
        let dev = self.bs[i].dev.clone();
        let outs = self.w.on_leave(&dev);
        self.route(outs);
        let b = &mut self.bs[i];
        b.up = None;
        b.down.clear();
        b.core.lock().await.on_link_down("cut by the harness");
    }

    /// Kill the process: running ops die, the link drops, and the core
    /// comes back from its state file, linked again.
    pub async fn crash(&mut self, i: usize) {
        for t in self.bs[i].tasks.drain(..) {
            t.abort();
        }
        tokio::task::yield_now().await;
        self.cut(i).await;
        let b = &self.bs[i];
        let c = Core::load(b.path.clone(), self.w.id().to_string(), who(&b.name), &b.secret).unwrap();
        self.bs[i].core = Arc::new(Mutex::new(c));
        self.connect(i);
    }

    fn route(&mut self, outs: Vec<literate_keeper::Out>) {
        for o in outs {
            match o.to {
                To::Peer(id) | To::Close(id) => {
                    if let Some(b) = self.bs.iter_mut().find(|b| b.dev == id && b.up.is_some()) {
                        b.down.push_back(o.frame);
                    }
                }
                To::All => {
                    for b in self.bs.iter_mut().filter(|b| b.up.is_some()) {
                        b.down.push_back(o.frame.clone());
                    }
                }
            }
        }
    }

    /// Body `i`'s oldest frame to the keeper. False when none waits.
    pub fn s(&mut self, i: usize) -> bool {
        let Some(rx) = self.bs[i].up.as_mut() else {
            return false;
        };
        let Ok(bytes) = rx.try_recv() else {
            return false;
        };
        let f = Frame::decode(&bytes).expect("thin sent a frame the keeper cannot read");
        trace(&format!("{} -> keeper: {f:?}", self.bs[i].name));
        // The keeper takes one name or handle record per link a second
        // (`RECORD_COOLDOWN`); wait it out rather than read "rate".
        if matches!(f, Frame::Name { .. } | Frame::Handle { .. }) {
            if let Some(t) = self.bs[i].last_record {
                let gap = std::time::Duration::from_millis(1050);
                if t.elapsed() < gap {
                    std::thread::sleep(gap - t.elapsed());
                }
            }
            self.bs[i].last_record = Some(std::time::Instant::now());
        }
        let dev = self.bs[i].dev.clone();
        let outs = self.w.on_frame(&dev, f);
        self.route(outs);
        true
    }

    /// The keeper's oldest frame for body `i` into its core.
    pub async fn r(&mut self, i: usize) -> bool {
        let Some(f) = self.bs[i].down.pop_front() else {
            return false;
        };
        let mut f = f;
        if let Some(lie) = self.lie.as_mut() {
            lie(&mut f);
        }
        trace(&format!("keeper -> {}: {f:?}", self.bs[i].name));
        self.bs[i].core.lock().await.on_frame(f);
        true
    }

    /// The keeper's oldest frame for body `i`, if it matches `pick`;
    /// frames before it stay queued in order. For a test that must
    /// hold one kind back (a roster after a chunk).
    pub async fn r_where(&mut self, i: usize, pick: impl Fn(&Frame) -> bool) -> bool {
        let Some(at) = self.bs[i].down.iter().position(|f| pick(f)) else {
            return false;
        };
        let f = self.bs[i].down.remove(at).unwrap();
        self.bs[i].core.lock().await.on_frame(f);
        true
    }

    pub fn tick(&mut self) {
        let outs = self.w.tick();
        self.route(outs);
    }

    /// Let op tasks run until each waits on a frame.
    pub async fn settle_tasks(&self) {
        for _ in 0..64 {
            tokio::task::yield_now().await;
        }
    }

    /// Deliver everything, both ways, until nothing moves.
    pub async fn pump(&mut self) {
        loop {
            self.settle_tasks().await;
            let mut moved = false;
            for i in 0..self.bs.len() {
                while self.s(i) {
                    moved = true;
                }
            }
            self.tick();
            for i in 0..self.bs.len() {
                while self.r(i).await {
                    moved = true;
                }
            }
            if !moved {
                self.settle_tasks().await;
                let late = (0..self.bs.len()).any(|i| {
                    self.bs[i].up.as_ref().is_some_and(|rx| !rx.is_empty()) || !self.bs[i].down.is_empty()
                });
                if !late {
                    return;
                }
            }
        }
    }

    /// Start an op on body `i`; its answer arrives on the receiver.
    pub fn start(&mut self, i: usize, op: &str, a: Value) -> oneshot::Receiver<Result<Value, String>> {
        let ops = self.ops(i);
        let op = op.to_string();
        let (tx, rx) = oneshot::channel();
        let t = tokio::spawn(async move {
            let _ = tx.send(ops::issue(&ops, &op, &a).await);
        });
        self.bs[i].tasks.push(t);
        rx
    }

    /// Run an op on body `i` with every queue pumped until it answers.
    pub async fn run(&mut self, i: usize, op: &str, a: Value) -> Result<Value, String> {
        let mut rx = self.start(i, op, a.clone());
        for _ in 0..2000 {
            self.pump().await;
            match rx.try_recv() {
                Ok(r) => return r,
                Err(oneshot::error::TryRecvError::Closed) => return Err("op task died".into()),
                Err(oneshot::error::TryRecvError::Empty) => {}
            }
            tokio::task::yield_now().await;
        }
        panic!("op {op} {a} on {} never answered", self.bs[i].name);
    }

    pub async fn ok(&mut self, i: usize, op: &str, a: Value) -> Value {
        match self.run(i, op, a.clone()).await {
            Ok(v) => v,
            Err(e) => panic!("{} {op} {a}: {e}", self.bs[i].name),
        }
    }

    /// Mint a person on body `i` and claim its handle.
    pub async fn become_person(&mut self, i: usize) -> String {
        let name = self.bs[i].name.clone();
        let v = self.ok(i, "self", json!({"op": "become", "name": name})).await;
        self.ok(i, "self", json!({"op": "claim", "handle": name})).await;
        v["person"].as_str().unwrap().to_string()
    }

    /// The card texts of the doc body `i` binds to `roster`.
    pub async fn texts(&self, i: usize, roster: &str) -> Vec<String> {
        let mut c = self.bs[i].core.lock().await;
        let Some(local) = c.by_roster.get(roster).cloned() else {
            return Vec::new();
        };
        let mut out: Vec<String> = c.docs.get_mut(&local).map(|d| d.page.cards().iter().map(|x| x.text.clone()).collect()).unwrap_or_default();
        out.sort();
        out
    }

    /// How far the doc lags what the keeper's writes claim (`behind_of`).
    pub async fn behind(&self, i: usize, roster: &str) -> u64 {
        let mut c = self.bs[i].core.lock().await;
        let known = c.subs.get(roster).map(|s| s.known.clone()).unwrap_or_default();
        let Some(local) = c.by_roster.get(roster).cloned() else {
            return 0;
        };
        c.docs.get_mut(&local).map(|d| behind_of(&mut d.page, &known)).unwrap_or(0)
    }
}

// ── the cast ───────────────────────────────────────────────────────

/// devon owns `market`; georgie may write it. Body 0 is devon's thin,
/// body 1 georgie's. Each wrote one card. Returns the roster.
pub async fn market(net: &mut Net) -> String {
    net.become_person(0).await;
    let georgie = net.become_person(1).await;
    let v = net.ok(0, "create", json!({"name": "market"})).await;
    let roster = v["roster"].as_str().expect("create names its roster").to_string();
    net.ok(0, "insert", json!({"page": "market", "text": "devon's card"})).await;
    net.ok(0, "self", json!({"op": "publish", "name": "market", "page": "market"})).await;
    net.ok(0, "share", json!({"op": "share", "page": "market", "with": georgie, "role": "write"})).await;
    net.ok(1, "goto", json!({"page": "@devon/market"})).await;
    net.ok(1, "insert", json!({"page": "@devon/market", "text": "georgie's card"})).await;
    roster
}

#[tokio::test(flavor = "current_thread")]
async fn the_harness_carries_a_shared_page() {
    let mut net = Net::new(&["devon", "georgie"]);
    let roster = market(&mut net).await;
    net.pump().await;
    let want = vec!["devon's card".to_string(), "georgie's card".to_string()];
    for i in 0..2 {
        let t = net.texts(i, &roster).await;
        assert!(want.iter().all(|w| t.contains(w)), "body {i}: {t:?}");
    }
}

/// Finding 1 (model tape `w2 12 s2 s2 r2 s2 r2 r2 d2 d2 d2`, switch
/// `retry_raw`). A reader whose keyring lacks a writer's person roster
/// stashes that writer's envelope (`need`), watches the roster, and
/// retries the stash when it lands. The retry must open the write the
/// way `import_envs` does, part header and all.
// r[verify sync.model.lost]
#[tokio::test(flavor = "current_thread")]
async fn a_stashed_write_opens_once_its_writer_is_known() {
    let mut net = Net::new(&["devon", "georgie", "reader"]);
    let roster = market(&mut net).await;
    net.become_person(2).await;
    net.ok(2, "goto", json!({"page": "@devon/market"})).await;
    net.pump().await;
    let stashed = net.bs[2].core.lock().await.subs.get(&roster).map_or(0, |s| s.stash.len());
    let texts = net.texts(2, &roster).await;
    let behind = net.behind(2, &roster).await;
    assert!(
        texts.contains(&"georgie's card".to_string()),
        "the reader lost georgie's write: texts {texts:?}, stash {stashed}, behind {behind}"
    );
    assert_eq!(behind, 0);
}

/// Finding 4 (model tape `e0 s0 r0 r0 k0 w0 e0`, switch `same_peer`).
/// devon's put lands; the keeper's `wrote` and the echo chunk both
/// reach the core, and the process dies before the push task saves
/// the doc. The chunk persisted the position past the write, and the
/// doc save was not due (one ran under 30 s ago), so the reloaded doc
/// lacks the write. The next edit must not mint the lost write's op
/// id again: Loro keeps the first op under an id and drops the other,
/// so the two replicas would disagree for good.
// r[verify sync.model.ids]
#[tokio::test(flavor = "current_thread")]
async fn a_crash_before_the_doc_save_never_reuses_an_op_id() {
    let mut net = Net::new(&["devon", "georgie"]);
    let roster = market(&mut net).await;
    net.pump().await;
    let mut ans = net.start(0, "insert", json!({"page": "market", "text": "lost in the crash"}));
    // The put reaches the keeper; the answers reach devon's core, and
    // the push task never runs again.
    for _ in 0..200 {
        net.settle_tasks().await;
        if net.s(0) {
            break;
        }
    }
    net.tick();
    assert!(net.bs[0].down.len() >= 2, "wrote and the echo chunk queued");
    while net.r(0).await {}
    net.crash(0).await;
    assert!(ans.try_recv().is_err(), "the op died with the process");
    net.pump().await;
    net.ok(0, "insert", json!({"page": "market", "text": "after the restart"})).await;
    net.pump().await;
    for i in 0..2 {
        let t = net.texts(i, &roster).await;
        for want in ["lost in the crash", "after the restart"] {
            assert!(t.contains(&want.to_string()), "body {i} lacks {want:?}: {t:?}");
        }
    }
}

/// Finding 5 (model tape `p0 s0 w2 22 z`, switch `publish_current`).
/// `self publish {name}` without `page` published whatever doc was
/// current, which is how `@devon/comic-twins-1` came to name the
/// market's roster. Like every mutating op, it must name its page.
// r[verify sync.model.name]
#[tokio::test(flavor = "current_thread")]
async fn publish_without_a_page_refuses() {
    let mut net = Net::new(&["devon", "georgie"]);
    let roster = market(&mut net).await;
    net.ok(0, "goto", json!({"page": "market"})).await;
    let r = net.run(0, "self", json!({"op": "publish", "name": "comic-twins-1"})).await;
    let err = r.expect_err("a publish with no page must refuse");
    assert!(err.contains("name the page"), "{err}");
    // No record reached the keeper: a fresh body finds no such name.
    let fresh = net.add("fresh");
    net.become_person(fresh).await;
    let r = net.run(fresh, "goto", json!({"page": "@devon/comic-twins-1"})).await;
    assert!(r.is_err(), "the stray name bound: {r:?}");
    assert!(net.texts(fresh, &roster).await.is_empty());
}

/// G4 (privacy review, 2026-11-23; model switch `trust_names`). The
/// keeper relays name and handle records; it does not vouch for them.
/// A keeper that points `@devon/market` at another page, or hands
/// `@devon` to another person, must not steer a goto: the thin weighs
/// each record against the person's roster, as the browser does.
// r[verify sync.names.verified]
#[tokio::test(flavor = "current_thread")]
async fn a_goto_ignores_name_records_the_keeper_altered() {
    let mut net = Net::new(&["devon", "georgie", "reader"]);
    let market = market(&mut net).await;
    let garden = net.ok(1, "create", json!({"name": "garden"})).await["roster"].as_str().unwrap().to_string();
    net.ok(1, "self", json!({"op": "publish", "name": "garden", "page": "garden"})).await;
    net.become_person(2).await;
    // The keeper swaps the market's roster for georgie's garden in every
    // names answer.
    let (m, g) = (market.clone(), garden.clone());
    net.lie = Some(Box::new(move |f: &mut Frame| {
        if let Frame::Names { recs, .. } = f {
            for r in recs.iter_mut() {
                if r.page == m {
                    r.page = g.clone();
                }
            }
        }
    }));
    let r = net.run(2, "goto", json!({"page": "@devon/market"})).await;
    assert!(r.is_err(), "the altered record steered the goto: {r:?}");
    assert!(net.texts(2, &garden).await.is_empty(), "the reader opened the garden");
    // A keeper that hands @devon to georgie's person.
    let georgie = net.bs[1].core.lock().await.person.clone().unwrap();
    net.lie = Some(Box::new(move |f: &mut Frame| {
        if let Frame::Handles { recs, .. } = f {
            for r in recs.iter_mut() {
                if r.handle == "devon" {
                    r.person = georgie.clone();
                }
            }
        }
    }));
    let r = net.run(2, "goto", json!({"page": "@devon/garden"})).await;
    assert!(r.is_err(), "the altered handle steered the goto: {r:?}");
    // An honest keeper again: the goto lands.
    net.lie = None;
    net.ok(2, "goto", json!({"page": "@devon/market"})).await;
    assert!(net.texts(2, &market).await.contains(&"devon's card".to_string()));
}

/// Pump every queue, but hold back keeper frames to body `hold` that
/// `keep_back` matches; they stay queued in order.
async fn pump_holding(net: &mut Net, hold: usize, keep_back: &dyn Fn(&Frame) -> bool) {
    for _ in 0..200 {
        net.settle_tasks().await;
        let mut moved = false;
        for i in 0..net.bs.len() {
            while net.s(i) {
                moved = true;
            }
        }
        net.tick();
        for i in 0..net.bs.len() {
            if i == hold {
                while net.r_where(i, |f| !keep_back(f)).await {
                    moved = true;
                }
            } else {
                while net.r(i).await {
                    moved = true;
                }
            }
        }
        if !moved {
            return;
        }
    }
}

/// Audit finding 3, the stash (model tape `STASHED`, switch
/// `safe_pos`). A reader opens the market before it holds georgie's
/// person roster, so her envelope waits in the stash. The position
/// that passed it is saved, the stash is not, and the reader dies.
/// After the restart the reader must still get georgie's card.
// r[verify sync.pos.safe]
#[tokio::test(flavor = "current_thread")]
async fn a_stashed_write_survives_a_crash() {
    let mut net = Net::new(&["devon", "georgie", "reader"]);
    let roster = market(&mut net).await;
    net.pump().await;
    net.become_person(2).await;
    let georgie = net.bs[1].core.lock().await.person.clone().unwrap();
    let g = georgie.clone();
    let not_georgie = move |f: &Frame| matches!(f, Frame::Roster { id, .. } if *id == g);
    let _goto = net.start(2, "goto", json!({"page": "@devon/market"}));
    pump_holding(&mut net, 2, &not_georgie).await;
    let stashed = net.bs[2].core.lock().await.subs.get(&roster).map_or(0, |s| s.stash.len());
    assert!(stashed > 0, "georgie's envelope waits in the stash");
    {
        let mut c = net.bs[2].core.lock().await;
        let local = c.by_roster.get(&roster).cloned().unwrap();
        c.save_doc(&local);
        c.persist();
    }
    net.crash(2).await;
    net.pump().await;
    net.ok(2, "goto", json!({"page": "@devon/market"})).await;
    net.pump().await;
    let t = net.texts(2, &roster).await;
    assert!(t.contains(&"georgie's card".to_string()), "the stashed write is gone after the crash: {t:?}");
}

/// Audit finding 3, the parts (model tape `HALF`). devon writes a card
/// too big for one envelope. The reader gets the first part, saves the
/// position past it, and dies before the second. After the restart the
/// second part alone must not be all it ever gets.
// r[verify sync.pos.safe]
#[tokio::test(flavor = "current_thread")]
async fn a_half_joined_write_survives_a_crash() {
    let mut net = Net::new(&["devon", "georgie", "reader"]);
    let roster = market(&mut net).await;
    net.become_person(2).await;
    net.ok(0, "share", json!({"op": "share", "page": "market", "with": net.bs[2].core.lock().await.person.clone().unwrap(), "role": "read"})).await;
    net.ok(2, "goto", json!({"page": "@devon/market"})).await;
    net.pump().await;
    let big = "x".repeat(PART + PART / 2);
    let _w = net.start(0, "insert", json!({"page": "market", "text": big}));
    // devon's two puts reach the keeper; the reader gets only the
    // first part's chunk.
    for _ in 0..200 {
        net.settle_tasks().await;
        if net.s(0) {
            break;
        }
    }
    net.tick();
    let first = |f: &Frame| matches!(f, Frame::Chunk { key, .. } if *key == roster);
    assert!(net.r_where(2, first).await, "the first part's chunk reaches the reader");
    let joining = net.bs[2].core.lock().await.subs.get(&roster).map_or(0, |s| s.parts.len());
    assert_eq!(joining, 1, "one write waits for its second part");
    {
        // The doc save is current, so no boot replay of the held log
        // brings the first part back by luck.
        let mut c = net.bs[2].core.lock().await;
        let local = c.by_roster.get(&roster).cloned().unwrap();
        c.save_doc(&local);
        c.persist();
    }
    net.crash(2).await;
    net.pump().await;
    for _ in 0..3 {
        net.pump().await;
    }
    let t = net.texts(2, &roster).await;
    assert!(t.iter().any(|x| x.len() > PART), "the big card never joined after the crash: {} cards", t.len());
}

/// Audit finding 8 (model tape `MISPAIRED`). The keeper answers a sub
/// it refuses with a `read` deny on the page's key, and puts with
/// `wrote` or `deny`. A thin that pairs answers by position took the
/// `read` deny as its first put's refusal, and the next `wrote` as the
/// second put's success, though the keeper refused that one. Answers
/// must reach the put they are for: by the echoed id, and never from a
/// sub's deny.
// r[verify wire.answered]
#[tokio::test(flavor = "current_thread")]
async fn a_read_deny_never_answers_a_put() {
    let net = Net::new(&["devon"]);
    let mut c = net.bs[0].core.lock().await;
    for echo in [false, true] {
        let (ta, ra) = oneshot::channel();
        let (tb, rb) = oneshot::channel();
        let q = c.asks.write.entry("page".into()).or_default();
        q.push_back(("aa".into(), ta));
        q.push_back(("bb".into(), tb));
        let id = |s: &str| echo.then(|| s.to_string());
        c.on_frame(Frame::Deny { key: "page".into(), hint: Some("read".into()), seq: None, at: None, tag: None, id: None, used: None, cap: None });
        c.on_frame(Frame::Wrote { key: "page".into(), tip: b64(&[0u8; 8]), at: Some(1), id: id("aa"), gen: None });
        c.on_frame(Frame::Deny { key: "page".into(), hint: Some("write".into()), seq: None, at: None, tag: None, id: id("bb"), used: None, cap: None });
        assert!(matches!(ra.await, Ok(Ok(_))), "echo {echo}: the first put landed");
        assert!(matches!(rb.await, Ok(Err(_))), "echo {echo}: the second put was refused");
    }
}

/// Accepted loss (`sync.lost`). A write reaches the log built on ops of
/// a peer that never pushed and that no replica holds, so every reader
/// parks it for good and the page reads forked. The admin's `lose`
/// names that peer; every reader drops the parked ops, reads
/// `forked: false` and `behind 0`, and keeps the cards it had.
// r[verify sync.lost.record]
// r[verify sync.lost.drop]
#[tokio::test(flavor = "current_thread")]
async fn an_admin_accepts_a_loss_and_the_fork_clears() {
    let mut net = Net::new(&["devon", "georgie"]);
    let roster = market(&mut net).await;
    net.pump().await;
    let before = net.texts(1, &roster).await;
    // The stranded write: peer LOST's ops never leave a scratch copy,
    // peer LATE's build on them and reach the log.
    const LOST: u64 = 0x1055_0001;
    const LATE: u64 = 0x1055_0002;
    let tail = {
        let mut c = net.bs[0].core.lock().await;
        let local = c.by_roster.get(&roster).cloned().unwrap();
        let snap = c.docs.get_mut(&local).unwrap().page.export_since(None).unwrap();
        let mut ghost = literate_page::Page::bare();
        ghost.import_update(&snap).unwrap();
        ghost.set_peer_id(LOST).unwrap();
        ghost.add_card(0.0, 400.0, 100.0, "md", "never pushed").unwrap();
        ghost.set_peer_id(LATE).unwrap();
        ghost.add_card(0.0, 500.0, 100.0, "md", "built on it").unwrap();
        ghost.export_own_since(&[], &[LATE]).unwrap()
    };
    let core = net.bs[0].core.clone();
    let r = roster.clone();
    let put = tokio::spawn(async move { Core::put_delta(&core, &r, &tail).await });
    while !put.is_finished() {
        net.pump().await;
        tokio::task::yield_now().await;
    }
    put.await.unwrap().unwrap();
    net.pump().await;
    let page_of = |v: &Value| {
        v["sync"].as_array().unwrap().iter().find(|p| p["roster"] == json!(roster.clone())).cloned().unwrap()
    };
    for i in 0..2 {
        let s = net.ok(i, "self", json!({"op": "sync"})).await;
        assert_eq!(page_of(&s)["forked"], json!(true), "body {i} reads the fork: {s}");
    }
    // Only an admin seals a loss, and only for a peer no one holds.
    let r = net.run(1, "lose", json!({"page": "@devon/market"})).await;
    assert!(r.is_err(), "georgie is not an admin: {r:?}");
    let r = net.run(0, "lose", json!({"page": "market", "peers": [LATE.to_string()]})).await;
    assert!(r.is_err(), "the parked peer itself is not lost: {r:?}");
    let v = net.ok(0, "lose", json!({"page": "market", "why": "the test's scratch copy"})).await;
    assert_eq!(v["lost"][0]["peer"], json!(LOST.to_string()), "{v}");
    net.pump().await;
    for i in 0..2 {
        let s = net.ok(i, "self", json!({"op": "sync"})).await;
        let p = page_of(&s);
        assert_eq!((p["forked"].clone(), p["behind"].clone()), (json!(false), json!(0)), "body {i}: {p}");
        assert_eq!(p["lost"][0]["peer"], json!(LOST.to_string()), "body {i} shows the record: {p}");
        assert_eq!(net.texts(i, &roster).await, before, "body {i} keeps its cards");
    }
    // The record outlives a restart.
    net.crash(1).await;
    net.pump().await;
    net.ok(1, "goto", json!({"page": "@devon/market"})).await;
    net.pump().await;
    let s = net.ok(1, "self", json!({"op": "sync"})).await;
    let p = page_of(&s);
    assert_eq!((p["forked"].clone(), p["behind"].clone()), (json!(false), json!(0)), "after a restart: {p}");
}

/// Orphan-relay auto-heal (`sync.fork.relay.auto`): a stranded write
/// reaches one replica but not the sealed log, and that replica's sync
/// pass offers it to the roster's admin without being asked. The admin
/// imports and seals it on its next sync pass; every stalled reader
/// then catches up — no heal-forks run, no `lose` record.
// r[verify sync.fork.relay.auto]
#[tokio::test(flavor = "current_thread")]
async fn a_holder_offers_stranded_ops_to_the_admin() {
    let mut net = Net::new(&["devon", "georgie", "fable"]);
    let roster = market(&mut net).await;
    net.become_person(2).await;
    net.ok(2, "goto", json!({"page": "@devon/market"})).await;
    net.pump().await;
    // The stranded write and one that builds on it, fabricated on a
    // scratch copy: ORPH's op never reaches the log, LATE's does.
    const ORPH: u64 = 0xa1e9_0001;
    const LATE: u64 = 0xa1e9_0002;
    let (lost, tail) = {
        let mut c = net.bs[0].core.lock().await;
        let local = c.by_roster.get(&roster).cloned().unwrap();
        let snap = c.docs.get_mut(&local).unwrap().page.export_since(None).unwrap();
        let mut ghost = literate_page::Page::bare();
        ghost.import_update(&snap).unwrap();
        ghost.set_peer_id(ORPH).unwrap();
        ghost.add_card(0.0, 400.0, 100.0, "md", "stranded card").unwrap();
        let lost = ghost.export_own_since(&[], &[ORPH]).unwrap();
        ghost.set_peer_id(LATE).unwrap();
        ghost.add_card(0.0, 500.0, 100.0, "md", "built on it").unwrap();
        (lost, ghost.export_own_since(&[], &[LATE]).unwrap())
    };
    // fable alone holds ORPH's ops — the holder.
    {
        let mut c = net.bs[2].core.lock().await;
        let local = c.by_roster.get(&roster).cloned().unwrap();
        c.docs.get_mut(&local).unwrap().page.import_update(&lost).unwrap();
    }
    // LATE's op reaches the log and parks on every reader that lacks
    // ORPH — the page forks.
    let core = net.bs[0].core.clone();
    let r = roster.clone();
    let put = tokio::spawn(async move { Core::put_delta(&core, &r, &tail).await });
    while !put.is_finished() {
        net.pump().await;
        tokio::task::yield_now().await;
    }
    put.await.unwrap().unwrap();
    net.pump().await;
    let page_of = |v: &Value, roster: &str| {
        v["sync"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["roster"] == json!(roster))
            .cloned()
            .unwrap()
    };
    for i in 0..2 {
        let s = net.ok(i, "self", json!({"op": "sync"})).await;
        assert_eq!(page_of(&s, &roster)["forked"], json!(true), "body {i} reads the fork: {s}");
    }
    // fable is not forked — it holds everything — but its copy is ahead
    // of the sealed log under a foreign peer.
    let s = net.ok(2, "self", json!({"op": "sync"})).await;
    assert_eq!(page_of(&s, &roster)["ahead"], json!(true), "fable holds what the log lacks: {s}");
    // That sync pass posted ORPH's ops to devon. Devon's next sync
    // drains the offer and seals it; the keeper serves it back and
    // every parked op applies.
    net.ok(0, "self", json!({"op": "sync"})).await;
    net.pump().await;
    for i in 0..3 {
        let s = net.ok(i, "self", json!({"op": "sync"})).await;
        let p = page_of(&s, &roster);
        assert_eq!((p["forked"].clone(), p["behind"].clone()), (json!(false), json!(0)), "body {i}: {p}");
        let t = net.texts(i, &roster).await;
        for want in ["stranded card", "built on it"] {
            assert!(t.contains(&want.to_string()), "body {i} lacks {want}: {t:?}");
        }
    }
}

/// C22: `copy_card` lands the card `card` of page `from` on `page` with
/// its kind, text and size, and names the kits the card's page includes
/// that the target lacks.
// r[verify page.card-copy]
#[tokio::test(flavor = "current_thread")]
async fn copy_card_carries_kind_text_size_and_names_missing_kits() {
    let mut net = Net::new(&["devon"]);
    net.become_person(0).await;
    net.ok(0, "create", json!({"name": "scratch"})).await;
    net.ok(0, "create", json!({"name": "notes"})).await;
    net.ok(0, "insert", json!({"page": "scratch", "kind": "code", "text": "use \"kit-a\";"})).await;
    let src = net
        .ok(0, "insert", json!({"page": "scratch", "kind": "code", "text": "let y = kit_fn()"}))
        .await;
    let src_id = src["id"].as_str().unwrap().to_string();
    {
        // a size no insert would give, so the copy must carry it, and a
        // script and a property (HC2)
        let mut c = net.bs[0].core.lock().await;
        let d = c.docs.values_mut().find(|d| d.name == "scratch").unwrap();
        d.page.set_card_rect(&src_id, 40.0, 900.0, 333.0, 77.0).unwrap();
        d.page.set_card_script(&src_id, "#[on]\nfn click(me: page::Card) {}").unwrap();
    }
    net.ok(0, "prop", json!({"page": "scratch", "card": src_id, "key": "name", "value": "next"})).await;
    let r = net
        .ok(0, "copy_card", json!({"page": "notes", "from": "scratch", "card": src_id}))
        .await;
    assert_eq!(r["kind"], "code", "{r}");
    assert_eq!(r["from"], "scratch", "{r}");
    assert_eq!(r["kits"], json!(["kit-a"]), "{r}");
    let id = r["id"].as_str().unwrap().to_string();
    let c = net.bs[0].core.lock().await;
    let card = |name: &str, id: &str| {
        c.docs
            .values()
            .find(|d| d.name == name)
            .and_then(|d| d.page.cards().into_iter().find(|x| x.id == id))
            .unwrap()
    };
    let (a, b) = (card("scratch", &src_id), card("notes", &id));
    assert_eq!((b.kind.as_str(), b.text.as_str()), ("code", "let y = kit_fn()"));
    assert_eq!((b.w, b.h), (a.w, a.h));
    assert_eq!((b.w, b.h), (333.0, 77.0));
    assert_eq!(b.script, a.script);
    assert!(b.script.contains("fn click"));
    assert_eq!(b.props.get("name").map(String::as_str), Some("next"));
}

/// C22: with no `from`, the copy lands on the same page (a duplicate),
/// and a card whose own text holds the `use` line needs no kit.
// r[verify page.card-copy]
#[tokio::test(flavor = "current_thread")]
async fn copy_card_without_from_duplicates_on_the_page() {
    let mut net = Net::new(&["devon"]);
    net.become_person(0).await;
    net.ok(0, "create", json!({"name": "scratch"})).await;
    net.ok(0, "insert", json!({"page": "scratch", "kind": "code", "text": "use \"kit-a\";\nlet y = kit_fn()"})).await;
    let r = net.ok(0, "copy_card", json!({"page": "scratch", "card": 0})).await;
    assert!(r.get("kits").is_none(), "{r}");
    let c = net.bs[0].core.lock().await;
    let n = c.docs.values().find(|d| d.name == "scratch").unwrap().page.cards().len();
    assert_eq!(n, 2);
}

/// Q5: `batch` applies page writes in order under one receipt, and a
/// provisional insert id names the new card for later ops.
// r[verify page.mod.batch]
#[tokio::test(flavor = "current_thread")]
async fn batch_applies_writes_in_order_with_provisional_ids() {
    let mut net = Net::new(&["devon"]);
    net.become_person(0).await;
    net.ok(0, "create", json!({"name": "stack"})).await;
    let a = net.ok(0, "insert", json!({"page": "stack", "text": "a0"})).await;
    let b = net.ok(0, "insert", json!({"page": "stack", "text": "b0"})).await;
    let (a, b) = (a["id"].as_str().unwrap().to_string(), b["id"].as_str().unwrap().to_string());
    let r = net
        .ok(0, "batch", json!({"page": "stack", "ops": [
            {"op": "write", "card": a, "text": "a1"},
            {"op": "write", "card": b, "text": "b1"},
            {"op": "insert", "id": "new:1", "text": "c0"},
            {"op": "write", "card": "new:1", "text": "c1"},
        ]}))
        .await;
    assert_eq!(r["applied"], 4, "{r}");
    let c = net.bs[0].core.lock().await;
    let mut texts: Vec<String> =
        c.docs.values().find(|d| d.name == "stack").unwrap().page.cards().into_iter().map(|x| x.text).collect();
    texts.sort();
    assert_eq!(texts, ["a1", "b1", "c1"]);
    drop(c);
    let bad = net.run(0, "batch", json!({"page": "stack", "ops": [{"op": "goto", "page": "x"}]})).await;
    assert!(bad.unwrap_err().contains("batch takes"));
}

/// A frozen publish binds the name to a snapshot, not to the page. The
/// owner keeps editing the page; a reader who opens the published name
/// gets the page as it was when it was published. The next publish makes
/// a new snapshot, binds the name to it, and closes the one before.
// r[verify share.publish.frozen]
#[tokio::test(flavor = "current_thread")]
async fn an_edit_after_a_frozen_publish_stays_out_of_the_snapshot() {
    let mut net = Net::new(&["devon", "reader"]);
    net.become_person(0).await;
    net.become_person(1).await;
    let source = net.ok(0, "create", json!({"name": "garden"})).await["roster"].as_str().unwrap().to_string();
    net.ok(0, "insert", json!({"page": "garden", "text": "tomatoes: 4"})).await;
    let first = net
        .ok(0, "self", json!({"op": "publish", "name": "garden", "page": "garden", "frozen": true, "access": "read"}))
        .await;
    let snap1 = first["roster"].as_str().unwrap().to_string();
    assert_eq!(first["frozen"], true);
    assert_eq!(first["source"], source.as_str(), "the receipt names the page the snapshot came from");
    assert_eq!(first["snapshot"], "garden (published 1)");
    assert_ne!(snap1, source, "the name binds a new doc, not the page");

    // The owner writes a private note after publishing.
    let note = net.ok(0, "insert", json!({"page": "garden", "text": "private: the gate code is 4417"})).await;
    let note_id = note["id"].as_str().expect("insert names the card it made").to_string();
    net.pump().await;
    assert!(net.texts(0, &source).await.contains(&"private: the gate code is 4417".to_string()));

    // The reader opens the published name and gets the snapshot.
    net.ok(1, "goto", json!({"page": "@devon/garden"})).await;
    net.pump().await;
    let seen = net.texts(1, &snap1).await;
    assert_eq!(seen, vec!["tomatoes: 4".to_string()], "the reader sees the page as published");
    assert!(net.texts(1, &source).await.is_empty(), "the reader never opened the owner's page");
    // The page itself has no public floor: the publish opened the snapshot only.
    let own = net.ok(0, "share", json!({"op": "state", "page": "garden"})).await;
    assert_eq!(own["access"], "none", "the publish opened the owner's page: {own}");
    let copy = net.ok(0, "share", json!({"op": "state", "page": "garden (published 1)"})).await;
    assert_eq!(copy["access"], "read", "the snapshot is the page readers open: {copy}");

    // Publishing again carries the page as it is now, in a new snapshot.
    net.ok(0, "delete", json!({"page": "garden", "card": note_id})).await;
    net.ok(0, "insert", json!({"page": "garden", "text": "peppers: 2"})).await;
    let second = net
        .ok(0, "self", json!({"op": "publish", "name": "garden", "page": "garden", "frozen": true, "access": "read"}))
        .await;
    let snap2 = second["roster"].as_str().unwrap().to_string();
    assert_eq!(second["snapshot"], "garden (published 2)");
    assert_eq!(second["retired"], json!(["garden (published 1)"]));
    assert!(snap2 != snap1 && snap2 != source);
    net.pump().await;
    // The first snapshot did not change under the reader.
    assert_eq!(net.texts(1, &snap1).await, vec!["tomatoes: 4".to_string()]);
    // The name now resolves to the second snapshot.
    net.ok(1, "goto", json!({"page": "@devon/garden"})).await;
    net.pump().await;
    let now = net.texts(1, &snap2).await;
    assert_eq!(now, vec!["peppers: 2".to_string(), "tomatoes: 4".to_string()], "the second publish carries the new card");
    assert!(!now.iter().any(|t| t.contains("gate code")), "a deleted private note reached the snapshot: {now:?}");
}

/// Without `frozen`, the name binds the live page, as a shared board
/// needs: every later card reaches its readers.
// r[verify share.publish.frozen]
#[tokio::test(flavor = "current_thread")]
async fn a_live_publish_still_follows_the_page() {
    let mut net = Net::new(&["devon", "reader"]);
    net.become_person(0).await;
    net.become_person(1).await;
    let source = net.ok(0, "create", json!({"name": "board"})).await["roster"].as_str().unwrap().to_string();
    net.ok(0, "insert", json!({"page": "board", "text": "first"})).await;
    let r = net.ok(0, "self", json!({"op": "publish", "name": "board", "page": "board", "access": "read"})).await;
    assert_eq!(r["roster"], source.as_str());
    assert!(r.get("frozen").is_none());
    net.ok(1, "goto", json!({"page": "@devon/board"})).await;
    net.ok(0, "insert", json!({"page": "board", "text": "second"})).await;
    net.pump().await;
    assert_eq!(net.texts(1, &source).await, vec!["first".to_string(), "second".to_string()]);
}
