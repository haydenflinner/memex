//! `metrics::`, the host's measurements read back through Nina.
//!
//! The registry is thread-local, like the runtimes it measures: a live
//! worker, a game session and a test thread each answer for the work that
//! ran on their own thread. The hot paths write at compile, frame and
//! check granularity only. A snapshot is an owned, serde-ready tree, so a
//! host can merge several threads' answers without borrowing the registry.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};

use lina::native;
use lina::vm::{api::Api, Ctx, Val};

/// How many sparse events one thread keeps. The ring drops the oldest
/// event first; counters and timers still carry the volume.
pub const EVENT_CAPACITY: usize = 256;

/// A cumulative wall-clock timer, in milliseconds.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Timer {
    pub count: u64,
    pub total_ms: f64,
    pub max_ms: f64,
}

impl Timer {
    fn note(&mut self, ms: f64) {
        self.count += 1;
        self.total_ms += ms;
        self.max_ms = self.max_ms.max(ms);
    }

    fn merge(&mut self, other: &Timer) {
        self.count += other.count;
        self.total_ms += other.total_ms;
        self.max_ms = self.max_ms.max(other.max_ms);
    }
}

/// A gauge and when it was last written, milliseconds after the Unix
/// epoch. The timestamp is what lets snapshots merge last-write-wins.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Gauge {
    pub value: f64,
    pub at_unix_ms: u64,
}

/// One sparse notable event. Tags are strings by design: the ring is a
/// diagnostic trace, not the place for high-volume numeric data.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Event {
    pub at_unix_ms: u64,
    /// A thread-local sequence number. It orders same-millisecond events
    /// inside one snapshot; across merged snapshots it is only a tie hint.
    pub seq: u64,
    pub kind: String,
    pub tags: BTreeMap<String, String>,
}

/// What one jit source has cost on this thread. `compile_ms`, `emit_ms`,
/// `load_ms` and `run_ms` are cumulative; `last_run_ms` is the last
/// high-level `jit::` call's run phase, including a 0.0 picture-cache hit.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct JitSource {
    pub bytes: u64,
    pub compiles: u64,
    pub compile_ms: f64,
    pub emit_ms: f64,
    pub load_ms: f64,
    /// High-level `jit::call`/`raster`/`map` uses.
    pub uses: u64,
    /// Logical calls inside those uses: one scalar call, or one per grid
    /// cell. A picture-cache hit adds 0.
    pub calls: u64,
    pub run_ms: f64,
    pub last_run_ms: f64,
    pub last_run_at_unix_ms: u64,
}

impl JitSource {
    fn merge(&mut self, other: &JitSource) {
        self.bytes = self.bytes.max(other.bytes);
        self.compiles += other.compiles;
        self.compile_ms += other.compile_ms;
        self.emit_ms += other.emit_ms;
        self.load_ms += other.load_ms;
        self.uses += other.uses;
        self.calls += other.calls;
        self.run_ms += other.run_ms;
        if other.last_run_at_unix_ms >= self.last_run_at_unix_ms {
            self.last_run_ms = other.last_run_ms;
            self.last_run_at_unix_ms = other.last_run_at_unix_ms;
        }
    }
}

/// The jit-specific measurements, keyed by the BLAKE3 hex of the source.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct JitMetrics {
    pub sources: BTreeMap<String, JitSource>,
}

/// One thread's measurements. Merge snapshots from several threads with
/// [`Snapshot::merge`]; counters and durations add, timer maxima take the
/// maximum, gauges take the newest timestamp, and the event ring keeps the
/// newest [`EVENT_CAPACITY`] events.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Snapshot {
    pub counters: BTreeMap<String, u64>,
    pub timers: BTreeMap<String, Timer>,
    pub gauges: BTreeMap<String, Gauge>,
    pub events: Vec<Event>,
    pub jit: JitMetrics,
}

impl Snapshot {
    /// Merge `other` into this snapshot.
    pub fn merge(&mut self, other: &Snapshot) {
        for (name, n) in &other.counters {
            *self.counters.entry(name.clone()).or_insert(0) += n;
        }
        for (name, timer) in &other.timers {
            self.timers.entry(name.clone()).or_default().merge(timer);
        }
        for (name, gauge) in &other.gauges {
            let slot = self.gauges.entry(name.clone()).or_default();
            if gauge.at_unix_ms >= slot.at_unix_ms {
                *slot = *gauge;
            }
        }
        self.events.extend(other.events.iter().cloned());
        self.events.sort_by(|a, b| {
            a.at_unix_ms
                .cmp(&b.at_unix_ms)
                .then(a.seq.cmp(&b.seq))
                .then_with(|| a.kind.cmp(&b.kind))
        });
        if self.events.len() > EVENT_CAPACITY {
            let drop = self.events.len() - EVENT_CAPACITY;
            self.events.drain(..drop);
        }
        for (hash, source) in &other.jit.sources {
            self.jit
                .sources
                .entry(hash.clone())
                .or_default()
                .merge(source);
        }
    }
}

