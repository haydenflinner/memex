//! The running edge: four doors in, three sinks out, one thread that
//! owns the board.
//!
//! In: `POST /hook` (the edge's own signed event), `POST /hook/obsession`
//! (the service's shape, provisional), `POST /worker` and `POST /nina`
//! (loopback, bearer token), and notes that reach the switchboard's own
//! Nina body. Out: lines on a Nina page and waking notes, both through
//! that body's bridge, and answers to the service's adapter.
//!
//! The order inside one batch of effects is the board's: the page line
//! is written before the worker's note is sent, and the answer to the
//! caller goes last.

use crate::http::{self, Request};
use crate::{AskTimes, Core, DeskCfg, Effect, Event, Journal, PersonCfg, Projector};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tokio::sync::{mpsc as tmpsc, oneshot};

#[derive(Debug, Clone, Deserialize)]
pub struct WorkerCfg {
    /// The worker's handle, without `@`.
    pub handle: String,
    /// The worker's person key, hex: a note counts as the worker's only
    /// when the body verified it came from this key.
    #[serde(default)]
    pub key: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BridgeCfg {
    /// The switchboard's own Nina body, `127.0.0.1:<port>`.
    pub addr: String,
    /// The file that holds the body's bridge token.
    pub token_file: PathBuf,
    /// The page the lines go on, `@owner/name`.
    pub page: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    pub listen: String,
    /// Where the journal and the delivered mark live.
    pub dir: PathBuf,
    pub people: Vec<PersonCfg>,
    #[serde(default)]
    pub workers: Vec<WorkerCfg>,
    /// What each worker may do on its own desk. A worker with no desk
    /// here may run no op at all.
    #[serde(default)]
    pub desks: Vec<DeskCfg>,
    /// The real page behind each grant target the owner set up by hand:
    /// `"page:ryan/site": "<roster id or @owner/name>"`. Drafts and a
    /// worker's own pages are added as they are made.
    #[serde(default)]
    pub pages: HashMap<String, String>,
    /// Where projected sites are written: `<out>/staging/<who>/<ask>/`
    /// and `<out>/prod/<who>/`.
    #[serde(default)]
    pub out: Option<PathBuf>,
    #[serde(default)]
    pub bridge: Option<BridgeCfg>,
    /// `host:port/path` of the adapter that says or sends an answer.
    #[serde(default)]
    pub reply: Option<String>,
    #[serde(default = "default_tick")]
    pub tick_ms: u64,
}

fn default_tick() -> u64 {
    1000
}

/// Secrets come from the environment, never from the config file.
#[derive(Debug, Clone, Default)]
pub struct Secrets {
    pub hook: String,
    pub obsession: String,
    pub worker: String,
    pub nina: String,
    /// The path token and Retell webhook key for `/hook/retell/<token>`.
    /// Both live only in the service environment or systemd credentials.
    pub retell_path: String,
    pub retell_key: String,
    /// `number=PIN,number=PIN`; secrets in the environment, never config.
    pub voice_pins: String,
    /// HMAC key for short-lived proofs that a PIN verified on this call.
    pub pin_proof: String,
}

impl Secrets {
    pub fn from_env() -> Self {
        let get = |k: &str| std::env::var(k).unwrap_or_default();
        Self {
            hook: get("SWITCHBOARD_HOOK_SECRET"),
            obsession: get("SWITCHBOARD_OBSESSION_SECRET"),
            worker: get("SWITCHBOARD_WORKER_TOKEN"),
            nina: get("SWITCHBOARD_NINA_TOKEN"),
            retell_path: get("SWITCHBOARD_RETELL_PATH_SECRET"),
            retell_key: get("SWITCHBOARD_RETELL_KEY"),
            voice_pins: get("SWITCHBOARD_VOICE_PINS"),
            pin_proof: get("SWITCHBOARD_PIN_PROOF_SECRET"),
        }
    }
}

pub fn wall_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

struct StepOut {
    seq: u64,
    effects: Vec<Effect>,
}

enum Job {
    Event {
        ev: Event,
        reply: oneshot::Sender<Result<StepOut, String>>,
    },
    Stats {
        reply: oneshot::Sender<Value>,
    },
    /// Project a page's cards to HTML.
    Project {
        cards: Vec<String>,
        reply: oneshot::Sender<Result<String, String>>,
    },
}

struct Batch {
    seq: u64,
    now: i64,
    effects: Vec<Effect>,
    /// False for a batch replayed from before the delivered mark: it
    /// rebuilds what the page shows and sends nothing.
    live: bool,
    step_us: u64,
    /// Effects before this index reached their sinks in this process.
    /// The durable delivered mark moves only when this is the whole batch.
    done: usize,
}

struct Shared {
    cfg: Config,
    secrets: Secrets,
    ledger: Mutex<BTreeMap<i64, AskTimes>>,
    /// Events dropped at the door: no good signature, or no shape.
    refused: AtomicU64,
    jobs: Mutex<mpsc::Sender<Job>>,
    /// The body's bridge token, and the real page behind each target
    /// the board names. Kept in `<dir>/pages.json`.
    token: String,
    board_id: String,
    pages: Mutex<HashMap<String, String>>,
    /// Wakes a worker has not fetched yet. A worker with no Nina key
    /// asks the worker door for its next one.
    wakes: Mutex<std::collections::VecDeque<Value>>,
    wake_bell: tokio::sync::Notify,
    /// The batch currently blocking the delivery cursor, or none.
    delivery_error: Mutex<Option<String>>,
}

impl Shared {
    /// Run one op on the switchboard's own body.
    async fn issue(&self, op: &str, args: Value) -> Result<Value, String> {
        let Some(b) = &self.cfg.bridge else {
            return Err("no bridge".into());
        };
        // `mode: full`: a body answers a request marked `by` with each
        // card's first line only, and the edge needs the whole card.
        let body = json!({"op": op, "args": args, "by": "switchboard", "mode": "full"});
        let v = http::post_json(
            &b.addr,
            "/agent/issue",
            &[("x-nina-bridge-token", &self.token)],
            &body,
            Duration::from_secs(20),
        )
        .await?;
        if v.get("ok").and_then(Value::as_bool) != Some(true) {
            return Err(format!("{op}: {}", v.get("error").unwrap_or(&Value::Null)));
        }
        Ok(v.get("result").cloned().unwrap_or(Value::Null))
    }

