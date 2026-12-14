//! Bridge state — the direct port of agent-mcp.ts's mutable core.
//!
//! Commands travel bridge → app on a held long-poll (`GET /agent/cmd`):
//! a queued command answers the poll at once, an empty queue parks the
//! poll as `waiter` until a command lands or `POLL_MS` passes and it
//! gets a `noop`. Results travel app → bridge on `POST /agent/res` and
//! resolve the `pending` entry keyed by seq. Events travel app →
//! bridge on `POST /agent/event` into a ring buffer; `/agent/watch`
//! long-polls it per watcher filter.
//!
//! Time comes from `tokio::time` everywhere so tests can pause it.

use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::io::AsyncReadExt;
use tokio::sync::{oneshot, Mutex, Notify};
use tokio::time::{Duration, Instant};

/// A held long-poll answers `noop` after this (agent-mcp.ts POLL_MS).
pub const POLL_MS: u64 = 20_000;
/// How long an issued command waits for an app to attach (ATTACH_MS).
pub const ATTACH_MS: u64 = 10_000;
/// How long an issued command waits for its result (CMD_MS).
pub const CMD_MS: u64 = 90_000;
/// Event ring depth (EV_MAX).
const EV_MAX: usize = 500;
/// `lastPoll` counts as "app live" for this long after a GET arrives.
const APP_POLL_FRESH_MS: u64 = 8_000;

/// One queued command for the app — the JSON `GET /agent/cmd` answers.
#[derive(Debug, Clone)]
pub struct Cmd {
    pub seq: u64,
    pub op: String,
    pub args: Value,
}

impl Cmd {
    pub fn noop() -> Self {
        Cmd { seq: 0, op: "noop".into(), args: json!({}) }
    }
    /// What the app's poll reads. The keycard stamp moves from the args
    /// to the envelope's `key`: a caller writes the args, and only the
    /// bridge writes the envelope, so the app trusts `key` alone.
    // r[impl app.agent-mcp.keycard.delegate]
    pub fn json(&self) -> Value {
        let mut args = self.args.clone();
        let key = args.as_object_mut().and_then(|o| o.remove("__key"));
        let mut out = json!({"seq": self.seq, "op": self.op, "args": args});
        if let Some(k) = key {
            out["key"] = k;
        }
        out
    }
}

#[derive(Default)]
struct Watch {
    after: u64,
    kinds: Option<Vec<String>>,
    card: Option<String>,
}

struct Core {
    seq: AtomicU64,
    queue: Mutex<VecDeque<Cmd>>,
    /// The app's held long-poll: at most one, a second supersedes.
    /// The id lets a timed-out poll clear only its own waiter, never a
    /// newer poll's (senders aren't comparable).
    waiter: Mutex<Option<(u64, oneshot::Sender<Cmd>)>>,
    waiter_id: AtomicU64,
    /// Result waiters keyed by seq.
    pending: Mutex<HashMap<u64, oneshot::Sender<(bool, Value)>>>,
    /// Arrival time of the latest `GET /agent/cmd`.
    last_poll: Mutex<Option<Instant>>,
    /// The attached tab's session id — last poll wins.
    session: Mutex<Option<String>>,
    /// The tab's keeper link, as the app reports it (?link=, event).
    tab_link: Mutex<Option<(bool, Instant)>>,
    tab_down: Mutex<Option<(String, Instant)>>,
    /// Event ring + the wake the /agent/watch loops sleep on.
    ev_seq: AtomicU64,
    ev_buf: Mutex<VecDeque<Value>>,
    ev_wake: Notify,
    /// Bridge start, for uptimeS.
    started: Instant,
    /// Wall-clock start for health's `started` ISO field.
    started_unix_ms: u64,
    /// The port this bridge serves (or proxies for) — error strings
    /// name it, same as agent-mcp.ts's `?agent=${PORT}`.
    port: u16,
}

#[derive(Clone)]
pub struct Bridge {
    c: Arc<Core>,
}