#[derive(Default)]
struct Registry {
    counters: BTreeMap<String, u64>,
    timers: BTreeMap<String, Timer>,
    gauges: BTreeMap<String, Gauge>,
    events: VecDeque<Event>,
    next_event_seq: u64,
    jit: JitMetrics,
}

thread_local! {
    static REGISTRY: RefCell<Registry> = const { RefCell::new(Registry {
        counters: BTreeMap::new(),
        timers: BTreeMap::new(),
        gauges: BTreeMap::new(),
        events: VecDeque::new(),
        next_event_seq: 0,
        jit: JitMetrics { sources: BTreeMap::new() },
    }) };
}

fn now_unix_ms() -> u64 {
    web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn update(f: impl FnOnce(&mut Registry)) {
    REGISTRY.with(|r| f(&mut r.borrow_mut()));
}

/// Add `n` to counter `name`.
pub fn count(name: &str, n: u64) {
    update(|r| *r.counters.entry(name.to_string()).or_insert(0) += n);
}

/// Add one `ms` observation to timer `name`.
pub fn time_ms(name: &str, ms: f64) {
    update(|r| r.timers.entry(name.to_string()).or_default().note(ms));
}

/// Write gauge `name`. The newest write wins when snapshots merge.
pub fn gauge(name: &str, value: f64) {
    let at_unix_ms = now_unix_ms();
    update(|r| {
        r.gauges
            .insert(name.to_string(), Gauge { value, at_unix_ms });
    });
}

/// Record one sparse event. `tags` should name the thing the event
/// happened to, not repeat high-volume measurements.
pub fn event(kind: &str, tags: impl IntoIterator<Item = (String, String)>) {
    let at_unix_ms = now_unix_ms();
    let tags = tags.into_iter().collect();
    update(|r| {
        r.next_event_seq += 1;
        if r.events.len() == EVENT_CAPACITY {
            r.events.pop_front();
        }
        r.events.push_back(Event {
            at_unix_ms,
            seq: r.next_event_seq,
            kind: kind.to_string(),
            tags,
        });
    });
}

/// Record a jit compile. The cost fields add because a source can compile
/// again after the module cache evicts it.
pub(crate) fn jit_compiled(hash: &str, bytes: usize, compile_ms: f64, emit_ms: f64, load_ms: f64) {
    update(|r| {
        let s = r.jit.sources.entry(hash.to_string()).or_default();
        s.bytes = bytes as u64;
        s.compiles += 1;
        s.compile_ms += compile_ms;
        s.emit_ms += emit_ms;
        s.load_ms += load_ms;
    });
}

/// Record one high-level jit use. `calls` counts logical calls: one
/// scalar call, or one per grid cell. A raster-cache hit is a use with zero calls.
pub(crate) fn jit_used(hash: &str, bytes: usize, run_ms: f64, calls: u64) {
    let at_unix_ms = now_unix_ms();
    update(|r| {
        let s = r.jit.sources.entry(hash.to_string()).or_default();
        s.bytes = bytes as u64;
        s.uses += 1;
        s.calls += calls;
        s.run_ms += run_ms;
        s.last_run_ms = run_ms;
        s.last_run_at_unix_ms = at_unix_ms;
    });
}

/// This thread's measurements.
pub fn snapshot() -> Snapshot {
    REGISTRY.with(|cell| {
        let r = cell.borrow();
        Snapshot {
            counters: r.counters.clone(),
            timers: r.timers.clone(),
            gauges: r.gauges.clone(),
            events: r.events.iter().cloned().collect(),
            jit: r.jit.clone(),
        }
    })
}

/// Clear this thread's registry. Tests and benchmark harnesses use this;
/// it is not a page-facing verb.
#[doc(hidden)]
pub fn reset() {
    REGISTRY.with(|cell| *cell.borrow_mut() = Registry::default());
}

fn json_to_val<'gc>(ctx: Ctx<'gc>, v: &serde_json::Value) -> Val<'gc> {
    match v {
        serde_json::Value::Null => Val::Null,
        serde_json::Value::Bool(b) => Val::Bool(*b),
        serde_json::Value::Number(n) => n
            .as_i64()
            .or_else(|| n.as_u64().and_then(|u| i64::try_from(u).ok()))
            .map(Val::Int)
            .or_else(|| n.as_f64().map(Val::Float))
            .unwrap_or(Val::Null),
        serde_json::Value::String(s) => Val::Str(ctx.intern(s)),
        serde_json::Value::Array(items) => {
            ctx.array_val(items.iter().map(|x| json_to_val(ctx, x)).collect())
        }
        serde_json::Value::Object(map) => Val::Dict(
            ctx.new_dict(
                map.iter()
                    .map(|(key, x)| (ctx.intern(key), json_to_val(ctx, x)))
                    .collect(),
            ),
        ),
    }
}