    fn real(&self, target: &str) -> Option<String> {
        self.pages.lock().unwrap().get(target).cloned()
    }

    /// Remember the real page behind a target. Written to a new file
    /// and renamed.
    fn learn(&self, target: &str, real: &str) {
        let mut m = self.pages.lock().unwrap();
        m.insert(target.to_string(), real.to_string());
        let path = self.cfg.dir.join("pages.json");
        let tmp = self.cfg.dir.join("pages.json.tmp");
        if std::fs::write(&tmp, serde_json::to_vec_pretty(&*m).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    /// A page's cards, in order: `(id, text)` of each markdown card.
    async fn cards(&self, real: &str) -> Result<Vec<(String, String)>, String> {
        let r = self.issue("readpage", json!({"page": real})).await?;
        let cards = r
            .get("cards")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        Ok(cards
            .iter()
            .filter(|c| c.get("kind").and_then(Value::as_str).unwrap_or("md") == "md")
            .map(|c| {
                let s = |k: &str| c.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                (s("id"), s("text"))
            })
            .collect())
    }

    async fn project(&self, cards: Vec<String>) -> Result<String, String> {
        let (tx, rx) = oneshot::channel();
        self.jobs
            .lock()
            .unwrap()
            .send(Job::Project { cards, reply: tx })
            .map_err(|_| "the core has stopped".to_string())?;
        rx.await
            .map_err(|_| "the core dropped the job".to_string())?
    }

    async fn submit(&self, ev: Event) -> Result<StepOut, String> {
        let (tx, rx) = oneshot::channel();
        self.jobs
            .lock()
            .unwrap()
            .send(Job::Event { ev, reply: tx })
            .map_err(|_| "the core has stopped".to_string())?;
        rx.await
            .map_err(|_| "the core dropped the event".to_string())?
    }
}

/// A started edge: where it listens, and a way to stop it.
pub struct Edge {
    pub addr: std::net::SocketAddr,
    shared: Arc<Shared>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Edge {
    /// The ledger as `/ledger` serves it.
    pub fn ledger(&self) -> Value {
        ledger_json(&self.shared)
    }

    pub fn stop(self) {
        for t in self.tasks {
            t.abort();
        }
    }
}

fn ledger_json(sh: &Shared) -> Value {
    let rows: Vec<Value> = sh
        .ledger
        .lock()
        .unwrap()
        .values()
        .map(|t| {
            let span = |a: i64, b: i64| {
                if a > 0 && b > 0 {
                    json!(b - a)
                } else {
                    Value::Null
                }
            };
            json!({
                "ask": t.ask, "times": t,
                "ms": {
                    "said_to_heard": span(t.said, t.heard),
                    "heard_to_shown": span(t.heard, t.shown),
                    "heard_to_noted": span(t.heard, t.noted),
                    "heard_to_took": span(t.heard, t.took),
                    "heard_to_done": span(t.heard, t.done),
                },
            })
        })
        .collect();
    json!({ "asks": rows })
}

/// The core's thread: journal, then step, then hand the effects on.
fn core_thread(
    cfg: Config,
    rx: mpsc::Receiver<Job>,
    sink: tmpsc::UnboundedSender<Batch>,
    ready: mpsc::Sender<Result<(), String>>,
) {
    let boot = (|| -> Result<(Core, Journal), String> {
        let mut core = Core::new(&cfg.people, &cfg.desks)?;
        let (journal, rows, delivered) = Journal::open(&cfg.dir)?;
        for (seq, now, effects) in core.replay(&rows) {
            let _ = sink.send(Batch {
                seq,
                now,
                effects,
                live: seq > delivered,
                step_us: 0,
                done: 0,
            });
        }
        Ok((core, journal))
    })();
    let mut projector = match Projector::new() {
        Ok(p) => p,
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let (mut core, mut journal) = match boot {
        Ok(x) => {
            let _ = ready.send(Ok(()));
            x
        }
        Err(e) => {
            let _ = ready.send(Err(e));
            return;
        }
    };
    let tick = Duration::from_millis(cfg.tick_ms.max(10));
    let mut next_tick = Instant::now() + tick;
    let mut last_now = 0i64;
    // The board's clock never goes back, whatever the wall clock does.
    let mut clock = move || {
        last_now = wall_ms().max(last_now);
        last_now
    };
    loop {
        let wait = next_tick.saturating_duration_since(Instant::now());
        match rx.recv_timeout(wait) {
            Ok(Job::Event { ev, reply }) => {
                let now = clock();
                let out = journal.append(now, &ev).and_then(|seq| {
                    let t0 = Instant::now();
                    let effects = core.step(&ev, now)?;
                    let step_us = t0.elapsed().as_micros() as u64;
                    let _ = sink.send(Batch {
                        seq,
                        now,
                        effects: effects.clone(),
                        live: true,
                        step_us,
                        done: 0,
                    });
                    Ok(StepOut { seq, effects })
                });
                let _ = reply.send(out);
            }
            Ok(Job::Stats { reply }) => {
                let _ = reply.send(json!({
                    "steps": core.steps, "hushed": core.hushed(), "open": core.open_asks(), "refused_ops": core.refused(), "journal_next": journal.next,
                }));
            }
            Ok(Job::Project { cards, reply }) => {
                let _ = reply.send(projector.project(&cards));
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                next_tick = Instant::now() + tick;
                let now = clock();
                // A tick that does nothing is not journaled: the step is
                // pure, so the look costs nothing and the journal holds
                // only the ticks that sent or stalled an ask.
                match core.peek(&Event::Tick, now) {
                    Ok((effects, next)) if !effects.is_empty() => {
                        match journal.append(now, &Event::Tick) {
                            Ok(seq) => {
                                core.commit(next);
                                let _ = sink.send(Batch {
                                    seq,
                                    now,
                                    effects,
                                    live: true,
                                    step_us: 0,
                                    done: 0,
                                });
                            }
                            Err(e) => eprintln!("switchboard: tick not journaled, not taken: {e}"),
                        }
                    }
                    Ok(_) => {}
                    Err(e) => eprintln!("switchboard: tick faulted: {e}"),
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// What the page shows for one ask: a card, written whole each time, so
/// a write sent twice changes nothing.
#[derive(Default)]
struct Card {
    id: Option<String>,
    lines: Vec<String>,
}

fn clock_text(ms: i64) -> String {
    let s = ms / 1000;
    format!(
        "{:02}:{:02}:{:02}.{:03}Z",
        (s / 3600) % 24,
        (s / 60) % 60,
        s % 60,
        ms % 1000
    )
}

fn card_text(ask: i64, c: &Card) -> String {
    let head = if ask < 0 {
        "## ☎ switchboard".to_string()
    } else {
        format!("## ☎ ask {ask}")
    };
    let keep = if ask < 0 {
        c.lines.len().saturating_sub(30)
    } else {
        0
    };
    let mut out = head;
    for l in &c.lines[keep..] {
        out.push_str("\n- ");
        out.push_str(l);
    }
    out
}

struct Sinks {
    sh: Arc<Shared>,
    cards: HashMap<i64, Card>,
    audit: Option<std::fs::File>,
}

/// A name for a page the edge makes, from the target the board named.
fn slug(target: &str) -> String {
    target
        .trim_start_matches("page:")
        .trim_start_matches("own:")
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect()
}

impl Sinks {
    /// Put an ask's card on the page as it now reads.
    async fn show(&mut self, ask: i64) -> Result<(), String> {
        let Some(b) = self.sh.cfg.bridge.clone() else {
            return Ok(());
        };
        let text = card_text(ask, &self.cards[&ask]);
        let id = self.cards[&ask].id.clone();
        match id {
            Some(id) => {
                self.sh
                    .issue("write", json!({"page": b.page, "card": id, "text": text}))
                    .await?;
            }
            None => {
                let key = format!("sb:{}:ask:{ask}", self.sh.board_id);
                let r = self
                    .sh
                    .issue(
                        "insert",
                        json!({"page": b.page, "kind": "md", "text": text, "idempotency_key": key}),
                    )
                    .await?;
                let id = r
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or("insert gave no id")?
                    .to_string();
                // A replayed insert answers the first card, which may
                // hold older text: write it as it reads now.
                if r.get("replayed").and_then(Value::as_bool) == Some(true) {
                    self.sh
                        .issue("write", json!({"page": b.page, "card": id, "text": text}))
                        .await?;
                }
                self.cards.get_mut(&ask).unwrap().id = Some(id);
            }
        }
        Ok(())
    }

    /// `copy`: make a draft as a copy of a real page, or, when the
    /// target is a page that exists, make that page read as the source
    /// does. The second is the promotion of a draft that was nodded
    /// through: the edge's own writes, card by card, with no model in
    /// between. Sent twice, it ends in the same page.
    // r[impl switchboard.draft]
    // r[impl switchboard.reviewed-is-live]
    async fn copy(&self, e: &Effect) -> Result<(), String> {
        let src = self
            .sh
            .real(&e.src)
            .ok_or_else(|| format!("no page is set for {}", e.src))?;
        let Some(dst) = self.sh.real(&e.target) else {
            let name = format!(
                "{}-{}",
                slug(&e.target),
                &self.sh.board_id[..6.min(self.sh.board_id.len())]
            );
            let r = self
                .sh
                .issue("copy", json!({"page": src, "name": name}))
                .await?;
            let real = ["roster", "id", "page"]
                .iter()
                .find_map(|k| r.get(*k).and_then(Value::as_str))
                .ok_or("copy named no page")?;
            self.sh.learn(&e.target, real);
            return Ok(());
        };
        let from = self.sh.cards(&src).await?;
        let to = self.sh.cards(&dst).await?;
        for (i, (_, text)) in from.iter().enumerate() {
            match to.get(i) {
                Some((id, old)) if old == text => {
                    let _ = id;
                }
                Some((id, _)) => {
                    self.sh
                        .issue("write", json!({"page": dst, "card": id, "text": text}))
                        .await?;
                }
                None => {
                    let key = format!("sb:{}:promote:{}:{i}", self.sh.board_id, e.ask);
                    self.sh.issue("insert", json!({"page": dst, "kind": "md", "text": text, "idempotency_key": key})).await?;
                }
            }
        }
        for (id, _) in to.iter().skip(from.len()) {
            self.sh
                .issue("delete", json!({"page": dst, "card": id}))
                .await?;
        }
        Ok(())
    }

    /// `render`: read the page's cards, project them, and write the
    /// site's one file to a new name, then rename it.
    async fn render(&self, e: &Effect) -> Result<std::path::PathBuf, String> {
        let out = self.sh.cfg.out.clone().ok_or("no `out` directory is set")?;
        let real = self
            .sh
            .real(&e.target)
            .ok_or_else(|| format!("no page is set for {}", e.target))?;
        let who = self
            .sh
            .cfg
            .people
            .iter()
            .find(|p| p.site == e.target || e.target.starts_with(&format!("{}-", p.drafts)))
            .map(|p| slug(&p.who))
            .ok_or_else(|| format!("{} is no person's page", e.target))?;
        let cards: Vec<String> = self
            .sh
            .cards(&real)
            .await?
            .into_iter()
            .map(|(_, t)| t)
            .collect();
        let html = self.sh.project(cards).await?;
        let dir = if e.reach == 1 {
            out.join("prod").join(&who)
        } else {
            out.join("staging").join(&who).join(e.ask.to_string())
        };
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let tmp = dir.join("index.html.tmp");
        std::fs::write(&tmp, html).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, dir.join("index.html"))
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(dir.join("index.html"))
    }

    fn times<R>(&self, ask: i64, f: impl FnOnce(&mut AskTimes) -> R) -> R {
        let mut l = self.sh.ledger.lock().unwrap();
        f(l.entry(ask).or_insert_with(|| AskTimes {
            ask,
            ..Default::default()
        }))
    }

    /// One batch, effect by effect, in the board's order: the line for
    /// the page is first, so the page is written before the worker's
    /// note leaves, and a draft exists before the worker is told of it.
    /// A failure stops the batch where it is. The durable mark moves
    /// only after the whole batch, so a restart replays anything owed.
    async fn batch(&mut self, b: &mut Batch) -> Result<(), String> {
        if let (true, Some(f)) = (b.live, &mut self.audit) {
            use std::io::Write as _;
            for e in &b.effects {
                let _ = writeln!(f, "{}", json!({"seq": b.seq, "now": b.now, "effect": e}));
            }
        }
        let bridged = self.sh.cfg.bridge.is_some();
        while b.done < b.effects.len() {
            let e = b.effects[b.done].clone();
            match e.kind.as_str() {
                "mark" => self.times(e.ask, |t| {
                    t.mark(&e.text, e.at);
                    if e.text == "heard" {
                        t.step_us = b.step_us;
                    }
                }),
                "show" => {
                    let line = format!("{} {}", clock_text(b.now), e.text);
                    let card = self.cards.entry(e.ask).or_default();
                    if !card.lines.contains(&line) {
                        card.lines.push(line);
                    }
                    if b.live {
                        self.show(e.ask).await.map_err(|err| {
                            format!("page line for ask {} not written: {err}", e.ask)
                        })?;
                        if e.ask >= 0 && bridged {
                            self.times(e.ask, |t| {
                                if t.shown == 0 {
                                    t.shown = wall_ms();
                                }
                            });
                        }
                    }
                }
                _ if !b.live => {}
                "copy" if bridged => {
                    self.copy(&e).await.map_err(|err| {
                        format!("copy {} -> {} for ask {}: {err}", e.src, e.target, e.ask)
                    })?;
                }
                "render" if bridged => {
                    let path = self
                        .render(&e)
                        .await
                        .map_err(|err| format!("render {} for ask {}: {err}", e.target, e.ask))?;
                    self.times(e.ask, |t| {
                        if e.reach == 1 {
                            t.live = wall_ms();
                        } else {
                            t.staged = wall_ms();
                        }
                        let _ = path;
                    });
                }
                "wake" => {
                    // Every wake waits at the worker door. A worker that
                    // is also a person in Nina, with a key in the config,
                    // gets it as a note too: a handle can change hands, a
                    // key cannot.
                    let note = crate::wake_note(&e);
                    let queued = json!({
                        "ask": e.ask, "reach": if e.reach == crate::ACT { "act" } else { "draft" },
                        "target": e.target, "until": e.until, "writes": e.uses, "note": note,
                    });
                    {
                        let mut wakes = self.sh.wakes.lock().unwrap();
                        if !wakes.iter().any(|w| *w == queued) {
                            wakes.push_back(queued);
                        }
                    }
                    self.sh.wake_bell.notify_waiters();
                    let key = self
                        .sh
                        .cfg
                        .workers
                        .iter()
                        .find(|w| w.handle == e.worker)
                        .map(|w| w.key.clone())
                        .unwrap_or_default();
                    if bridged && !key.is_empty() {
                        let tag = format!("sb:{}:wake:{}:{}", self.sh.board_id, e.ask, e.until);
                        let note = crate::wake_note(&e);
                        self.sh
                            .issue("note", json!({"to": key, "text": note, "tag": tag}))
                            .await
                            .map_err(|err| {
                                format!("wake note for ask {} not sent: {err}", e.ask)
                            })?;
                    }
                    self.times(e.ask, |t| {
                        if t.noted == 0 {
                            t.noted = wall_ms();
                        }
                    });
                }
                "tell" if bridged => {
                    // A note for a person goes to the key the config
                    // has for them, and to nobody the config does not name.
                    if let Some(p) = self
                        .sh
                        .cfg
                        .people
                        .iter()
                        .find(|p| p.who == e.to && !p.key.is_empty())
                    {
                        let tag = format!("sb:{}:tell:{}:{}", self.sh.board_id, e.ask, b.seq);
                        self.sh
                            .issue("note", json!({"to": p.key, "text": e.text, "tag": tag}))
                            .await
                            .map_err(|err| {
                                format!("note to {} for ask {} not sent: {err}", e.to, e.ask)
                            })?;
                    }
                }
                "reply" => {
                    if let Some(url) = &self.sh.cfg.reply {
                        let (addr, path) = url
                            .split_once('/')
                            .map_or((url.as_str(), "/".to_string()), |(a, p)| {
                                (a, format!("/{p}"))
                            });
                        let body = json!({"ask": e.ask, "line": crate::line_name(e.line), "to": e.to, "text": e.text});
                        let sig = crate::sign(
                            self.sh.secrets.hook.as_bytes(),
                            wall_ms(),
                            body.to_string().as_bytes(),
                        );
                        http::post_json(
                            addr,
                            &path,
                            &[("x-switchboard-signature", &sig)],
                            &body,
                            Duration::from_secs(20),
                        )
                        .await
                        .map_err(|err| format!("answer for ask {} not sent: {err}", e.ask))?;
                    }
                }
                // A `do` ran, or did not, in the worker's own request.
                _ => {}
            }
            b.done += 1;
        }
        if b.live {
            crate::write_mark(&self.sh.cfg.dir, b.seq)?;
        }
        Ok(())
    }
}

/// The arguments a worker may pass with each op. An argument not named
/// here is dropped, and `page` is never the worker's to set.
fn op_args(op: &str) -> &'static [&'static str] {
    match op {
        "readpage" => &["kinds", "ids", "since", "after", "where", "fields", "limit"],
        "peek" => &[],
        "insert" => &["kind", "text", "x", "y", "after", "idempotency_key"],
        "write" => &["card", "text", "kind", "idempotency_key"],
        "splice" => &["card", "pos", "del", "text", "idempotency_key"],
        "move" => &["card", "x", "y", "w", "h"],
        "rekind" => &["card", "kind", "idempotency_key"],
        "prop" => &["card", "key", "value", "idempotency_key"],
        "putblob" => &["data"],
        "table_append" => &["card", "rows", "text"],
        "delete" => &["card", "idempotency_key"],
        _ => &[],
    }
}

/// One op from a worker: the board decides, and only then does the
/// body run it, on the page the board named.
// r[impl switchboard.fence]
async fn worker_op(sh: &Shared, worker: &str, v: &Value) -> Value {
    let refused = json!({"ok": false, "error": "refused"});
    let op = v
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let ask = v.get("ask").and_then(Value::as_i64).unwrap_or(0);
    let page = v
        .get("page")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let args = v.get("args").cloned().unwrap_or_else(|| json!({}));
    let Some(given) = args.as_object() else {
        return refused;
    };
    let kind = given
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let bytes = args.to_string().len() as i64;
    let ev = Event::Op {
        worker: worker.to_string(),
        ask,
        op: op.clone(),
        page: page.clone(),
        kind,
        bytes,
    };
    let Ok(out) = sh.submit(ev).await else {
        return refused;
    };
    let Some(go) = out.effects.iter().find(|e| e.kind == "do") else {
        return refused;
    };
    let mut clean = serde_json::Map::new();
    for k in op_args(&op) {
        if let Some(x) = given.get(*k) {
            clean.insert((*k).to_string(), x.clone());
        }
    }
    if op == "create" {
        // A page on the worker's own desk. Its real name carries the
        // board's id, so it can not meet another page's name.
        let name = format!(
            "{}-{}",
            slug(&go.target),
            &sh.board_id[..6.min(sh.board_id.len())]
        );
        return match sh.issue("create", json!({"name": name})).await {
            Ok(r) => {
                let real = ["roster", "id", "page"]
                    .iter()
                    .find_map(|k| r.get(*k).and_then(Value::as_str))
                    .unwrap_or(&name)
                    .to_string();
                sh.learn(&go.target, &real);
                json!({"ok": true, "result": {"page": page}})
            }
            Err(e) => json!({"ok": false, "error": e}),
        };
    }
    let Some(real) = sh.real(&go.target) else {
        return json!({"ok": false, "error": "that page does not exist yet"});
    };
    clean.insert("page".into(), json!(real));
    match sh.issue(&op, Value::Object(clean)).await {
        Ok(result) => json!({"ok": true, "result": result}),
        Err(e) => json!({"ok": false, "error": e}),
    }
}

/// Notes that reach the switchboard's body: the worker's `took`,
/// `told`, `finished`, and a person's `nod` and `ask:`. A note is read
/// in full from the inbox, stepped, and only then acked, so a crash in
/// between reads it again and the key `note:<id>` keeps it one ask.
async fn note_pump(sh: Arc<Shared>, token: String) {
    let Some(b) = sh.cfg.bridge.clone() else {
        return;
    };
    let workers: Vec<(String, String)> = sh
        .cfg
        .workers
        .iter()
        .map(|w| (w.handle.clone(), w.key.clone()))
        .collect();
    let head = [("x-nina-bridge-token", token.as_str())];
    let mut cursor: u64 = 0;
    let mut done: HashSet<String> = HashSet::new();
    loop {
        let path = format!("/agent/watch?after={cursor}&ms=20000");
        match http::get_json(&b.addr, &path, &head, Duration::from_secs(40)).await {
            Ok(v) => {
                cursor = v.get("cursor").and_then(Value::as_u64).unwrap_or(cursor);
                let any = v.get("events").and_then(Value::as_array).is_some_and(|es| {
                    es.iter()
                        .any(|e| e.get("type").and_then(Value::as_str) == Some("note"))
                });
                if !any {
                    continue;
                }
            }
            Err(e) => {
                eprintln!("switchboard: watch: {e}");
                tokio::time::sleep(Duration::from_secs(2)).await;
                continue;
            }
        }
        let body = json!({"op": "inbox", "args": {"since": 0}, "by": "switchboard"});
        let Ok(v) = http::post_json(
            &b.addr,
            "/agent/issue",
            &head,
            &body,
            Duration::from_secs(20),
        )
        .await
        else {
            continue;
        };
        let posts = v
            .pointer("/result/posts")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut acks: Vec<Value> = Vec::new();
        for p in posts {
            let s = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            // A body numbers its notes: the id is a number on a thin
            // and may be a string elsewhere. It is acked as it came.
            let raw = p.get("id").cloned().unwrap_or(Value::Null);
            let id = match &raw {
                Value::String(x) => x.clone(),
                Value::Number(n) => n.to_string(),
                _ => String::new(),
            };
            if id.is_empty() || done.contains(&id) {
                continue;
            }
            let at = p.get("at").and_then(Value::as_i64).unwrap_or_else(wall_ms);
            if let Some(ev) =
                crate::note_event(&sh.cfg.people, &workers, &s("from"), &id, &s("text"), at)
            {
                if sh.submit(ev).await.is_err() {
                    continue;
                }
            }
            done.insert(id);
            acks.push(raw);
        }
        if !acks.is_empty() {
            let body = json!({"op": "ack", "args": {"ids": acks}, "by": "switchboard"});
            let _ = http::post_json(
                &b.addr,
                "/agent/issue",
                &head,
                &body,
                Duration::from_secs(20),
            )
            .await;
        }
    }
}

async fn handle(sh: Arc<Shared>, req: Request) -> (u16, String) {
    let now = wall_ms();
    // Retell's custom-tool webhook. The path segment is a credential;
    // when SWITCHBOARD_RETELL_KEY is set the payload signature must
    // verify too. A push becomes one ordinary voice ask, so the
    // journal, budgets, draft reach and approver gate are unchanged.
    if req.method == "POST" {
        if let Some(token) = req.path.strip_prefix("/hook/retell/") {
            let good_path = crate::same(&sh.secrets.retell_path, token);
            let good_sig = sh.secrets.retell_key.is_empty()
                || crate::verify_retell(
                    sh.secrets.retell_key.as_bytes(),
                    req.header("x-retell-signature"),
                    &req.body,
                    now,
                );
            let v = req.json();
            if v.as_ref()
                .and_then(|x| x.get("name"))
                .and_then(Value::as_str)
                == Some("verify_pin")
            {
                if good_path && good_sig {
                    let pins = crate::parse_voice_pins(&sh.secrets.voice_pins);
                    if let Some((correct, proof)) = v.as_ref().and_then(|x| {
                        crate::retell_verify_pin(x, &pins, sh.secrets.pin_proof.as_bytes(), now)
                    }) {
                        let mut out = json!({"correct": correct});
                        if let Some(proof) = proof {
                            out["proof"] = json!(proof);
                        }
                        return (200, out.to_string());
                    }
                }
                sh.refused.fetch_add(1, Ordering::Relaxed);
                return (202, "{}".into());
            }
            let verified = v
                .as_ref()
                .and_then(|x| {
                    let args = x.get("args")?;
                    let call = x.get("call")?;
                    let proof = args.get("proof")?.as_str()?;
                    let call_id = call.get("call_id")?.as_str()?;
                    let from = call.get("from_number")?.as_str()?;
                    Some(crate::verify_pin_proof(
                        sh.secrets.pin_proof.as_bytes(),
                        proof,
                        call_id,
                        from,
                        now,
                    ))
                })
                .unwrap_or(false);
            let ev = v
                .as_ref()
                .and_then(|x| crate::retell_event(x, now, verified));
            match ev {
                Some(ev) if good_path && good_sig => {
                    let _ = sh.submit(ev).await;
                }
                _ => {
                    sh.refused.fetch_add(1, Ordering::Relaxed);
                }
            }
            return (202, "{}".into());
        }
    }
    match (req.method.as_str(), req.path.as_str()) {
        // The two hooks answer the same whatever they did with the
        // event: a sender learns nothing from the answer.
        ("POST", "/hook") | ("POST", "/hook/obsession") => {
            let obsession = req.path.ends_with("/obsession");
            let (secret, header) = if obsession {
                (&sh.secrets.obsession, req.header("x-obsession-signature"))
            } else {
                (&sh.secrets.hook, req.header("x-switchboard-signature"))
            };
            let signed = crate::verify(secret.as_bytes(), header, &req.body, now);
            let ev = req.json().and_then(|v| {
                if obsession {
                    crate::obsession_event(&v, signed)
                } else {
                    crate::hook_event(&v, signed)
                }
            });
            // An event without a good signature is counted here and goes
            // no further: it is not journaled, so a stranger cannot fill
            // the disk.
            match ev {
                Some(ev) if signed => {
                    let _ = sh.submit(ev).await;
                }
                _ => {
                    sh.refused.fetch_add(1, Ordering::Relaxed);
                }
            }
            (202, "{}".into())
        }
        ("POST", "/worker") => {
            if !req.local || !crate::same(&sh.secrets.worker, req.bearer()) {
                return (401, "{}".into());
            }
            let Some(v) = req.json() else {
                return (200, r#"{"ok":false}"#.into());
            };
            if v.get("type").and_then(Value::as_str) == Some("next") {
                // The worker's next wake, or null after `ms` (at most 25 s).
                let ms = v
                    .get("ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(20_000)
                    .min(25_000);
                let until = Instant::now() + Duration::from_millis(ms);
                loop {
                    let bell = sh.wake_bell.notified();
                    if let Some(w) = sh.wakes.lock().unwrap().pop_front() {
                        return (200, json!({"ok": true, "wake": w}).to_string());
                    }
                    let left = until.saturating_duration_since(Instant::now());
                    if left.is_zero() || tokio::time::timeout(left, bell).await.is_err() {
                        return (200, r#"{"ok":true,"wake":null}"#.into());
                    }
                }
            }
            if v.get("type").and_then(Value::as_str) == Some("op") {
                // One token is one worker: the first in the config.
                let Some(w) = sh.cfg.workers.first() else {
                    return (200, r#"{"ok":false,"error":"refused"}"#.into());
                };
                return (200, worker_op(&sh, &w.handle, &v).await.to_string());
            }
            let ask = v.get("ask").and_then(Value::as_i64).unwrap_or(-1);
            let text = v
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let ev = match v.get("type").and_then(Value::as_str) {
                Some("took") => Event::Took { ask },
                Some("told") => Event::Told { ask, text },
                Some("finished") => Event::Finished { ask, text },
                _ => return (200, r#"{"ok":false}"#.into()),
            };
            let n = sh.submit(ev).await.map(|o| o.effects.len()).unwrap_or(0);
            (200, json!({"ok": true, "effects": n}).to_string())
        }
        // A stand-in for the note pump, for a test or a first day: the
        // token stands where a person's signature will.
        ("POST", "/nina") => {
            if !req.local || !crate::same(&sh.secrets.nina, req.bearer()) {
                return (401, "{}".into());
            }
            let Some(v) = req.json() else {
                return (200, r#"{"ok":false}"#.into());
            };
            let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            let Some(p) = sh.cfg.people.iter().find(|p| p.who == s("who")) else {
                return (200, r#"{"ok":false}"#.into());
            };
            let ev = match v.get("type").and_then(Value::as_str) {
                // An ask with no id of its own gets the clock for one,
                // so two asks are never taken for one event.
                Some("asked") => {
                    let id = if s("id").is_empty() {
                        now.to_string()
                    } else {
                        s("id")
                    };
                    Event::Asked {
                        key: format!("nina:{id}"),
                        line: crate::NINA,
                        from: p.key.clone(),
                        text: s("text"),
                        signed: true,
                        verified: false,
                        at: now,
                    }
                }
                Some("nod") => Event::Nod {
                    ask: v.get("ask").and_then(Value::as_i64).unwrap_or(-1),
                    who: p.who.clone(),
                    yes: v.get("yes").and_then(Value::as_bool).unwrap_or(false),
                },
                _ => return (200, r#"{"ok":false}"#.into()),
            };
            match sh.submit(ev).await {
                Ok(o) => {
                    let ask = o
                        .effects
                        .iter()
                        .find(|e| e.kind == "show")
                        .map_or(-1, |e| e.ask);
                    (
                        200,
                        json!({"ok": true, "seq": o.seq, "ask": ask}).to_string(),
                    )
                }
                Err(e) => (200, json!({"ok": false, "error": e}).to_string()),
            }
        }
        ("GET", "/ledger") if req.local => (200, ledger_json(&sh).to_string()),
        ("GET", "/health") => {
            let (tx, rx) = oneshot::channel();
            let sent = sh
                .jobs
                .lock()
                .unwrap()
                .send(Job::Stats { reply: tx })
                .is_ok();
            let stats = if sent {
                rx.await.unwrap_or(Value::Null)
            } else {
                Value::Null
            };
            (
                200,
                json!({
                    "ok": sent,
                    "rules": crate::rules_hash(),
                    "refused": sh.refused.load(Ordering::Relaxed),
                    "delivery": sh.delivery_error.lock().unwrap().clone(),
                    "board": stats,
                })
                .to_string(),
            )
        }
        _ => (404, "{}".into()),
    }
}

/// Start the edge. It returns once the journal is replayed and the
/// socket is bound.
pub async fn start(cfg: Config, secrets: Secrets) -> Result<Edge, String> {
    std::fs::create_dir_all(&cfg.dir).map_err(|e| format!("{}: {e}", cfg.dir.display()))?;
    // The board's own name for idempotency keys: made once, kept with
    // the journal it belongs to.
    let id_path = cfg.dir.join("board-id");
    let board_id = match std::fs::read_to_string(&id_path) {
        Ok(s) if !s.trim().is_empty() => s.trim().to_string(),
        _ => {
            let seed = format!("{}:{}:{:?}", wall_ms(), std::process::id(), cfg.dir);
            let id = blake3::hash(seed.as_bytes()).to_hex()[..12].to_string();
            std::fs::write(&id_path, &id).map_err(|e| format!("{}: {e}", id_path.display()))?;
            id
        }
    };
    let token = match &cfg.bridge {
        Some(b) => std::fs::read_to_string(&b.token_file)
            .map_err(|e| format!("{}: {e}", b.token_file.display()))?
            .trim()
            .to_string(),
        None => String::new(),
    };
    let (job_tx, job_rx) = mpsc::channel::<Job>();
    let (sink_tx, mut sink_rx) = tmpsc::unbounded_channel::<Batch>();
    let (ready_tx, ready_rx) = mpsc::channel();
    let core_cfg = cfg.clone();
    std::thread::Builder::new()
        .name("switchboard-core".into())
        .spawn(move || core_thread(core_cfg, job_rx, sink_tx, ready_tx))
        .map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || {
        ready_rx
            .recv()
            .unwrap_or_else(|_| Err("the core did not start".into()))
    })
    .await
    .map_err(|e| e.to_string())??;

    let listener = TcpListener::bind(&cfg.listen)
        .await
        .map_err(|e| format!("bind {}: {e}", cfg.listen))?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    let audit = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(cfg.dir.join("effects.jsonl"))
        .ok();
    // The pages the config names, then the ones this board has made.
    let mut pages = cfg.pages.clone();
    if let Ok(text) = std::fs::read_to_string(cfg.dir.join("pages.json")) {
        if let Ok(made) = serde_json::from_str::<HashMap<String, String>>(&text) {
            for (k, v) in made {
                pages.entry(k).or_insert(v);
            }
        }
    }
    let shared = Arc::new(Shared {
        cfg,
        secrets,
        ledger: Mutex::new(BTreeMap::new()),
        refused: AtomicU64::new(0),
        jobs: Mutex::new(job_tx),
        token: token.clone(),
        board_id,
        pages: Mutex::new(pages),
        wakes: Mutex::new(std::collections::VecDeque::new()),
        wake_bell: tokio::sync::Notify::new(),
        delivery_error: Mutex::new(None),
    });

    let mut sinks = Sinks {
        sh: Arc::clone(&shared),
        cards: HashMap::new(),
        audit,
    };
    let sink_task = tokio::spawn(async move {
        while let Some(mut b) = sink_rx.recv().await {
            let mut backoff = Duration::from_millis(250);
            loop {
                match sinks.batch(&mut b).await {
                    Ok(()) => {
                        *sinks.sh.delivery_error.lock().unwrap() = None;
                        break;
                    }
                    Err(e) => {
                        let msg = format!("batch {} stuck at effect {} of {}: {e}", b.seq, b.done + 1, b.effects.len());
                        eprintln!("switchboard: {msg}; retrying");
                        *sinks.sh.delivery_error.lock().unwrap() = Some(msg);
                        tokio::time::sleep(backoff).await;
                        backoff = (backoff * 2).min(Duration::from_secs(5));
                    }
                }
            }
        }
    });
    let pump_task = tokio::spawn(note_pump(Arc::clone(&shared), token));
    let sh = Arc::clone(&shared);
    let accept_task = tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else {
                continue;
            };
            let sh = Arc::clone(&sh);
            tokio::spawn(async move {
                let _ = sock.set_nodelay(true);
                match http::read_request(&mut sock).await {
                    Ok(req) => {
                        let (status, body) = handle(sh, req).await;
                        http::respond(&mut sock, status, &body).await;
                    }
                    Err((status, _)) => http::respond(&mut sock, status, "{}").await,
                }
            });
        }
    });
    Ok(Edge {
        addr,
        shared,
        tasks: vec![sink_task, pump_task, accept_task],
    })
}