fn unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl Bridge {
    pub fn new(port: u16) -> Self {
        Bridge {
            c: Arc::new(Core {
                seq: AtomicU64::new(0),
                queue: Mutex::new(VecDeque::new()),
                waiter: Mutex::new(None),
                waiter_id: AtomicU64::new(0),
                pending: Mutex::new(HashMap::new()),
                last_poll: Mutex::new(None),
                session: Mutex::new(None),
                tab_link: Mutex::new(None),
                tab_down: Mutex::new(None),
                ev_seq: AtomicU64::new(0),
                ev_buf: Mutex::new(VecDeque::new()),
                ev_wake: Notify::new(),
                started: Instant::now(),
                started_unix_ms: unix_ms(),
                port,
            }),
        }
    }

    /// appLive(): a held long-poll, or a poll arrival in the last 8 s.
    /// `pending` alone does NOT count — a queued command issued before
    /// any app ever polled must not satisfy the attach check.
    /// The "no app connected" error, saying when the app last polled:
    /// "never" is a tab that has not booted or was opened without
    /// `?agent=PORT`; an old poll is a tab that went away (closed,
    /// reloaded elsewhere, killed). The bare message could not tell them
    /// apart (docs/devlog/fieldguide-2026-12-01.md).
    async fn no_app(&self) -> String {
        let heard = match *self.c.last_poll.lock().await {
            Some(t) => format!("the app last polled {}s ago", t.elapsed().as_secs()),
            None => "no app has polled this bridge yet".to_string(),
        };
        format!("no app connected ({heard}) — open the app with ?agent={}", self.c.port)
    }

    pub async fn app_live(&self) -> bool {
        if self.c.waiter.lock().await.is_some() {
            return true;
        }
        match *self.c.last_poll.lock().await {
            Some(t) => t.elapsed() < Duration::from_millis(APP_POLL_FRESH_MS),
            None => false,
        }
    }

    /// `GET /agent/cmd`: stamp the poll, note the session and link,
    /// answer a queued command at once or park up to POLL_MS for one.
    /// A second held poll supersedes the first with a noop.
    pub async fn poll_cmd(&self, session: &str, link: Option<bool>) -> Cmd {
        self.poll_cmd_io(session, link, None::<&mut tokio::io::Empty>)
            .await
    }

    /// `poll_cmd` holding the poll's own socket: when the conn dies
    /// the waiter frees at once (agent-mcp.ts's `req.on('close')`) —
    /// without it a command issued in the gap writes to a dead conn
    /// and is lost. A pipelined byte counts as dead too: one request
    /// per conn, `connection: close`.
    pub async fn poll_cmd_io<R: tokio::io::AsyncRead + Unpin>(
        &self,
        session: &str,
        link: Option<bool>,
        mut conn: Option<&mut R>,
    ) -> Cmd {
        *self.c.last_poll.lock().await = Some(Instant::now());
        {
            let mut s = self.c.session.lock().await;
            if let Some(old) = s.as_ref() {
                if old != session {
                    eprintln!("[agent] session {old} -> {session}");
                }
            }
            *s = Some(session.to_string());
        }
        if let Some(up) = link {
            self.note_link(up, None).await;
        }
        if let Some(c) = self.c.queue.lock().await.pop_front() {
            return c;
        }
        let (tx, rx) = oneshot::channel::<Cmd>();
        let id = self.c.waiter_id.fetch_add(1, Ordering::SeqCst) + 1;
        {
            let mut w = self.c.waiter.lock().await;
            if let Some((_, old)) = w.take() {
                // Superseded polls get a noop, not a hang.
                let _ = old.send(Cmd::noop());
            }
            // Re-check the queue under the waiter slot: a command that
            // landed between the first check and now would otherwise
            // sit out the whole POLL_MS (node couldn't interleave
            // there; two lock acquisitions can).
            if let Some(c) = self.c.queue.lock().await.pop_front() {
                return c;
            }
            *w = Some((id, tx));
        }
        let clear = |w: &mut Option<(u64, oneshot::Sender<Cmd>)>| {
            if matches!(*w, Some((wid, _)) if wid == id) {
                *w = None;
            }
        };
        let mut peek = [0u8; 1];
        let cmd = if let Some(rd) = conn.as_mut() {
            tokio::select! {
                r = tokio::time::timeout(Duration::from_millis(POLL_MS), rx) => {
                    match r { Ok(Ok(cmd)) => cmd, _ => { clear(&mut *self.c.waiter.lock().await); Cmd::noop() } }
                }
                _ = rd.read(&mut peek) => {
                    clear(&mut *self.c.waiter.lock().await);
                    Cmd::noop()
                }
            }
        } else {
            match tokio::time::timeout(Duration::from_millis(POLL_MS), rx).await {
                Ok(Ok(cmd)) => cmd,
                _ => {
                    clear(&mut *self.c.waiter.lock().await);
                    Cmd::noop()
                }
            }
        };
        cmd
    }

    /// The event ring's resume cursor (for the bound-mode subscriber
    /// follow, which only wants events posted after it attaches).
    pub fn ev_cursor(&self) -> u64 {
        self.c.ev_seq.load(Ordering::SeqCst)
    }

    /// Queue a command; resolve with the app's posted result.
    /// Fails fast (ATTACH_MS) when no app is connected, fails at `ms`
    /// when the app never answers. Same two-timer shape as `issue()`.
    pub async fn issue(&self, op: &str, args: Value, ms: Option<u64>) -> Result<Value, String> {
        let ms = ms.unwrap_or(CMD_MS);
        let seq = self.c.seq.fetch_add(1, Ordering::SeqCst) + 1;
        let (tx, mut rx) = oneshot::channel::<(bool, Value)>();
        self.c.pending.lock().await.insert(seq, tx);
        self.c.queue.lock().await.push_back(Cmd { seq, op: op.into(), args });
        self.flush_waiter().await;

        let start = Instant::now();
        let attach_at = start + Duration::from_millis(ATTACH_MS);
        let cmd_at = start + Duration::from_millis(ms);
        let mut attach_done = false;

        let cleanup = |c: &Arc<Core>| {
            let c = c.clone();
            async move {
                c.pending.lock().await.remove(&seq);
                c.queue.lock().await.retain(|x| x.seq != seq);
            }
        };

        loop {
            let r = tokio::select! {
                r = &mut rx => Some(r),
                _ = async {
                    if attach_done { std::future::pending::<()>().await } else {
                        tokio::time::sleep_until(attach_at).await
                    }
                } => {
                    attach_done = true;
                    if !self.app_live().await {
                        cleanup(&self.c).await;
                        return Err(self.no_app().await);
                    }
                    continue;
                },
                _ = tokio::time::sleep_until(cmd_at) => {
                    let still_queued =
                        self.c.queue.lock().await.iter().any(|x| x.seq == seq);
                    cleanup(&self.c).await;
                    return Err(if still_queued {
                        self.no_app().await
                    } else {
                        format!("app held {op} for over {}s", ms / 1000)
                    });
                },
            };
            if let Some(r) = r {
                return match r {
                    Ok((true, data)) => Ok(data),
                    Ok((false, data)) => Err(match data {
                        Value::String(s) => s,
                        other => other.to_string(),
                    }),
                    Err(_) => Err("result channel dropped".into()),
                };
            }
        }
    }

    /// Deliver a queued command to a held poll, if both exist.
    async fn flush_waiter(&self) {
        let mut w = self.c.waiter.lock().await;
        if w.is_none() {
            return;
        }
        let mut q = self.c.queue.lock().await;
        if let Some(cmd) = q.pop_front() {
            if let Some((_, tx)) = w.take() {
                let _ = tx.send(cmd);
            }
        }
    }

    /// `POST /agent/res`: resolve the pending command.
    pub async fn post_res(&self, seq: u64, ok: bool, data: Value) {
        if let Some(tx) = self.c.pending.lock().await.remove(&seq) {
            let _ = tx.send((ok, data));
        }
    }

    /// The tab's keeper link, from `?link=` on a poll or a `link`
    /// event. The last drop's reason and time stay after it recovers.
    pub async fn note_link(&self, up: bool, why: Option<&str>) {
        let mut l = self.c.tab_link.lock().await;
        if l.map(|(old, _)| old) != Some(up) {
            *l = Some((up, Instant::now()));
        }
        if !up {
            *self.c.tab_down.lock().await =
                Some((why.filter(|w| !w.is_empty()).unwrap_or("keeper link lost").to_string(), Instant::now()));
        }
    }

    fn link_report(&self, l: Option<(bool, Instant)>, d: Option<(String, Instant)>, live: bool) -> Value {
        json!({
            "link": if !live || l.is_none() { "unknown" } else if l.unwrap().0 { "up" } else { "down" },
            "link_change_age_ms": l.map(|(_, t)| t.elapsed().as_millis() as u64),
            "down_reason": d.as_ref().map(|(w, _)| w.clone()),
            "down_age_s": d.map(|(_, t)| (t.elapsed().as_millis() / 1000) as u64),
        })
    }

    /// `POST /agent/event`: each event gets `n` + `at`, joins the ring,
    /// wakes the watches. `link` events also feed the link report.
    pub async fn post_events(&self, list: Vec<Value>) {
        for raw in list {
            if !raw.is_object() {
                continue;
            }
            if raw.get("type").and_then(Value::as_str) == Some("link") {
                if let Some(up) = raw.get("up").and_then(Value::as_bool) {
                    self.note_link(up, raw.get("why").and_then(Value::as_str)).await;
                }
            }
            let n = self.c.ev_seq.fetch_add(1, Ordering::SeqCst) + 1;
            let mut e = raw;
            let m = e.as_object_mut().unwrap();
            m.insert("n".into(), json!(n));
            m.insert("at".into(), json!(unix_ms()));
            let mut buf = self.c.ev_buf.lock().await;
            buf.push_back(e);
            while buf.len() > EV_MAX {
                buf.pop_front();
            }
        }
        self.c.ev_wake.notify_waiters();
    }

    /// `/agent/watch`: events newer than `after` matching kinds/card,
    /// or [] after `ms`. An empty page is still a valid beat.
    pub async fn watch(
        &self,
        after: u64,
        ms: u64,
        kinds: Option<Vec<String>>,
        card: Option<String>,
    ) -> Value {
        let ms = ms.clamp(100, 60_000);
        let w = Watch { after, kinds, card };
        let deadline = Instant::now() + Duration::from_millis(ms);
        loop {
            {
                let buf = self.c.ev_buf.lock().await;
                let out: Vec<Value> = buf.iter().filter(|e| ev_match(e, &w)).cloned().collect();
                if !out.is_empty() {
                    return json!({"cursor": self.c.ev_seq.load(Ordering::SeqCst), "events": out});
                }
            }
            let now = Instant::now();
            if now >= deadline {
                return json!({"cursor": self.c.ev_seq.load(Ordering::SeqCst), "events": []});
            }
            let _ = tokio::time::timeout_at(deadline, self.c.ev_wake.notified()).await;
        }
    }

    /// `GET /agent/health`.
    pub async fn health(&self, port: u16, version: &str) -> Value {
        let live = self.app_live().await;
        let queued = self.c.queue.lock().await.len();
        let inflight = self.c.pending.lock().await.len();
        let poll_age = self.c.last_poll.lock().await.map(|t| t.elapsed().as_millis() as u64);
        let session = self.c.session.lock().await.clone();
        let l = *self.c.tab_link.lock().await;
        let d = self.c.tab_down.lock().await.clone();
        let mut v = json!({
            "ok": true,
            "version": version,
            "pid": std::process::id(),
            "port": port,
            "started": self.started_iso(),
            "uptimeS": self.c.started.elapsed().as_secs(),
            "connected": live,
            "session": session,
            "queued": queued,
            "inflight": inflight,
            "pollAgeMs": poll_age,
        });
        if let Value::Object(ref mut m) = v {
            if let Value::Object(lr) = self.link_report(l, d, live) {
                m.extend(lr);
            }
        }
        v
    }

    fn started_iso(&self) -> String {
        // RFC3339 without a chrono dep: unix seconds → civil time.
        let secs = self.c.started_unix_ms / 1000;
        iso8601(secs)
    }

    pub async fn queued(&self) -> usize {
        self.c.queue.lock().await.len()
    }

    /// Whether an app's long-poll is parked here now. A poll whose conn
    /// died frees its slot only when this side reads the close, and the
    /// scheduler decides when that is: tests wait on this instead of a
    /// fixed sleep.
    pub async fn holds_poll(&self) -> bool {
        self.c.waiter.lock().await.is_some()
    }
}

fn ev_match(e: &Value, w: &Watch) -> bool {
    e.get("n").and_then(Value::as_u64).unwrap_or(0) > w.after
        && w.kinds
            .as_ref()
            .map(|ks| ks.iter().any(|k| e.get("type").and_then(Value::as_str) == Some(k)))
            .unwrap_or(true)
        && w.card
            .as_ref()
            .map(|c| e.get("card").and_then(Value::as_str) == Some(c.as_str()))
            .unwrap_or(true)
}

/// Seconds → "YYYY-MM-DDTHH:MM:SSZ" (UTC). No chrono in this crate.
fn iso8601(secs: u64) -> String {
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (h, mi, s) = (rem / 3600, (rem % 3600) / 60, rem % 60);
    // civil-from-days (Howard Hinnant's algorithm)
    let z = days as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}