/// `metrics::snapshot()`. This thread's measurements as nested dicts:
/// `counters`, `timers`, `gauges`, `events`, and `jit.sources` keyed by
/// source hash. Measurement, not semantics: two runs differ.
#[native]
#[effects(time)]
#[must_use]
fn snapshot_native<'gc>(ctx: Ctx<'gc>) -> Val<'gc> {
    let json = serde_json::to_value(snapshot()).unwrap_or(serde_json::Value::Null);
    json_to_val(ctx, &json)
}

/// `metrics::now_ms()`. Milliseconds on this thread's clock since its
/// first read: subtract two reads to time a stretch of a program, as
/// `let t0 = metrics::now_ms(); work(); let ms = metrics::now_ms() - t0`.
/// Measurement, not semantics: two runs differ, so keep it out of game
/// state that a tape replays.
#[native]
#[effects(time)]
#[must_use]
fn now_ms_native<'gc>(_ctx: Ctx<'gc>) -> f64 {
    crate::clock_ms()
}

/// Install `metrics`. Part of every runtime's library; it only reads.
pub fn install<'gc>(api: &mut Api<'_, 'gc>) {
    let mut m = api.module("metrics");
    m.add_named("snapshot", snapshot_native);
    m.add_named("now_ms", now_ms_native);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_merges_and_serializes() {
        reset();
        count("a", 2);
        count("a", 3);
        time_ms("t", 4.0);
        time_ms("t", 7.5);
        gauge("g", 1.25);
        event("one", [("k".to_string(), "v".to_string())]);
        jit_compiled("hash", 100, 1.0, 2.0, 3.0);
        jit_used("hash", 100, 6.0, 9);
        let mut a = snapshot();

        reset();
        count("a", 5);
        time_ms("t", 2.5);
        gauge("g", 2.5);
        event("two", []);
        jit_compiled("hash", 100, 2.0, 1.0, 1.0);
        jit_used("hash", 100, 4.0, 2);
        let b = snapshot();
        a.merge(&b);

        assert_eq!(a.counters["a"], 10);
        assert_eq!(a.timers["t"].count, 3);
        assert_eq!(a.timers["t"].total_ms, 14.0);
        assert_eq!(a.timers["t"].max_ms, 7.5);
        assert_eq!(a.gauges["g"].value, 2.5);
        assert_eq!(a.events.len(), 2);
        let source = &a.jit.sources["hash"];
        assert_eq!(source.compiles, 2);
        assert_eq!(source.compile_ms, 3.0);
        assert_eq!(source.uses, 2);
        assert_eq!(source.calls, 11);
        assert_eq!(source.run_ms, 10.0);

        let text = serde_json::to_string(&a).unwrap();
        let back: Snapshot = serde_json::from_str(&text).unwrap();
        assert_eq!(back, a);
    }

    #[test]
    fn mimas_reads_the_hosts_measurements() {
        reset();
        let report = crate::run_source(
            r#"
let jit_src = "fn half(x: float) -> float { x / 2.0 }";
let a = jit::call(jit_src, "half", [4.0])!;
let b = jit::call(jit_src, "half", [4.0])!;
check a + b == 4.0
check metrics::snapshot()["counters"]!["jit.cache.own.hits"]! >= 1
check metrics::snapshot()["timers"]!["jit.run"]!["count"]! >= 2
"#,
        );
        assert!(report.ok(), "compile: {:?} checks: {:#?}", report.compile_error, report.results);
    }

    #[test]
    fn the_event_ring_is_bounded() {
        reset();
        for n in 0..EVENT_CAPACITY + 10 {
            event("turn", [("n".to_string(), n.to_string())]);
        }
        let events = snapshot().events;
        assert_eq!(events.len(), EVENT_CAPACITY);
        assert_eq!(events[0].tags["n"], "10");
        assert_eq!(
            events[EVENT_CAPACITY - 1].tags["n"],
            (EVENT_CAPACITY + 9).to_string()
        );
    }
}
