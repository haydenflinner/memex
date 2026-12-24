//! [`WasmGame`], runs an instrumented game program on wasmgen's
//! resumable wasm instead of the interpreter, under the same
//! [`crate::explore::Runner`] contract [`Game`](crate::game::Game) fills.
//! The emitter's memory-resident design makes a snapshot a memcpy of
//! three ranges (stack `[0, __sp)`, coverage `[cov_base, sink_base)`,
//! heap `[heap_base, __hp)`) so Go-Explore's return-and-explore costs
//! bytes, not a replay.
//!
//! Layout constants come from `lina_wasmgen::wrt`: one word per
//! register on the frame stack, heap objects as `[hdr][words]` where an
//! instance header is `[adt u32][0 u32]` and an array `[data i32][len
//! i32][cap i32]`. Pointers as i32 byte offsets in linear memory.
//! `lina/search/driver.mjs` is the reference implementation of this
//! host.

use std::collections::{BTreeSet, HashMap};

use api::ApiEntry;
use lina_wasmgen::{SinkKind, math_op};
use shared::Ty;
use wasmtime::{Caller, Engine, Func, Global, GlobalType, Linker, Memory, Store, Val, ValType};

use crate::coverage::{self, DecHits, Hits, Plan};
use crate::game::{Ev, Input, Key, PlayerIn};
use crate::DrawPrim;

/// Same guard as the interpreter's frame budget. Wasmtime counts
/// fuel per instruction, not per bytecode op, so the number is a different
/// currency: an op lowers to a handful of wasm instructions.
const FRAME_FUEL: u64 = 64_000_000;

fn frame_fuel() -> u64 {
    std::env::var("WGAME_FUEL")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(FRAME_FUEL)
}

/// Decision-cell stride in the `__dcov` region: `[leafbits u64][dist_t
/// 8×f64 @8][dist_f 8×f64 @72]`.
const DCELL: usize = 136;

/// Tagged-heap object tags. Must match `lina_wasmgen::wrt`'s layout.
/// Every heap object leads with one tag word; instances carry the adt id
/// at +4.
const TAG_ARRAY: u32 = 1;
const TAG_STR: u32 = 2;
const TAG_DICT: u32 = 3;
const TAG_CLOSURE: u32 = 4;
const TAG_INSTANCE: u32 = 5;

/// Field/index table the host walks heap objects through. Built once
/// from the compiled program's `struct_names`/`field_names` so a `W` is
/// "the adt named W", `w.px` is "slot of px in W's field list".
struct Layout {
    /// adt name -> layout id (`"Input"`, `"LRow"`, `"Ev::KeyDown"`).
    adt: HashMap<String, u32>,
    /// adt id -> field names in slot order.
    fields: HashMap<u32, Vec<String>>,
}

/// Host-side handle table (`std::polars` frames, `music::synth`, …),
/// the wasm word is just an index here.
enum Handle {
    /// Index 0, wasm reads a 0 word as Null; real handles start at 1.
    Null,
    /// Parsed CSV frame: header + raw cell strings.
    Csv {
        cols: Vec<String>,
        rows: Vec<Vec<String>>,
    },
    Other,
}

/// Data the env imports reach through `Store<T>`. Everything a frame
/// needs that isn't in linear memory.
struct Host {
    mem: Option<Memory>,
    hp: Option<Global>,
    layout: Layout,
    /// Clone of the program's interner so strids match; runtime strings
    /// (CSV values) intern past the program's table.
    strs: shared::StrInterner,
    input: Input,
    evs: Vec<Ev>,
    handles: Vec<Handle>,
    /// df handle -> materialized `[LRow]` array word. Bump-allocated:
    /// a restore rewinds `__hp` under cached words, so entries must be
    /// dropped there.
    rows_cache: HashMap<u64, i64>,
    /// `fuzz::set` values since the last take, drained into Hits.
    sets: BTreeSet<String>,
    /// Draw calls the frame emitted (only when primcap > 0).
    prims: Vec<DrawPrim>,
    primcap: usize,
    /// Import calls that fell through to the stub, logged once each.
    stubbed: BTreeSet<String>,
    /// Ring buffer of the last few import names, trap diagnostics.
    trace: std::collections::VecDeque<String>,
    /// True while the entry body (b0) runs, `game::quitting()` answers
    /// true so its `game_loop`/`time_loop` while-loop exits immediately:
    /// the entry call exists only to populate top-level `let`s (the shared
    /// entry-local region), not to drive frames.
    in_entry: bool,
}

fn mem_of(caller: &Caller<Host>) -> Memory {
    caller.data().mem.unwrap()
}
/// Can a word of this declared type hold a heap pointer? Only the
/// provably-scalar kinds return false. Instance/array/dict/option/
/// generic/pact fields keep seeding, since under-retention corrupts a
/// restored heap while over-retention just costs bytes.
fn field_may_point(ty: &Ty) -> bool {
    // `str` fields carry tagged str-object pointers in this lane, they
    // must seed liveness like any other heap reference.
    !matches!(
        ty,
        Ty::Int | Ty::Float | Ty::Bool | Ty::Vid(_) | Ty::Null | Ty::Unit | Ty::Never
    )
}

/// Is a declared element type scalar content (`sig_of` hashes those
/// verbatim)? Only the certain scalars. Anything else is treated as
/// pointer-y so element words don't destabilize the signature.
fn scalar_elem(ty: &Ty) -> bool {
    match ty {
        Ty::Int | Ty::Float | Ty::Bool | Ty::Str => true,
        Ty::Option(t) => scalar_elem(t),
        _ => false,
    }
}

fn hp_of(caller: &Caller<Host>) -> Global {
    caller.data().hp.unwrap()
}
fn word_of(v: &Val) -> i64 {
    match v {
        Val::I64(x) => *x,
        Val::I32(x) => *x as i64,
        Val::F64(x) => *x as i64,
        _ => 0,
    }
}
fn num_of(v: &Val) -> f64 {
    match v {
        Val::F64(x) => f64::from_bits(*x),
        Val::I64(x) => *x as f64,
        Val::I32(x) => *x as f64,
        _ => 0.0,
    }
}

fn alloc(caller: &mut Caller<Host>, n: usize) -> i64 {
    let mem = mem_of(caller);
    let hp = hp_of(caller);
    let cur = hp.get(&mut *caller).i32().unwrap_or(0) as usize;
    let need = cur + n;
    if need > mem.size(&mut *caller) as usize * 65536 {
        mem.grow(&mut *caller, (need / 65536 + 1) as u64).ok();
    }
    let next = (cur + n + 7) & !7;
    hp.set(&mut *caller, Val::I32(next as i32)).ok();
    cur as i64
}

fn w64(caller: &mut Caller<Host>, at: i64, v: i64) {
    mem_of(caller).data_mut(&mut *caller)[at as usize..at as usize + 8]
        .copy_from_slice(&v.to_le_bytes());
}
fn w32(caller: &mut Caller<Host>, at: i64, v: u32) {
    mem_of(caller).data_mut(&mut *caller)[at as usize..at as usize + 4]
        .copy_from_slice(&v.to_le_bytes());
}

/// `[tag=1][data i32][len i32][cap i32]` header + element words.
fn write_array(caller: &mut Caller<Host>, words: &[i64]) -> i64 {
    let data = alloc(caller, words.len() * 8);
    for (i, w) in words.iter().enumerate() {
        w64(caller, data + i as i64 * 8, *w);
    }
    let h = alloc(caller, 16);
    w32(caller, h, TAG_ARRAY);
    w32(caller, h + 4, data as u32);
    w32(caller, h + 8, words.len() as u32);
    w32(caller, h + 12, words.len() as u32);
    h
}

/// The element words of the array object at `w`, or `None` when `w` is
/// no array.
fn heap_words(mem: &[u8], w: i64) -> Option<Vec<i64>> {
    let p = usize::try_from(w).ok()?;
    let word = |at: usize| Some(u32::from_le_bytes(mem.get(at..at + 4)?.try_into().ok()?));
    if p % 8 != 0 || word(p)? != TAG_ARRAY {
        return None;
    }
    let (data, len) = (word(p + 4)? as usize, word(p + 8)? as usize);
    let bytes = mem.get(data..data.checked_add(len.checked_mul(8)?)?)?;
    Some(bytes.chunks_exact(8).map(|b| i64::from_le_bytes(b.try_into().unwrap())).collect())
}

/// `xs.extend(more)`: `xs` keeps its header and gets a new buffer with
/// both arrays' words. False when either word is no array.
fn extend_array(caller: &mut Caller<Host>, xs: i64, more: i64) -> bool {
    let mem = mem_of(caller);
    let both = {
        let data = mem.data(&*caller);
        heap_words(data, xs).zip(heap_words(data, more))
    };
    let Some((mut words, tail)) = both else { return false };
    words.extend(tail);
    let data = alloc(caller, words.len() * 8);
    for (i, w) in words.iter().enumerate() {
        w64(caller, data + i as i64 * 8, *w);
    }
    w32(caller, xs + 4, data as u32);
    w32(caller, xs + 8, words.len() as u32);
    w32(caller, xs + 12, words.len() as u32);
    true
}

/// `[tag=5][adt u32][field words @ +8]`. `NewInstance`'s layout.
fn write_inst(caller: &mut Caller<Host>, adt: u32, words: &[i64]) -> i64 {
    let p = alloc(caller, 8 + words.len() * 8);
    w32(caller, p, TAG_INSTANCE);
    w32(caller, p + 4, adt);
    for (i, w) in words.iter().enumerate() {
        w64(caller, p + 8 + i as i64 * 8, *w);
    }
    p
}

/// `[tag=2][data i32][len i32][cap i32]` header + utf8 bytes. The same
/// object `Constant::Str`/`__str_cat` build wasm-side.
fn write_str(caller: &mut Caller<Host>, s: &str) -> i64 {
    let data = alloc(caller, s.len());
    if !s.is_empty() {
        mem_of(caller).data_mut(&mut *caller)[data as usize..data as usize + s.len()]
            .copy_from_slice(s.as_bytes());
    }
    let h = alloc(caller, 16);
    w32(caller, h, TAG_STR);
    w32(caller, h + 4, data as u32);
    w32(caller, h + 8, s.len() as u32);
    w32(caller, h + 12, s.len() as u32);
    h
}

/// A word → utf8 contents iff it's a tagged str object (any region,
/// statics live below `heap_base` but share the layout).
fn heap_str(mem: &[u8], w: i64) -> Option<String> {
    let p = usize::try_from(w).ok()?;
    if p % 8 != 0 || p + 16 > mem.len() {
        return None;
    }
    if u32::from_le_bytes(mem[p..p + 4].try_into().unwrap()) != TAG_STR {
        return None;
    }
    let data = u32::from_le_bytes(mem[p + 4..p + 8].try_into().unwrap()) as usize;
    let len = u32::from_le_bytes(mem[p + 8..p + 12].try_into().unwrap()) as usize;
    if len > (1 << 20) || data + len > mem.len() {
        return None;
    }
    String::from_utf8(mem[data..data + len].to_vec()).ok()
}

/// Build an instance by field name: `vals` maps field names to words;
/// unlisted fields get an empty-array word when the name reads plural
/// (or is `held`), else 0. The JS host's fill rule.
fn inst_named(caller: &mut Caller<Host>, adt: u32, vals: &[(String, i64)]) -> i64 {
    let fields = caller
        .data()
        .layout
        .fields
        .get(&adt)
        .cloned()
        .unwrap_or_default();
    let empty = write_array(caller, &[]);
    let words: Vec<i64> = fields
        .iter()
        .map(|f| {
            vals.iter()
                .find(|(n, _)| n == f)
                .map(|(_, w)| *w)
                .unwrap_or(if f.ends_with('s') || f == "held" {
                    empty
                } else {
                    0
                })
        })
        .collect();
    write_inst(caller, adt, &words)
}

fn ev_variant(caller: &Caller<Host>, name: &str) -> u32 {
    ["Ev::", "", "game::Ev::", "game::"]
        .iter()
        .find_map(|p| caller.data().layout.adt.get(&format!("{p}{name}")))
        .copied()
        .unwrap_or(0)
}

/// A `Key` value as a heap instance: `Key::ArrowUp` is the variant adt
/// with no fields, `Key::Named` carries its raw name in field "0".
fn write_key(caller: &mut Caller<Host>, key: &Key) -> i64 {
    let vname = key.variant_name();
    let adt = ["Key::", "", "game::Key::", "game::"]
        .iter()
        .find_map(|p| caller.data().layout.adt.get(&format!("{p}{vname}")))
        .copied()
        .unwrap_or(0);
    match key {
        Key::Named(name) => {
            let n = write_str(caller, name);
            inst_named(caller, adt, &[("0".into(), n)])
        }
        _ => write_inst(caller, adt, &[]),
    }
}

fn build_input(caller: &mut Caller<Host>) -> i64 {
    let inp = caller.data().input.clone();
    let held: Vec<i64> = inp.held.iter().map(|k| write_key(caller, k)).collect();
    let held_arr = write_array(caller, &held);
    let host_adt = caller.data().layout.adt.get("HostState").copied();
    let host = match host_adt {
        Some(a) => {
            let e = write_str(caller, "");
            inst_named(caller, a, &[("page".into(), e), ("mode".into(), e)])
        }
        None => 0,
    };
    let adt = caller.data().layout.adt.get("Input").copied().unwrap_or(0);
    // `players[0]` mirrors the top-level device fields, the local
    // player is the only one this host drives.
    let players = match caller.data().layout.adt.get("PlayerIn").copied() {
        Some(a) => {
            let p = inst_named(
                caller,
                a,
                &[
                    ("held".into(), held_arr),
                    ("mouse_x".into(), inp.mouse_x.to_bits() as i64),
                    ("mouse_y".into(), inp.mouse_y.to_bits() as i64),
                    ("mouse_down".into(), inp.mouse_down as i64),
                    ("local".into(), 1),
                ],
            );
            write_array(caller, &[p])
        }
        None => write_array(caller, &[]),
    };
    inst_named(
        caller,
        adt,
        &[
            ("held".into(), held_arr),
            ("mouse_x".into(), inp.mouse_x.to_bits() as i64),
            ("mouse_y".into(), inp.mouse_y.to_bits() as i64),
            ("mouse_down".into(), inp.mouse_down as i64),
            ("dt".into(), inp.dt.to_bits() as i64),
            ("host".into(), host),
            ("players".into(), players),
        ],
    )
}

fn build_evs(caller: &mut Caller<Host>) -> i64 {
    let evs = caller.data().evs.clone();
    let mut words = Vec::with_capacity(evs.len());
    for e in evs {
        let (name, vals): (&str, Vec<(String, i64)>) = match e {
            Ev::KeyDown { key, player } => (
                "KeyDown",
                vec![
                    ("key".into(), write_key(caller, &key)),
                    ("player".into(), player),
                ],
            ),
            Ev::KeyUp { key, player } => (
                "KeyUp",
                vec![
                    ("key".into(), write_key(caller, &key)),
                    ("player".into(), player),
                ],
            ),
            Ev::MouseMove { x, y, player } => (
                "MouseMove",
                vec![
                    ("x".into(), x.to_bits() as i64),
                    ("y".into(), y.to_bits() as i64),
                    ("player".into(), player),
                ],
            ),
            Ev::MouseDown {
                x,
                y,
                button,
                player,
            } => (
                "MouseDown",
                vec![
                    ("x".into(), x.to_bits() as i64),
                    ("y".into(), y.to_bits() as i64),
                    ("button".into(), write_str(caller, &button)),
                    ("player".into(), player),
                ],
            ),
            Ev::MouseUp {
                x,
                y,
                button,
                player,
            } => (
                "MouseUp",
                vec![
                    ("x".into(), x.to_bits() as i64),
                    ("y".into(), y.to_bits() as i64),
                    ("button".into(), write_str(caller, &button)),
                    ("player".into(), player),
                ],
            ),
            Ev::Wheel {
                x,
                y,
                dx,
                dy,
                player,
            } => (
                "Wheel",
                vec![
                    ("x".into(), x.to_bits() as i64),
                    ("y".into(), y.to_bits() as i64),
                    ("dx".into(), dx.to_bits() as i64),
                    ("dy".into(), dy.to_bits() as i64),
                    ("player".into(), player),
                ],
            ),
            Ev::JsNote {
                card,
                name,
                text,
                player,
            } => (
                "JsNote",
                vec![
                    ("card".into(), write_str(caller, &card)),
                    ("name".into(), write_str(caller, &name)),
                    ("text".into(), write_str(caller, &text)),
                    ("player".into(), player),
                ],
            ),
            Ev::Midi {
                port,
                bytes,
                at,
                player,
            } => {
                let bytes = write_array(caller, &bytes);
                (
                    "Midi",
                    vec![
                        ("port".into(), write_str(caller, &port)),
                        ("bytes".into(), bytes),
                        ("at".into(), at.to_bits() as i64),
                        ("player".into(), player),
                    ],
                )
            }
        };
        let adt = ev_variant(caller, name);
        words.push(inst_named(caller, adt, &vals));
    }
    write_array(caller, &words)
}

/// `ColorArg` word, a `"#hex"` str object or `0xrrggbb` int, to
/// `Option<[u8;4]>` like the interpreter's `Col`.
fn color_of(caller: &Caller<Host>, w: i64) -> Option<[u8; 4]> {
    let mem = mem_of(caller);
    if let Some(s) = heap_str(mem.data(&*caller), w) {
        return crate::parse_hex_color(&s);
    }
    if w > 0xff {
        Some([
            ((w >> 16) & 0xff) as u8,
            ((w >> 8) & 0xff) as u8,
            (w & 0xff) as u8,
            0xff,
        ])
    } else {
        None
    }
}

/// One CSV row's cells to `LRow` field words, matched by name. Str
/// columns intern, numbers parse to f64 bits.
fn lrow_words(
    caller: &mut Caller<Host>,
    cols: &[String],
    row: &[String],
    lrow_fields: &[String],
) -> Vec<i64> {
    let mut by_name: HashMap<String, i64> = HashMap::new();
    for (i, c) in cols.iter().enumerate() {
        let v = row.get(i).map(String::as_str).unwrap_or("");
        let w = match c.as_str() {
            "id" | "kind" | "name" | "label" | "text" => write_str(caller, v),
            _ => v.parse::<f64>().unwrap_or(0.0).to_bits() as i64,
        };
        by_name.insert(c.clone(), w);
    }
    lrow_fields
        .iter()
        .map(|f| by_name.get(f).copied().unwrap_or(0))
        .collect()
}

fn parse_csv(text: &str) -> (Vec<String>, Vec<Vec<String>>) {
    let mut cols = Vec::new();
    let mut rows = Vec::new();
    for (i, line) in text.trim().lines().enumerate() {
        let cells: Vec<String> = line.split(',').map(|c| c.trim().to_string()).collect();
        if i == 0 {
            cols = cells;
        } else {
            rows.push(cells);
        }
    }
    (cols, rows)
}

/// A `game::*`/`draw::*` call while primcap is on. Reconstruct the
/// `DrawPrim` from the native's declared param names so `spec.scene`'s
/// φ features work identically to the interpreter lane.
fn capture_prim(caller: &mut Caller<Host>, name: &str, args: &[Val], pnames: &[String]) {
    {
        let h = caller.data();
        if h.prims.len() >= h.primcap {
            return;
        }
    }
    let got = |n: &str| -> Option<Val> {
        pnames
            .iter()
            .position(|p| p == n)
            .and_then(|i| args.get(i).cloned())
    };
    let f = |n: &str| -> f64 { got(n).map(|v| num_of(&v)).unwrap_or(0.0) };
    let s = |n: &str| -> String {
        let w = got(n).map(|v| word_of(&v)).unwrap_or(0);
        heap_str(mem_of(caller).data(&*caller), w).unwrap_or_default()
    };
    let col = |n: &str| -> Option<[u8; 4]> {
        got(n)
            .map(|v| word_of(&v))
            .and_then(|w| color_of(caller, w))
    };
    let short = name.rsplit("::").next().unwrap_or(name);
    let prim = match short {
        "rect" => DrawPrim::Rect {
            x: f("x"),
            y: f("y"),
            w: f("w"),
            h: f("h"),
            fill: col("fill"),
            stroke: col("stroke").map(|c| (c, f("sw"))),
            hatch: None,
        },
        "ellipse" => DrawPrim::Ellipse {
            x: f("x"),
            y: f("y"),
            w: f("w"),
            h: f("h"),
            fill: col("fill"),
            stroke: col("stroke").map(|c| (c, f("sw"))),
            hatch: None,
        },
        "line" => DrawPrim::Line {
            x: f("x"),
            y: f("y"),
            x2: f("x2"),
            y2: f("y2"),
            stroke: col("stroke").map(|c| (c, f("sw"))),
            dash: None,
            head: 0.0,
        },
        "sprite" => DrawPrim::Sprite {
            name: s("name"),
            x: f("x"),
            y: f("y"),
            w: f("w"),
            h: f("h"),
            angle: f("angle"),
        },
        "tile" => DrawPrim::Tile {
            name: s("name"),
            x: f("x"),
            y: f("y"),
            w: f("w"),
            h: f("h"),
            tile: f("tile"),
        },
        "text" | "ctext" => DrawPrim::Text {
            x: f("x"),
            y: f("y"),
            text: s("text"),
            size: f("size"),
            fill: col("fill"),
            align: (short == "ctext").then(|| "center".to_string()),
            weight: None,
            family: None,
            stretch: None,
        },
        _ => return,
    };
    caller.data_mut().prims.push(prim);
}

/// `env.n{id}_{ps}_{ret}`. Every function import lands here; the
/// dispatch mirrors driver.mjs's `makeImport`.
fn make_native(
    id: u32,
    name: String,
    ret: char,
    pnames: Vec<String>,
) -> impl Fn(Caller<Host>, &[Val], &mut [Val]) -> wasmtime::Result<()> {
    move |mut caller: Caller<Host>, args: &[Val], results: &mut [Val]| {
        let _ = id;
        {
            let h = caller.data_mut();
            h.trace.push_back(name.clone());
            if h.trace.len() > 48 {
                h.trace.pop_front();
            }
        }
        let word = |i: usize| word_of(args.get(i).unwrap_or(&Val::I64(0)));
        let num = |i: usize| num_of(args.get(i).unwrap_or(&Val::F64(0)));
        let pass = |w: i64| -> Val {
            match ret {
                'f' => Val::F64(w as u64),
                'b' => Val::I32((w != 0) as i32),
                _ => Val::I64(w),
            }
        };
        let mut handled_in_result = false;
        let out: i64 = match name.as_str() {
            "std::polars::from_csv" => {
                let w = word(0);
                let text = heap_str(mem_of(&caller).data(&caller), w).unwrap_or_default();
                let (cols, rows) = parse_csv(&text);
                caller.data_mut().handles.push(Handle::Csv { cols, rows });
                (caller.data().handles.len() - 1) as i64
            }
            "std::polars::col" | "std::polars::lit" => {
                caller.data_mut().handles.push(Handle::Other);
                (caller.data().handles.len() - 1) as i64
            }
            "game::input" => build_input(&mut caller),
            "game::events" => build_evs(&mut caller),
            "game::quitting" => caller.data().in_entry as i64,
            "game::yield_frame" => 0,
            "game::player_count" => caller.data().input.players.len() as i64,
            // no env/`set_fps` on the transpiled path, the host's own rate
            "game::fps" => 60.0f64.to_bits() as i64,
            "music::synth" | "music::sfx" => {
                caller.data_mut().handles.push(Handle::Other);
                (caller.data().handles.len() - 1) as i64
            }
            "fuzz::set" => {
                let w = word(0);
                // `set` takes anon::T, a string arg arrives as a tagged
                // str pointer; ints and float bits keep their own tags.
                let v = heap_str(mem_of(&caller).data(&caller), w).unwrap_or_else(|| {
                    let f = f64::from_bits(w as u64);
                    if f.is_finite() && f.abs() >= 1e-300 {
                        format!("{f}")
                    } else {
                        format!("{w}")
                    }
                });
                caller.data_mut().sets.insert(v);
                handled_in_result = true;
                results.first_mut().map(|r| *r = pass(w));
                0
            }
            "float::abs" => f64::abs(num(0)).to_bits() as i64,
            "float::floor" => num(0).floor().to_bits() as i64,
            "float::min" => f64::min(num(0), num(1)).to_bits() as i64,
            "float::max" => f64::max(num(0), num(1)).to_bits() as i64,
            "float::to" => word(0),
            _ if name.ends_with("::rows") => {
                let h = word(0) as u64;
                if let Some(&w) = caller.data().rows_cache.get(&h) {
                    w
                } else {
                    let cached = caller
                        .data()
                        .handles
                        .get(h as usize)
                        .map(|hh| matches!(hh, Handle::Csv { .. }));
                    let w = if cached == Some(true) {
                        let (cols, rows) = match caller.data().handles.get(h as usize) {
                            Some(Handle::Csv { cols, rows }) => (cols.clone(), rows.clone()),
                            _ => unreachable!(),
                        };
                        let lrow = caller.data().layout.adt.get("LRow").copied().unwrap_or(0);
                        let lf = caller
                            .data()
                            .layout
                            .fields
                            .get(&lrow)
                            .cloned()
                            .unwrap_or_default();
                        let mut insts = Vec::with_capacity(rows.len());
                        for r in &rows {
                            let ws = lrow_words(&mut caller, &cols, r, &lf);
                            insts.push(write_inst(&mut caller, lrow, &ws));
                        }
                        write_array(&mut caller, &insts)
                    } else {
                        write_array(&mut caller, &[])
                    };
                    caller.data_mut().rows_cache.insert(h, w);
                    w
                }
            }
            _ if name.ends_with("]::extend") && extend_array(&mut caller, word(0), word(1)) => 0,
            _ if name.ends_with("::filter") => word(0),
            _ if name.starts_with("game::") || name.starts_with("draw::") => {
                let cap = caller.data().primcap > 0;
                if cap {
                    capture_prim(&mut caller, &name, args, &pnames);
                }
                0
            }
            // `Adt(AdtId(N),..)::method`, builder natives like
            // `synth.vol(0.5)` are value passthrus in the JS host.
            _ if name.starts_with("Adt(") => {
                handled_in_result = true;
                results.first_mut().map(|r| *r = pass(word(0)));
                0
            }
            _ => {
                caller.data_mut().stubbed.insert(name.clone());
                0
            }
        };
        if !handled_in_result && !results.is_empty() {
            results[0] = match ret {
                'f' => Val::F64(out as u64),
                'b' => Val::I32((out != 0) as i32),
                'v' => Val::I64(0),
                _ => Val::I64(out),
            };
        }
        Ok(())
    }
}

/// A wasm-side frame boundary: `w` is the live `W` instance word.
pub struct WasmGame {
    store: Store<Host>,
    tick: Option<Func>,
    draw: Option<Func>,
    g_sp: Global,
    g_hp: Global,
    g_covp: Global,
    g_covbuf: Global,
    g_ptmap: Global,
    g_dcov: Global,
    /// Region bounds for the three-range snapshot.
    cov_base: u32,
    sink_base: u32,
    heap_base: u32,
    /// `plan.decisions[d].conds.len()`, leaf-bit decode width.
    dec_conds: Vec<usize>,
    npoints: usize,
    pub w: i64,
    pub fin: bool,
    pub steps: u64,
    /// Per-adt field names for `sample` walks.
    field_names: HashMap<u32, Vec<String>>,
    /// Per-adt declared member types, parallel to `field_names`, the
    /// compile-time type table (`Program::field_tys`). `heap_val` reads
    /// scalar fields exactly (a `float` field is f64 bits even when they
    /// alias a heap address), and `live_runs` follows only fields whose
    /// type can actually hold a heap pointer.
    field_tys: HashMap<u32, Vec<Ty>>,
    nadts: u32,
    /// The snap whose image was last written into memory, `snapshot`
    /// diffs live memory against it to store deltas (driver.mjs's
    /// `mkDelta`/`storeSnap` scheme).
    last_restored: Option<(WSnap, std::rc::Rc<Vec<u8>>)>,
    /// Small LRU of materialized images, keyed by snap identity
    /// (holding the WSnap keeps the Rc alive so pointers stay unique).
    img_cache: std::collections::VecDeque<(WSnap, std::rc::Rc<Vec<u8>>)>,
    /// Cumulative ns by phase, wGAME_PROF prints at drop.
    prof: std::collections::HashMap<&'static str, u64>,
}

/// Snapshot of a wasm game. Mirrors the JS driver's archive images:
/// either a full packed image of the live ranges ([0,sp) stack,
/// [cov_base,sink_base) coverage, [heap_base,hp) heap) or a delta of
/// byte-runs against a base snap's image; every 256th depth is
/// anchored full so materialization walks bounded chains.
#[derive(Clone)]
pub struct WSnap {
    inner: std::rc::Rc<SnapInner>,
}
struct SnapInner {
    base: Option<WSnap>,
    /// Full packed image, set only for anchored snaps.
    img: Option<std::rc::Rc<Vec<u8>>>,
    /// Delta runs vs `base`'s materialized image, addressed by wasm
    /// address (mapped through this snap's own extents on restore).
    d_off: Vec<u32>,
    d_len: Vec<u32>,
    d_bytes: Vec<u8>,
    /// Packed image length: sp + (sink_base-cov_base) + Σ live runs.
    img_len: u32,
    sp: u32,
    hp: u32,
    /// Live-heap runs (wasm addr, len), only objects reachable from
    /// `w`/stack are imaged; the bump arena's dead prefix is skipped.
    runs: Vec<(u32, u32)>,
    w: i64,
    fin: bool,
    cov_base: u32,
    sink_base: u32,
    depth: u32,
    /// Distance to the nearest image-anchored ancestor; snaps past
    /// `MAX_CHAIN` are anchored full so materialization stays bounded.
    chain_len: u32,
    sig: u64,
    features: Vec<f64>,
}

impl SnapInner {
    /// wasm addr → offset in this snap's packed image, or None when the
    /// address isn't covered by this snap's live regions.
    fn po(&self, a: usize) -> Option<usize> {
        let sp = self.sp as usize;
        let (cb, sb) = (self.cov_base as usize, self.sink_base as usize);
        if a < sp {
            return Some(a);
        }
        if a >= cb && a < sb {
            return Some(sp + (a - cb));
        }
        let base = sp + (sb - cb);
        let i = self
            .runs
            .partition_point(|r| r.0 as usize + r.1 as usize <= a);
        if i < self.runs.len() && self.runs[i].0 as usize <= a {
            let prefix: usize = self.runs[..i].iter().map(|r| r.1 as usize).sum();
            Some(base + prefix + (a - self.runs[i].0 as usize))
        } else {
            None
        }
    }
}

enum WVal {
    I(i64),
    F(f64),
    Arr(Vec<i64>),
    Inst { adt: u32, words: Vec<i64> },
    Opaque,
}

fn install_all(api: &mut lina::vm::api::Api<'_, '_>) {
    crate::runtime::install(api, crate::runtime::Runtime::Game);
    coverage::install(api);
}

impl WasmGame {
    /// Compile `plan`'s instrumented text to a resumable module and
    /// instantiate it: `cov::*` runs through the linear-memory sink,
    /// math natives inline in the emitter, everything else lands on the
    /// generic dispatcher.
    pub fn compile_cov(plan: &Plan) -> Result<Self, String> {
        let lib = lina::vm::Vm::new().install_library(|api| install_all(api));
        let mut id_name: HashMap<u32, String> = HashMap::new();
        let mut id_params: HashMap<u32, Vec<String>> = HashMap::new();
        let mut sink = lina_wasmgen::CovSink::new();
        let mut math = lina_wasmgen::MathNatives::new();
        for (id, e) in lib.natives() {
            let (name, params) = match e {
                ApiEntry::Function(f) => {
                    let n = if f.module.is_empty() {
                        f.name.clone()
                    } else {
                        format!("{}::{}", f.module.join("::"), f.name)
                    };
                    (n, f.param_names.clone())
                }
                ApiEntry::Method(m) => {
                    (format!("{}::{}", m.recv_ty, m.name), m.param_names.clone())
                }
                _ => continue,
            };
            let k = id.index() as u32;
            match name.as_str() {
                "cov::hit" => {
                    sink.insert(k, SinkKind::Point);
                }
                "cov::pass" => {
                    sink.insert(k, SinkKind::PointPass);
                }
                "cov::begin" => {
                    sink.insert(k, SinkKind::Begin);
                }
                "cov::lhs" | "cov::rhs" => {
                    sink.insert(k, SinkKind::Leaf);
                }
                "cov::cond" => {
                    sink.insert(k, SinkKind::Cond);
                }
                "cov::cmp" => {
                    sink.insert(k, SinkKind::Cmp);
                }
                "cov::dec" => {
                    sink.insert(k, SinkKind::Dec);
                }
                n => {
                    if let Some(op) = math_op(n) {
                        math.insert(k, op);
                    }
                }
            }
            id_name.insert(k, name);
            id_params.insert(k, params);
        }

        let (program, ir, _srcs) =
            lina::vm::Vm::compile_parts_ir(&[("main", plan.text.as_str())], |api| {
                install_all(api)
            })
            .map_err(|e| e.to_string())?;

        let opts = lina_wasmgen::Opts::default();
        let w = lina_wasmgen::wfull::emit_waffle_ir(
            &ir,
            &program.strs,
            &opts,
            Some(&sink),
            Some(&math),
            plan.points.len() as u32,
            plan.decisions.len() as u32,
        )
        .map_err(|e| format!("emit_waffle_ir: {e}"))?;
        if let Ok(p) = std::env::var("WG_DUMP") {
            std::fs::write(&p, &w.bytes).ok();
        }
        if !w.skipped.is_empty() {
            let names: Vec<String> = w
                .skipped
                .iter()
                .map(|s| format!("b{}({})", s.body, s.reason))
                .collect();
            eprintln!(
                "wasmgen: {} bodies skipped: {}",
                names.len(),
                names.join(", ")
            );
        }

        let mut layout = Layout {
            adt: HashMap::new(),
            fields: HashMap::new(),
        };
        for (aid, name) in program.struct_names.iter() {
            layout.adt.insert(name.clone(), aid.index() as u32);
            layout.fields.insert(
                aid.index() as u32,
                program.field_names.get(aid).cloned().unwrap_or_default(),
            );
        }

        let mut config = wasmtime::Config::new();
        config.consume_fuel(true);
        let engine = Engine::new(&config).map_err(|e| format!("engine: {e}"))?;
        let module = wasmtime::Module::new(&engine, &w.bytes[..])
            .map_err(|e| format!("wasm module: {e}"))?;
        let mut store = Store::new(
            &engine,
            Host {
                mem: None,
                hp: None,
                layout,
                strs: program.strs.clone(),
                input: Input::default(),
                evs: Vec::new(),
                handles: vec![Handle::Null],
                rows_cache: HashMap::new(),
                sets: BTreeSet::new(),
                prims: Vec::new(),
                primcap: 0,
                stubbed: BTreeSet::new(),
                trace: std::collections::VecDeque::new(),
                in_entry: false,
            },
        );

        let mut linker: Linker<Host> = Linker::new(&engine);
        for imp in module.imports() {
            match imp.ty() {
                wasmtime::ExternType::Func(ft) => {
                    let nm = imp.name();
                    let m = nm.strip_prefix('n').unwrap_or(nm);
                    let (id_s, rest) = m.split_once('_').unwrap_or((m, ""));
                    let id: u32 = id_s.parse().unwrap_or(u32::MAX);
                    let ret = rest
                        .rsplit('_')
                        .next()
                        .and_then(|s| s.chars().next())
                        .unwrap_or('v');
                    let name = id_name
                        .get(&id)
                        .cloned()
                        .unwrap_or_else(|| format!("n{id}"));
                    let pn = id_params.get(&id).cloned().unwrap_or_default();
                    linker
                        .func_new(imp.module(), nm, ft.clone(), make_native(id, name, ret, pn))
                        .map_err(|e| format!("link {nm}: {e}"))?;
                }
                wasmtime::ExternType::Global(gt) => {
                    let init = match gt.content() {
                        ValType::I64 => Val::I64(0),
                        ValType::F64 => Val::F64(0),
                        ValType::F32 => Val::F32(0),
                        _ => Val::I32(0),
                    };
                    let g = Global::new(
                        &mut store,
                        GlobalType::new(gt.content().clone(), gt.mutability()),
                        init,
                    )
                    .map_err(|e| format!("global {}: {e}", imp.name()))?;
                    linker
                        .define(&mut store, imp.module(), imp.name(), g)
                        .map_err(|e| format!("link {}: {e}", imp.name()))?;
                }
                _ => {}
            }
        }

        store.set_fuel(1 << 32).ok();
        let inst = linker
            .instantiate(&mut store, &module)
            .map_err(|e| format!("instantiate: {e}"))?;

        let mem = inst
            .get_memory(&mut store, "memory")
            .ok_or("missing memory export")?;
        let mut glob = |n: &str| -> Result<Global, String> {
            inst.get_global(&mut store, n)
                .ok_or_else(|| format!("missing global {n}"))
        };
        let g_sp = glob("__sp")?;
        let g_hp = glob("__hp")?;
        let g_covp = glob("__covp")?;
        let g_covbuf = glob("__covbuf")?;
        let g_ptmap = glob("__ptmap")?;
        let g_dcov = glob("__dcov")?;
        let stack_base = g_sp.get(&mut store).i32().unwrap_or(0) as u32;
        let heap_base = g_hp.get(&mut store).i32().unwrap_or(0) as u32;
        let sink_base = g_covbuf.get(&mut store).i32().unwrap_or(0) as u32;
        let cov_base = stack_base + (1 << 20);

        store.data_mut().mem = Some(mem);
        store.data_mut().hp = Some(g_hp);

        // Decision dist cells start at +Inf, zero-init would read as
        // "already 0", corrupting every leaf's min-merge.
        let dcov = g_dcov.get(&mut store).i32().unwrap_or(0) as usize;
        {
            let data = mem.data_mut(&mut store);
            for d in 0..plan.decisions.len() {
                let c = dcov + d * DCELL;
                for k in 0..8 {
                    data[c + 8 + k * 8..c + 16 + k * 8]
                        .copy_from_slice(&f64::INFINITY.to_le_bytes());
                    data[c + 72 + k * 8..c + 80 + k * 8]
                        .copy_from_slice(&f64::INFINITY.to_le_bytes());
                }
            }
        }

        fn body_of(
            program: &lina::vm::Program,
            inst: &wasmtime::Instance,
            store: &mut Store<Host>,
            name: &str,
        ) -> Option<Func> {
            let f = program.root.function(name)?;
            let en = format!("b{}", f.body.index());
            inst.get_func(store, &en)
        }
        let tick = body_of(&program, &inst, &mut store, "tick");
        let draw = body_of(&program, &inst, &mut store, "draw");
        let probes: Vec<(String, Func)> = if std::env::var("WGAME_PROBE").is_ok() {
            ["level", "solids", "coins"]
                .iter()
                .filter_map(|n| body_of(&program, &inst, &mut store, n).map(|f| (n.to_string(), f)))
                .collect()
        } else {
            Vec::new()
        };
        // Games without a root-level `fn init` (racer draws a static scene,
        // meridian inlines `init_w()` into `game_loop(..)`) get a synthesized
        // empty init returning a zero word, enough to host the module.
        let init = match body_of(&program, &inst, &mut store, "init") {
            Some(f) => f,
            None => {
                eprintln!("wgame: no `init` fn found — synthesizing an empty one");
                wasmtime::Func::wrap(&mut store, || 0i64)
            }
        };

        // Run the entry body once: top-level `let`s (heap constants like
        // `let CARDS = [tr(..), ..]`) are built there and mirrored into the
        // shared entry-local region other bodies read via GetEntry. Its
        // `game_loop(init(), tick, draw)` call bottoms out in a stubbed
        // native import, so this returns without driving any frames.
        if let Some(b0) = inst.get_func(&mut store, &format!("b{}", program.entry.index())) {
            let nret = b0.ty(&store).results().len();
            let mut bout = vec![Val::I64(0); nret];
            store.set_fuel(1 << 32).ok();
            store.data_mut().in_entry = true;
            let r = b0.call(&mut store, &[], &mut bout);
            store.data_mut().in_entry = false;
            r.map_err(|e| format!("entry body: {e}"))?;
        }

        let mut g = WasmGame {
            store,
            tick,
            draw,
            g_sp,
            g_hp,
            g_covp,
            g_covbuf,
            g_ptmap,
            g_dcov,
            cov_base,
            sink_base,
            heap_base,
            dec_conds: plan.decisions.iter().map(|d| d.conds.len()).collect(),
            npoints: plan.points.len(),
            w: 0,
            fin: false,
            steps: 0,
            field_names: program
                .field_names
                .iter()
                .map(|(a, f)| (a.index() as u32, f.clone()))
                .collect(),
            field_tys: program
                .field_tys
                .iter()
                .map(|(a, f)| (a.index() as u32, f.clone()))
                .collect(),
            nadts: program.struct_names.len() as u32,
            last_restored: None,
            img_cache: std::collections::VecDeque::new(),
            prof: HashMap::new(),
        };
        let mut out = [Val::I64(0)];
        for round in 0..2 {
            for (probe, f) in &probes {
                if round == 1 && probe != "level" {
                    continue;
                }
                g.store.set_fuel(1 << 32).ok();
                let r = f.call(&mut g.store, &[], &mut out);
                let rs = match &r {
                    Ok(()) => format!("ok out={:?}", out),
                    Err(e) => format!("ERR {e}"),
                };
                let tr: Vec<String> = g.store.data().trace.iter().cloned().collect();
                eprintln!("probe[{round}] {probe}: {rs} trace={tr:?}");
                g.store.data_mut().trace.clear();
            }
        }

        // `init` is a one-time setup (level CSV parse, world build), it
        // legitimately costs far more than a frame; every snapshot
        // restores its result, so give it a wide berth.
        g.store.set_fuel(1 << 32).ok();
        if let Err(e) = init.call(&mut g.store, &[], &mut out) {
            let tr: Vec<String> = g.store.data().trace.iter().cloned().collect();
            let stub: Vec<String> = g.store.data().stubbed.iter().cloned().collect();
            let sp = g.g_sp.get(&mut g.store);
            let hp = g.g_hp.get(&mut g.store);
            // nonzero pc_table entries = bodies with a live suspended frame
            let nb = program.chunks.len();
            let mem = inst.get_memory(&mut g.store, "memory").unwrap();
            let data = mem.data(&g.store);
            let pcs: Vec<String> = (0..nb)
                .filter_map(|b| {
                    let p = u32::from_le_bytes(data[b * 8..b * 8 + 4].try_into().unwrap());
                    (p != 0).then(|| format!("b{b}=pc{p}"))
                })
                .collect();
            return Err(format!(
                "init: {e}; trace={tr:?}; stubbed={stub:?}; sp={sp:?} hp={hp:?} live={pcs:?}"
            ));
        }
        g.w = match out[0] {
            Val::I64(x) => x,
            Val::I32(x) => x as i64,
            _ => 0,
        };
        if std::env::var("WGAME_PROBE").is_ok() {
            let paths: Vec<String> = ["w.px", "w.py", "w.score", "count:w.got", "w.won"]
                .iter()
                .map(|s| s.to_string())
                .collect();
            eprintln!("post-init sample: {:?}", g.sample(&paths));
            let sp = g.g_sp.get(&mut g.store).i32().unwrap_or(0);
            let hp = g.g_hp.get(&mut g.store).i32().unwrap_or(0);
            eprintln!(
                "mem: pages={} bytes={} sp={sp} hp={hp} heap_base={} cov_base={} sink_base={} img_len~{}",
                g.mem().size(&g.store),
                g.mem().data(&g.store).len(),
                g.heap_base,
                g.cov_base,
                g.sink_base,
                sp as usize + (g.sink_base - g.cov_base) as usize + (hp - g.heap_base as i32) as usize
            );
            let inp = Input::default();
            let t0 = std::time::Instant::now();
            let n = 200;
            for _ in 0..n {
                let _ = g.feed_and_frame(inp.clone(), Vec::new());
            }
            eprintln!(
                "bench: {n} frames in {:?} = {:?}/frame",
                t0.elapsed(),
                t0.elapsed() / n
            );
            for i in 0..3 {
                g.store.set_fuel(u64::MAX / 2).ok();
                match g.feed_and_frame(inp.clone(), Vec::new()) {
                    Ok(_) => {
                        let h = g.take_hits();
                        let left = g.store.get_fuel().unwrap_or(0);
                        eprintln!(
                            "frame{i}: w={} pts={} decs={} sets={:?} fuel_used={}",
                            g.w,
                            h.points.iter().map(|&x| x as u64).sum::<u64>(),
                            h.decs.len(),
                            h.sets,
                            u64::MAX / 2 - left
                        );
                    }
                    Err(e) => {
                        eprintln!("frame{i}: ERR {e}");
                        break;
                    }
                }
            }
        }
        Ok(g)
    }

    fn ri64(&self, at: usize) -> i64 {
        i64::from_le_bytes(self.mem().data(&self.store)[at..at + 8].try_into().unwrap())
    }
    fn ri32(&self, at: usize) -> i32 {
        i32::from_le_bytes(self.mem().data(&self.store)[at..at + 4].try_into().unwrap())
    }
    fn mem(&self) -> Memory {
        self.store.data().mem.unwrap()
    }

    /// A heap word's structural reading, the wasm `Inspect` twin.
    /// Untyped: a word in `[heap_base, __hp)` dispatches on its tag word,
    /// instance/array read structure, str decodes to its interned id
    /// (content-stable across allocation orders, like the old strid ABI),
    /// dict/closure/raw are opaque. Anything else classifies by value.
    /// Reads through a known field go through `heap_val_t`, which
    /// consults `field_tys` first, the declared type decides before the
    /// value heuristic ever sees the word.
    fn heap_val(&mut self, w: i64) -> WVal {
        let p = w as usize;
        let heap = self.heap_base as usize;
        let hp = self.g_hp.get(&mut self.store).i32().unwrap_or(0) as usize;
        let mlen = self.mem().data(&self.store).len();
        if w > 0 && p >= heap && p < hp && p % 8 == 0 && p + 16 <= mlen {
            match self.ri32(p) as u32 {
                TAG_INSTANCE => {
                    let adt = self.ri32(p + 4) as u32;
                    if adt >= self.nadts {
                        return WVal::Opaque;
                    }
                    let n = self.field_names.get(&adt).map(|f| f.len()).unwrap_or(0);
                    let words: Vec<i64> = (0..n).map(|i| self.ri64(p + 8 + i * 8)).collect();
                    return WVal::Inst { adt, words };
                }
                TAG_ARRAY => {
                    let data = self.ri32(p + 4) as usize;
                    let len = self.ri32(p + 8);
                    let cap = self.ri32(p + 12);
                    if len >= 0 && cap >= len && cap < (1 << 24) && data >= heap && data < mlen {
                        let elems: Vec<i64> = (0..len.min(4096))
                            .map(|i| self.ri64(data + i as usize * 8))
                            .collect();
                        return WVal::Arr(elems);
                    }
                    return WVal::Opaque;
                }
                TAG_STR => {
                    if let Some(s) = heap_str(self.mem().data(&self.store), w) {
                        return WVal::I(self.store.data_mut().strs.intern(&s).index() as i64);
                    }
                    return WVal::Opaque;
                }
                _ => return WVal::Opaque,
            }
        }
        let f = f64::from_bits(w as u64);
        if f.is_finite() && f.abs() >= 1e-300 {
            WVal::F(f)
        } else {
            WVal::I(w)
        }
    }

    /// Typed read, the declared member/element type pins the word's
    /// class: a `float` field is f64 bits even when they alias a heap
    /// address, `str` decodes its tagged object to a stable interned id
    /// (statics included, they sit below `heap_base`), `T?` unwraps to
    /// `T`. Heap and unknown types fall back to the structural parse,
    /// which is exact for real pointers anyway.
    fn heap_val_t(&mut self, w: i64, ty: Option<&Ty>) -> WVal {
        match ty {
            Some(Ty::Float) => return WVal::F(f64::from_bits(w as u64)),
            Some(Ty::Int) | Some(Ty::Bool) => return WVal::I(w),
            Some(Ty::Str) => {
                return match heap_str(self.mem().data(&self.store), w) {
                    Some(s) => WVal::I(self.store.data_mut().strs.intern(&s).index() as i64),
                    None => WVal::I(w),
                };
            }
            Some(Ty::Option(t)) => return self.heap_val_t(w, Some(t)),
            _ => {}
        }
        self.heap_val(w)
    }

    /// Element type of a declared collection. `Array`/`Dict` payload,
    /// so `*`/index walks keep typing what they step into.
    fn elem_ty(ty: Option<&Ty>) -> Option<Ty> {
        match ty {
            Some(Ty::Array(e, _)) | Some(Ty::Dict(_, e)) => Some((**e).clone()),
            Some(Ty::Option(t)) => Self::elem_ty(Some(t)),
            _ => None,
        }
    }

    /// Field/element read carrying the result's declared type, so
    /// `w.lv[3].x`-style chains stay typed through arrays.
    fn inspect_field(
        &mut self,
        v: &WVal,
        vty: Option<&Ty>,
        seg: &str,
    ) -> Option<(WVal, Option<Ty>)> {
        match v {
            WVal::Inst { adt, words } => {
                let i = {
                    let fields = self.field_names.get(adt)?;
                    fields.iter().position(|f| f == seg)?
                };
                let fty = self.field_tys.get(adt).and_then(|t| t.get(i)).cloned();
                let w = words[i];
                Some((self.heap_val_t(w, fty.as_ref()), fty))
            }
            WVal::Arr(xs) => {
                let ety = Self::elem_ty(vty);
                let &w = xs.get(seg.parse::<usize>().ok()?)?;
                Some((self.heap_val_t(w, ety.as_ref()), ety))
            }
            _ => None,
        }
    }

    fn inspect_at(&mut self, v: &WVal, segs: &[&str]) -> Option<WVal> {
        let mut cur: Option<(WVal, Option<Ty>)> = None;
        for (i, seg) in segs.iter().enumerate() {
            cur = Some(match i {
                0 => self.inspect_field(v, None, seg)?,
                _ => {
                    let (cv, cty) = cur?;
                    self.inspect_field(&cv, cty.as_ref(), seg)?
                }
            });
        }
        cur.map(|(v, _)| v)
    }

    fn sample_walk(
        &mut self,
        v: &WVal,
        vty: Option<&Ty>,
        segs: &[&str],
        out: &mut Vec<Option<f64>>,
    ) {
        if segs.is_empty() {
            out.push(match v {
                WVal::I(i) => Some(*i as f64),
                WVal::F(f) => Some(*f),
                _ => None,
            });
            return;
        }
        let (seg, rest) = (segs[0], &segs[1..]);
        if seg == "*" {
            match v {
                WVal::Arr(xs) => {
                    let ety = Self::elem_ty(vty);
                    for &w in xs {
                        let x = self.heap_val_t(w, ety.as_ref());
                        self.sample_walk(&x, ety.as_ref(), rest, out);
                    }
                }
                _ => self.sample_walk(v, vty, rest, out),
            }
            return;
        }
        if let Some((name, lit)) = seg.split_once('=') {
            if let (WVal::Arr(xs), Ok(want)) = (v, lit.parse::<f64>()) {
                let ety = Self::elem_ty(vty);
                for &w in xs {
                    let x = self.heap_val_t(w, ety.as_ref());
                    let ok = self
                        .inspect_field(&x, ety.as_ref(), name)
                        .map(|(v, _)| match v {
                            WVal::I(i) => i as f64,
                            WVal::F(f) => f,
                            _ => f64::NAN,
                        })
                        .map_or(false, |a| a == want);
                    if ok {
                        self.sample_walk(&x, ety.as_ref(), rest, out);
                    }
                }
            }
            return;
        }
        if let Some((next, nty)) = self.inspect_field(v, vty, seg) {
            self.sample_walk(&next, nty.as_ref(), rest, out);
        }
    }
}

impl WasmGame {
    /// Drain the sink's point bitmap, decision cells and `dec` records
    /// into a `Hits`, the `take_hits` equivalent. The in-memory sink
    /// never builds edges (ptmap marks presence, not order), matching
    /// the JS host.
    pub fn take_hits(&mut self) -> Hits {
        let _t = std::time::Instant::now();
        let mut h = Hits::default();
        let pt = self.g_ptmap.get(&mut self.store).i32().unwrap_or(0) as usize;
        let dc = self.g_dcov.get(&mut self.store).i32().unwrap_or(0) as usize;
        let nrec = self.g_covp.get(&mut self.store).i32().unwrap_or(0) as usize;
        let covbuf = self.g_covbuf.get(&mut self.store).i32().unwrap_or(0) as usize;
        {
            let data = self.mem().data_mut(&mut self.store);
            for i in 0..self.npoints {
                if data[pt + i] != 0 {
                    if h.points.len() <= i {
                        h.points.resize(i + 1, 0);
                    }
                    h.points[i] += 1;
                }
            }
            data[pt..pt + self.npoints].fill(0);
            for d in 0..self.dec_conds.len() {
                let c = dc + d * DCELL;
                for k in 0..8 {
                    let t =
                        f64::from_le_bytes(data[c + 8 + k * 8..c + 16 + k * 8].try_into().unwrap());
                    let f = f64::from_le_bytes(
                        data[c + 72 + k * 8..c + 80 + k * 8].try_into().unwrap(),
                    );
                    if t.is_finite() || f.is_finite() {
                        coverage::near(&mut h.dist, (d, k), t, f);
                        data[c + 8 + k * 8..c + 16 + k * 8]
                            .copy_from_slice(&f64::INFINITY.to_le_bytes());
                        data[c + 72 + k * 8..c + 80 + k * 8]
                            .copy_from_slice(&f64::INFINITY.to_le_bytes());
                    }
                }
            }
            for i in 0..nrec {
                let p = covbuf + i * 16;
                let d = u32::from_le_bytes(data[p..p + 4].try_into().unwrap()) as usize;
                let v = u32::from_le_bytes(data[p + 4..p + 8].try_into().unwrap()) != 0;
                let lb = u64::from_le_bytes(data[p + 8..p + 16].try_into().unwrap());
                let ncond = self.dec_conds.get(d).copied().unwrap_or(0).min(32);
                let mut maxk = -1i64;
                for k in 0..ncond {
                    if (lb >> (k * 2)) & 3 != 0 {
                        maxk = k as i64;
                    }
                }
                let mut leaves = Vec::new();
                for k in 0..=maxk {
                    leaves.push(match (lb >> (k as u64 * 2)) & 3 {
                        1 => 1i8,
                        2 => 0,
                        _ => -1,
                    });
                }
                if h.decs.len() <= d {
                    h.decs.resize(d + 1, DecHits::default());
                }
                if v {
                    h.decs[d].t += 1;
                } else {
                    h.decs[d].f += 1;
                }
                h.decs[d].rows.insert((leaves, v));
            }
        }
        self.g_covp.set(&mut self.store, Val::I32(0)).ok();
        h.sets = std::mem::take(&mut self.store.data_mut().sets);
        *self.prof.entry("take_hits").or_insert(0) += _t.elapsed().as_nanos() as u64;
        h
    }

    /// One `tick` + `draw` frame, `feed_and_frame` for the wasm lane.
    /// Draw allocations rewind so snapshots stay small.
    pub fn feed_and_frame(
        &mut self,
        input: Input,
        events: Vec<Ev>,
    ) -> Result<Vec<DrawPrim>, String> {
        if self.fin {
            return self.feed_and_frame_inner(input, events);
        }
        let started = std::time::Instant::now();
        let out = self.feed_and_frame_inner(input, events);
        crate::metrics::count("game.frames", 1);
        crate::metrics::time_ms("game.frame", started.elapsed().as_secs_f64() * 1000.0);
        out
    }

    fn feed_and_frame_inner(
        &mut self,
        input: Input,
        events: Vec<Ev>,
    ) -> Result<Vec<DrawPrim>, String> {
        if self.fin {
            return Ok(Vec::new());
        }
        // A feed without a `players` array is single-player: player 0
        // mirrors the top-level fields so `players[0]` always exists.
        let mut input = input;
        if input.players.is_empty() {
            input.players = vec![PlayerIn::of(&input)];
        }
        self.store.data_mut().input = input;
        self.store.data_mut().evs = events;
        let (inp, evs) = (self.build_input_val(), self.build_evs_val());
        let tick = match self.tick {
            Some(t) => t,
            None => return Err("no tick body emitted".into()),
        };
        let f0 = frame_fuel();
        self.store.set_fuel(f0).ok();
        let mut out = [Val::I64(0)];
        let t_tick = std::time::Instant::now();
        let r = tick.call(
            &mut self.store,
            &[Val::I64(self.w), Val::I64(inp), Val::I64(evs)],
            &mut out,
        );
        *self.prof.entry("tick").or_insert(0) += t_tick.elapsed().as_nanos() as u64;
        if std::env::var("WGAME_PROBE").is_ok() {
            let left = self.store.get_fuel().unwrap_or(0);
            let tr: Vec<String> = self.store.data().trace.iter().cloned().collect();
            eprintln!(
                "tick: {r:?} fuel_used={} trace_tail={:?}",
                f0 - left,
                &tr[tr.len().saturating_sub(8)..]
            );
        }
        match r {
            Ok(()) => {
                self.w = match out[0] {
                    Val::I64(x) => x,
                    Val::I32(x) => x as i64,
                    _ => self.w,
                };
            }
            Err(e) => {
                self.fin = true;
                return Err(format!("tick: {e}"));
            }
        }
        if let Some(d) = self.draw {
            let hp0 = self.g_hp.get(&mut self.store).i32().unwrap_or(0);
            self.store.set_fuel(frame_fuel()).ok();
            let nret = d.ty(&self.store).results().len();
            let mut dout = [Val::I64(0)];
            if d.call(&mut self.store, &[Val::I64(self.w)], &mut dout[..nret])
                .is_err()
            {
                self.fin = true;
            }
            self.g_hp.set(&mut self.store, Val::I32(hp0)).ok();
        }
        self.steps += 1;
        Ok(std::mem::take(&mut self.store.data_mut().prims))
    }

    /// Host-side builders for the top-level path, same writes as the
    /// Caller-based versions, straight through the store.
    fn alloc_v(&mut self, n: usize) -> i64 {
        let cur = self.g_hp.get(&mut self.store).i32().unwrap_or(0) as usize;
        let need = cur + n;
        if need > self.mem().size(&self.store) as usize * 65536 {
            let m = self.mem();
            m.grow(&mut self.store, (need / 65536 + 1) as u64).ok();
        }
        let next = (cur + n + 7) & !7;
        self.g_hp.set(&mut self.store, Val::I32(next as i32)).ok();
        cur as i64
    }
    fn dw64(&mut self, at: i64, v: i64) {
        self.mem().data_mut(&mut self.store)[at as usize..at as usize + 8]
            .copy_from_slice(&v.to_le_bytes());
    }
    fn dw32(&mut self, at: i64, v: u32) {
        self.mem().data_mut(&mut self.store)[at as usize..at as usize + 4]
            .copy_from_slice(&v.to_le_bytes());
    }
    fn write_array_v(&mut self, words: &[i64]) -> i64 {
        let data = self.alloc_v(words.len() * 8);
        for (i, w) in words.iter().enumerate() {
            self.dw64(data + i as i64 * 8, *w);
        }
        let h = self.alloc_v(16);
        self.dw32(h, TAG_ARRAY);
        self.dw32(h + 4, data as u32);
        self.dw32(h + 8, words.len() as u32);
        self.dw32(h + 12, words.len() as u32);
        h
    }
    fn write_inst_v(&mut self, adt: u32, words: &[i64]) -> i64 {
        let p = self.alloc_v(8 + words.len() * 8);
        self.dw32(p, TAG_INSTANCE);
        self.dw32(p + 4, adt);
        for (i, w) in words.iter().enumerate() {
            self.dw64(p + 8 + i as i64 * 8, *w);
        }
        p
    }
    fn write_str_v(&mut self, s: &str) -> i64 {
        let data = self.alloc_v(s.len());
        if !s.is_empty() {
            self.mem().data_mut(&mut self.store)[data as usize..data as usize + s.len()]
                .copy_from_slice(s.as_bytes());
        }
        let h = self.alloc_v(16);
        self.dw32(h, TAG_STR);
        self.dw32(h + 4, data as u32);
        self.dw32(h + 8, s.len() as u32);
        self.dw32(h + 12, s.len() as u32);
        h
    }
    fn inst_named_v(&mut self, adt: u32, vals: &[(String, i64)]) -> i64 {
        let fields = self
            .store
            .data()
            .layout
            .fields
            .get(&adt)
            .cloned()
            .unwrap_or_default();
        let empty = self.write_array_v(&[]);
        let words: Vec<i64> = fields
            .iter()
            .map(|f| {
                vals.iter()
                    .find(|(n, _)| n == f)
                    .map(|(_, w)| *w)
                    .unwrap_or(if f.ends_with('s') || f == "held" {
                        empty
                    } else {
                        0
                    })
            })
            .collect();
        self.write_inst_v(adt, &words)
    }
    /// `write_key` for the `W` lane: the variant adt plus `Named`'s raw
    /// name in field "0".
    fn write_key_v(&mut self, key: &Key) -> i64 {
        let vname = key.variant_name();
        let adt = ["Key::", "", "game::Key::", "game::"]
            .iter()
            .find_map(|p| self.store.data().layout.adt.get(&format!("{p}{vname}")))
            .copied()
            .unwrap_or(0);
        match key {
            Key::Named(name) => {
                let n = self.write_str_v(name);
                self.inst_named_v(adt, &[("0".into(), n)])
            }
            _ => self.write_inst_v(adt, &[]),
        }
    }
    fn build_input_val(&mut self) -> i64 {
        let inp = self.store.data().input.clone();
        let held: Vec<i64> = inp.held.iter().map(|k| self.write_key_v(k)).collect();
        let held_arr = self.write_array_v(&held);
        let host = self
            .store
            .data()
            .layout
            .adt
            .get("HostState")
            .copied()
            .map(|a| {
                let e = self.write_str_v("");
                self.inst_named_v(a, &[("page".into(), e), ("mode".into(), e)])
            })
            .unwrap_or(0);
        let adt = self
            .store
            .data()
            .layout
            .adt
            .get("Input")
            .copied()
            .unwrap_or(0);
        // `players[0]` mirrors the top-level device fields, the local
        // player is the only one this host drives.
        let players = match self.store.data().layout.adt.get("PlayerIn").copied() {
            Some(a) => {
                let p = self.inst_named_v(
                    a,
                    &[
                        ("held".into(), held_arr),
                        ("mouse_x".into(), inp.mouse_x.to_bits() as i64),
                        ("mouse_y".into(), inp.mouse_y.to_bits() as i64),
                        ("mouse_down".into(), inp.mouse_down as i64),
                        ("local".into(), 1),
                    ],
                );
                self.write_array_v(&[p])
            }
            None => self.write_array_v(&[]),
        };
        self.inst_named_v(
            adt,
            &[
                ("held".into(), held_arr),
                ("mouse_x".into(), inp.mouse_x.to_bits() as i64),
                ("mouse_y".into(), inp.mouse_y.to_bits() as i64),
                ("mouse_down".into(), inp.mouse_down as i64),
                ("dt".into(), inp.dt.to_bits() as i64),
                ("host".into(), host),
                ("players".into(), players),
            ],
        )
    }
    fn build_evs_val(&mut self) -> i64 {
        let evs = self.store.data().evs.clone();
        let mut words = Vec::with_capacity(evs.len());
        for e in evs {
            let (name, vals): (&str, Vec<(String, i64)>) = match e {
                Ev::KeyDown { key, player } => (
                    "KeyDown",
                    vec![
                        ("key".into(), self.write_key_v(&key)),
                        ("player".into(), player),
                    ],
                ),
                Ev::KeyUp { key, player } => (
                    "KeyUp",
                    vec![
                        ("key".into(), self.write_key_v(&key)),
                        ("player".into(), player),
                    ],
                ),
                Ev::MouseMove { x, y, player } => (
                    "MouseMove",
                    vec![
                        ("x".into(), x.to_bits() as i64),
                        ("y".into(), y.to_bits() as i64),
                        ("player".into(), player),
                    ],
                ),
                Ev::MouseDown {
                    x,
                    y,
                    button,
                    player,
                } => (
                    "MouseDown",
                    vec![
                        ("x".into(), x.to_bits() as i64),
                        ("y".into(), y.to_bits() as i64),
                        ("button".into(), self.write_str_v(&button)),
                        ("player".into(), player),
                    ],
                ),
                Ev::MouseUp {
                    x,
                    y,
                    button,
                    player,
                } => (
                    "MouseUp",
                    vec![
                        ("x".into(), x.to_bits() as i64),
                        ("y".into(), y.to_bits() as i64),
                        ("button".into(), self.write_str_v(&button)),
                        ("player".into(), player),
                    ],
                ),
                Ev::Wheel {
                    x,
                    y,
                    dx,
                    dy,
                    player,
                } => (
                    "Wheel",
                    vec![
                        ("x".into(), x.to_bits() as i64),
                        ("y".into(), y.to_bits() as i64),
                        ("dx".into(), dx.to_bits() as i64),
                        ("dy".into(), dy.to_bits() as i64),
                        ("player".into(), player),
                    ],
                ),
                Ev::JsNote {
                    card,
                    name,
                    text,
                    player,
                } => (
                    "JsNote",
                    vec![
                        ("card".into(), self.write_str_v(&card)),
                        ("name".into(), self.write_str_v(&name)),
                        ("text".into(), self.write_str_v(&text)),
                        ("player".into(), player),
                    ],
                ),
                Ev::Midi {
                    port,
                    bytes,
                    at,
                    player,
                } => {
                    let bytes = self.write_array_v(&bytes);
                    (
                        "Midi",
                        vec![
                            ("port".into(), self.write_str_v(&port)),
                            ("bytes".into(), bytes),
                            ("at".into(), at.to_bits() as i64),
                            ("player".into(), player),
                        ],
                    )
                }
            };
            let adt = ["Ev::", "", "game::Ev::", "game::"]
                .iter()
                .find_map(|p| self.store.data().layout.adt.get(&format!("{p}{name}")))
                .copied()
                .unwrap_or(0);
            words.push(self.inst_named_v(adt, &vals));
        }
        self.write_array_v(&words)
    }

    /// Snapshot = the three live ranges + globals + world word +
    /// precomputed semantic signature/features (they're only ever read
    /// off a snapshot, computing them once at capture keeps `Snap`
    /// value-typed).
    pub fn snapshot(&mut self) -> Result<WSnap, String> {
        let _t = std::time::Instant::now();
        let r = self.snapshot_inner();
        *self.prof.entry("snapshot").or_insert(0) += _t.elapsed().as_nanos() as u64;
        r
    }
    fn snapshot_inner(&mut self) -> Result<WSnap, String> {
        let sp = self.g_sp.get(&mut self.store).i32().unwrap_or(0) as usize;
        let hp = self.g_hp.get(&mut self.store).i32().unwrap_or(0) as usize;
        let cb = self.cov_base as usize;
        let sb = self.sink_base as usize;
        let he = self.heap_base as usize;
        let s2 = sb - cb;
        let sig = self.sig_of(self.w, self.fin);
        let features = self.features_of(self.w);
        let runs = self.live_runs(sp, he, hp);
        let img_len = sp + s2 + runs.iter().map(|r| r.1 as usize).sum::<usize>();
        *self.prof.entry("imglen_total").or_insert(0) += img_len as u64;
        *self.prof.entry("snaps").or_insert(0) += 1;
        let (depth, chain_len) = self
            .last_restored
            .as_ref()
            .map(|(p, _)| (p.inner.depth + 1, p.inner.chain_len + 1))
            .unwrap_or((0, 0));
        // Full-image anchors: no base yet, chain too deep, or a delta
        // bigger than half the image (driver.mjs `storeSnap`).
        const MAX_CHAIN: u32 = 24;
        let mut base = None;
        let mut img = None;
        let (mut d_off, mut d_len, mut d_bytes) = (Vec::new(), Vec::new(), Vec::new());
        let delta_ok = if let Some((p, pimg)) = &self.last_restored {
            chain_len <= MAX_CHAIN && {
                self.diff_vs(
                    &p.inner,
                    pimg,
                    sp,
                    &runs,
                    &mut d_off,
                    &mut d_len,
                    &mut d_bytes,
                );
                d_bytes.len() <= img_len / 2
            }
        } else {
            false
        };
        if delta_ok {
            base = Some(self.last_restored.as_ref().unwrap().0.clone());
        } else {
            let data = self.mem().data(&self.store);
            let mut i = Vec::with_capacity(img_len);
            i.extend_from_slice(&data[..sp]);
            i.extend_from_slice(&data[cb..sb]);
            for &(ra, rl) in &runs {
                i.extend_from_slice(&data[ra as usize..(ra + rl) as usize]);
            }
            img = Some(std::rc::Rc::new(i));
        }
        Ok(WSnap {
            inner: std::rc::Rc::new(SnapInner {
                base,
                img,
                d_off,
                d_len,
                d_bytes,
                img_len: img_len as u32,
                sp: sp as u32,
                hp: hp as u32,
                runs,
                w: self.w,
                fin: self.fin,
                cov_base: self.cov_base,
                sink_base: self.sink_base,
                depth,
                chain_len: if delta_ok { chain_len } else { 0 },
                sig,
                features,
            }),
        })
    }

    /// Conservative live-heap mark: objects reachable from `w` plus any
    /// stack/entry-local word that looks like a heap pointer. A word is a
    /// pointer iff it's an 8-aligned heap address whose target leads with
    /// a known tag. `TAG_INSTANCE`/`TAG_ARRAY`/`TAG_STR`/`TAG_DICT`/
    /// `TAG_CLOSURE` objects size exactly; anything else retains 8 bytes
    /// verbatim. Over-retention is safe, marked bytes restore verbatim
    /// at the same address and nothing is rewritten; a scalar that
    /// happens to look like a pointer just retains some garbage.
    ///
    /// Instance fields seed through `field_tys`: only a field whose
    /// declared type can hold a heap pointer is followed (`field_may_
    /// point`), which keeps pointer-shaped float bits from dragging in
    /// dead runs. Stack words and array elements stay value-parsed,
    /// their types aren't declared anywhere to read.
    fn live_runs(&self, sp: usize, he: usize, hp: usize) -> Vec<(u32, u32)> {
        fn seed(wl: &mut Vec<usize>, w: i64, he: usize, hp: usize) {
            let a = w as usize;
            if w > 0 && a >= he && a + 8 <= hp && a % 8 == 0 {
                wl.push(a);
            }
        }
        let data = self.mem().data(&self.store);
        // Object extents discovered while walking, sorted + merged at
        // the end (live set is small even when hp is large).
        let mut ranges: Vec<(usize, usize)> = Vec::new();
        let mut seen: std::collections::HashSet<usize> = std::collections::HashSet::new();
        let mut wl: Vec<usize> = Vec::new();
        seed(&mut wl, self.w, he, hp);
        for i in (0..sp.min(data.len() & !7)).step_by(8) {
            seed(
                &mut wl,
                i64::from_ne_bytes(data[i..i + 8].try_into().unwrap()),
                he,
                hp,
            );
        }
        let rd32 = |a: usize| u32::from_ne_bytes(data[a..a + 4].try_into().unwrap()) as usize;
        let rd64 = |a: usize| i64::from_ne_bytes(data[a..a + 8].try_into().unwrap());
        while let Some(a) = wl.pop() {
            if !seen.insert(a) {
                continue;
            }
            match rd32(a) as u32 {
                TAG_INSTANCE => {
                    // [tag][adt u32][fields @+8]
                    let adt = rd32(a + 4) as u32;
                    if adt >= self.nadts {
                        ranges.push((a, a + 8));
                        continue;
                    }
                    let nf = self.field_names.get(&adt).map(|f| f.len()).unwrap_or(0);
                    let end = (a + 8 + nf * 8).min(hp);
                    ranges.push((a, end));
                    // the declared type table pins which fields can hold
                    // heap pointers, a `float` word can still *look*
                    // like an address, but following it only retains garbage
                    let tys = self.field_tys.get(&adt);
                    let mut q = a + 8;
                    let mut fi = 0;
                    while q + 8 <= end {
                        if tys.and_then(|t| t.get(fi)).map_or(true, field_may_point) {
                            seed(&mut wl, rd64(q), he, hp);
                        }
                        fi += 1;
                        q += 8;
                    }
                }
                TAG_ARRAY => {
                    // [tag][data i32][len i32][cap i32] + len × 8B words
                    let dp = rd32(a + 4);
                    let (len, cap) = (rd32(a + 8), rd32(a + 12));
                    if dp >= he && dp % 8 == 0 && len <= cap && dp + cap * 8 <= hp {
                        ranges.push((a, a + 16));
                        let dend = (dp + len * 8).min(hp);
                        ranges.push((dp, dend));
                        let mut q = dp;
                        while q + 8 <= dend {
                            seed(&mut wl, rd64(q), he, hp);
                            q += 8;
                        }
                    } else {
                        ranges.push((a, a + 8)); // header-shaped, retain verbatim
                    }
                }
                TAG_STR => {
                    // [tag][data i32][len i32][cap i32] + len BYTES (no seeds)
                    let dp = rd32(a + 4);
                    let len = rd32(a + 8);
                    ranges.push((a, a + 16));
                    if dp >= he && dp + len <= hp {
                        ranges.push((dp, dp + len));
                    }
                }
                TAG_DICT => {
                    // [tag][size][bcap][buckets][ecap][order]. 24B header;
                    // buckets is a [TAG_RAW][pad][slots…] region of
                    // bcap × 24B [key i64][val i64][state][pad] slots;
                    // order is a raw ecap × 8B key-word array.
                    let (size, bcap) = (rd32(a + 4), rd32(a + 8));
                    let (bk, ecap, ord) = (rd32(a + 12), rd32(a + 16), rd32(a + 20));
                    ranges.push((a, a + 24));
                    if ord >= he && ord + ecap * 8 <= hp {
                        ranges.push((ord, ord + ecap * 8));
                        for i in 0..size.min(ecap) {
                            seed(&mut wl, rd64(ord + i * 8), he, hp);
                        }
                    }
                    if bk >= he && bk + 8 + bcap * 24 <= hp {
                        let bend = bk + 8 + bcap * 24;
                        ranges.push((bk, bend));
                        for i in 0..bcap.min(4096) {
                            let s = bk + 8 + i * 24;
                            if rd32(s + 16) == 1 {
                                seed(&mut wl, rd64(s), he, hp);
                                seed(&mut wl, rd64(s + 8), he, hp);
                            }
                        }
                    }
                }
                TAG_CLOSURE => {
                    // [tag][table idx][ncaps i64][caps @+16]
                    let nc = rd64(a + 8).max(0) as usize;
                    let end = (a + 16 + nc * 8).min(hp);
                    ranges.push((a, end));
                    let mut q = a + 16;
                    while q + 8 <= end {
                        seed(&mut wl, rd64(q), he, hp);
                        q += 8;
                    }
                }
                _ => ranges.push((a, a + 8)),
            }
        }
        // sort + merge overlapping or ≤64B-adjacent ranges
        ranges.sort_unstable();
        let mut runs: Vec<(u32, u32)> = Vec::new();
        for (a, b) in ranges {
            if let Some(l) = runs.last_mut() {
                let lend = l.0 as usize + l.1 as usize;
                if a <= lend + 64 {
                    l.1 = (b.max(lend) - l.0 as usize) as u32;
                    continue;
                }
            }
            runs.push((a as u32, (b - a) as u32));
        }
        runs
    }

    /// Diff live memory against a base snap's packed image, emitting
    /// byte-runs keyed by wasm address, `mkDelta` in driver.mjs.
    /// Equal subtrees prune via slice memcmp; differing 128B leaves
    /// emit runs, merged across ≤32B gaps within a single live piece
    /// (never spanning pieces, a run's addr picks its packed offset).
    fn diff_vs(
        &self,
        p: &SnapInner,
        pimg: &[u8],
        c_sp: usize,
        c_runs: &[(u32, u32)],
        offs: &mut Vec<u32>,
        lens: &mut Vec<u32>,
        bytes: &mut Vec<u8>,
    ) {
        fn rec(a: usize, c: &[u8], pb: &[u8], runs: &mut Vec<(u32, u32)>) {
            if c == pb {
                return;
            }
            if c.len() <= 128 {
                runs.push((a as u32, c.len() as u32));
                return;
            }
            let m = c.len() / 2;
            rec(a, &c[..m], &pb[..m], runs);
            rec(a + m, &c[m..], &pb[m..], runs);
        }
        let cb = self.cov_base as usize;
        let sb = self.sink_base as usize;
        let data = self.mem().data(&self.store);
        let p_runs = &p.runs;
        let p_sp = p.sp as usize;
        let p_heap_off = p_sp + (p.sink_base - p.cov_base) as usize;
        let mut runs: Vec<(u32, u32)> = Vec::new();
        let mut pi = 0usize; // parent heap-run cursor (monotonic)
                             // Walk child range [a0,a1); covered subsegments diff against
                             // parent bytes, uncovered emit whole. `in_heap` selects the
                             // parent's coverage model for the piece.
        let mut seg = |a0: usize, a1: usize, in_heap: bool, runs: &mut Vec<(u32, u32)>| {
            let mut x = a0;
            while x < a1 {
                // parent coverage at x → packed offset or None
                let (po, cov_end) = if !in_heap {
                    if x < p_sp {
                        (x, p_sp.min(a1))
                    } else if x >= cb && x < sb {
                        let po = p_sp + (x - cb);
                        let e = (p.sink_base as usize - p.cov_base as usize + cb).min(a1);
                        (po, e)
                    } else {
                        (usize::MAX, a1) // uncovered
                    }
                } else {
                    while pi < p_runs.len() && p_runs[pi].0 as usize + p_runs[pi].1 as usize <= x {
                        pi += 1;
                    }
                    if pi < p_runs.len() && p_runs[pi].0 as usize <= x {
                        let prefix: usize = p_runs[..pi].iter().map(|r| r.1 as usize).sum();
                        let rend = p_runs[pi].0 as usize + p_runs[pi].1 as usize;
                        (
                            p_heap_off + prefix + (x - p_runs[pi].0 as usize),
                            rend.min(a1),
                        )
                    } else {
                        (usize::MAX, a1) // uncovered
                    }
                };
                if po != usize::MAX && po < pimg.len() {
                    let e = cov_end;
                    let clen = (e - x).min(pimg.len() - po);
                    rec(x, &data[x..x + clen], &pimg[po..po + clen], runs);
                    if e - x > clen {
                        runs.push(((x + clen) as u32, (e - x - clen) as u32));
                    }
                    x = e;
                } else {
                    // uncovered: until next parent run start, or a1
                    let e = if in_heap && pi < p_runs.len() {
                        (p_runs[pi].0 as usize).max(x + 1).min(a1)
                    } else {
                        a1
                    };
                    runs.push((x as u32, (e - x) as u32));
                    x = e;
                }
            }
        };
        macro_rules! flush {
            () => {{
                let mut pend: Option<(u32, u32)> = None;
                for &(off, len) in runs.iter() {
                    let end = off + len;
                    match pend {
                        Some((o, e)) if off <= e + 32 => pend = Some((o, end)),
                        _ => {
                            if let Some((o, e)) = pend {
                                offs.push(o);
                                lens.push(e - o);
                                bytes.extend_from_slice(&data[o as usize..e as usize]);
                            }
                            pend = Some((off, end));
                        }
                    }
                }
                if let Some((o, e)) = pend {
                    offs.push(o);
                    lens.push(e - o);
                    bytes.extend_from_slice(&data[o as usize..e as usize]);
                }
                runs.clear();
            }};
        }
        if c_sp > 0 {
            seg(0, c_sp, false, &mut runs);
            flush!();
        }
        seg(cb, sb, false, &mut runs);
        flush!();
        for &(ra, rl) in c_runs {
            seg(ra as usize, (ra + rl) as usize, true, &mut runs);
            flush!();
        }
    }

    /// Semantic signature, mirrors `GameSnap::sig`: live field words
    /// of `w` + scalar array elements, not the image bytes (heap
    /// addresses differ across paths to the same state).
    fn sig_of(&mut self, w: i64, fin: bool) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        if let WVal::Inst { adt, words } = self.heap_val(w) {
            for (i, &fw) in words.iter().enumerate() {
                fw.hash(&mut h);
                let fty = self.field_tys.get(&adt).and_then(|t| t.get(i)).cloned();
                if let WVal::Arr(xs) = self.heap_val_t(fw, fty.as_ref()) {
                    // a declared `[int]`/`[float]` field is scalar content
                    // by construction, hash it; element-typed-unknown
                    // arrays keep the first-word pointer sniff.
                    let ptr_like = match &fty {
                        Some(ty) => Self::elem_ty(Some(ty)).map_or(true, |e| !scalar_elem(&e)),
                        None => xs
                            .first()
                            .map(|&e| {
                                let p = e as usize;
                                p >= self.heap_base as usize
                                    && p < self.g_hp.get(&mut self.store).i32().unwrap_or(0)
                                        as usize
                            })
                            .unwrap_or(false),
                    };
                    if !ptr_like {
                        xs.iter().take(1024).for_each(|x| x.hash(&mut h));
                    }
                }
            }
        }
        fin.hash(&mut h);
        h.finish()
    }

    /// Every number reachable from `w`, bounded. `GameSnap::features`.
    /// Declared field types classify the words as they're walked, so a
    /// `float` field contributes its value instead of a pointer-shaped
    /// misparse spawning a bogus subtree.
    fn features_of(&mut self, w: i64) -> Vec<f64> {
        let mut out = Vec::new();
        let mut stack: Vec<(i64, Option<Ty>, usize)> = vec![(w, None, 0)];
        let mut steps = 0;
        while let Some((x, ty, d)) = stack.pop() {
            if steps > 4096 || d > 3 {
                break;
            }
            steps += 1;
            match self.heap_val_t(x, ty.as_ref()) {
                WVal::I(i) => out.push(i as f64),
                WVal::F(f) => out.push(f),
                WVal::Arr(xs) => {
                    let ety = Self::elem_ty(ty.as_ref());
                    xs.iter().for_each(|&e| stack.push((e, ety.clone(), d + 1)))
                }
                WVal::Inst { adt, words } => {
                    for (i, &e) in words.iter().enumerate() {
                        let ft = self.field_tys.get(&adt).and_then(|t| t.get(i)).cloned();
                        stack.push((e, ft, d + 1));
                    }
                }
                WVal::Opaque => {}
            }
        }
        out
    }

    pub fn restore(&mut self, s: &WSnap) -> Result<(), String> {
        let _t = std::time::Instant::now();
        let r = self.restore_inner(s);
        *self.prof.entry("restore").or_insert(0) += _t.elapsed().as_nanos() as u64;
        r
    }
    /// Materialize a snap's packed image, `matOf` in driver.mjs:
    /// walk the delta chain to the nearest anchored/cached image,
    /// clamped-copy it into this snap's extents, then apply delta
    /// runs ancestor→child. Results are LRU-cached on the runner.
    fn mat_of(&mut self, s: &WSnap) -> Result<std::rc::Rc<Vec<u8>>, String> {
        *self.prof.entry("mat_calls").or_insert(0) += 1;
        if let Some(i) = &s.inner.img {
            *self.prof.entry("mat_anchor").or_insert(0) += 1;
            return Ok(i.clone());
        }
        if let Some(pos) = self
            .img_cache
            .iter()
            .position(|(k, _)| std::rc::Rc::ptr_eq(&k.inner, &s.inner))
        {
            let (k, v) = self.img_cache.remove(pos).unwrap();
            self.img_cache.push_back((k, v.clone()));
            return Ok(v);
        }
        // Collect the delta chain child→anchor, stopping at the first
        // snap that is anchored (img) or already materialized in cache.
        let mut chain: Vec<WSnap> = Vec::new();
        let mut cur = s.clone();
        let anc_img: std::rc::Rc<Vec<u8>>;
        loop {
            if let Some(i) = &cur.inner.img {
                anc_img = i.clone();
                break;
            }
            if let Some(pos) = self
                .img_cache
                .iter()
                .position(|(k, _)| std::rc::Rc::ptr_eq(&k.inner, &cur.inner))
            {
                let (k, v) = self.img_cache.remove(pos).unwrap();
                anc_img = v;
                self.img_cache.push_back((k, anc_img.clone()));
                break;
            }
            let b = cur
                .inner
                .base
                .clone()
                .ok_or_else(|| "delta snap without an image ancestor".to_string())?;
            chain.push(cur.clone());
            cur = b;
        }
        *self.prof.entry("mat_miss").or_insert(0) += 1;
        *self.prof.entry("chain_total").or_insert(0) += chain.len() as u64;
        // `chain` is child→anchor order (anchor excluded); apply deltas
        // in reverse so the deepest ancestor's writes land first. The
        // ancestor copy is clamped per region, stack prefix, fixed cov
        // span, then each child live-run intersected with the
        // ancestor's run table (uncovered stays 0; deltas fill it).
        let mut img = vec![0u8; s.inner.img_len as usize];
        {
            let c = &s.inner;
            let c_sp = c.sp as usize;
            let s2 = (c.sink_base - c.cov_base) as usize;
            let a = &cur.inner;
            let a_sp = a.sp as usize;
            let spn = c_sp.min(a_sp).min(anc_img.len());
            img[..spn].copy_from_slice(&anc_img[..spn]);
            let cn = s2.min(anc_img.len().saturating_sub(a_sp));
            img[c_sp..c_sp + cn].copy_from_slice(&anc_img[a_sp..a_sp + cn]);
            let mut c_off = c_sp + s2;
            for &(ra, rl) in &c.runs {
                let (ra, rl) = (ra as usize, rl as usize);
                let (mut x, rend) = (ra, ra + rl);
                let ai = a.runs.partition_point(|r| r.0 as usize + r.1 as usize <= x);
                for &ar in a.runs.iter().skip(ai) {
                    let (as_, ae) = (ar.0 as usize, ar.0 as usize + ar.1 as usize);
                    if as_ >= rend {
                        break;
                    }
                    let lo = x.max(as_);
                    let hi = rend.min(ae);
                    if lo < hi {
                        // ancestor packed offset for addr `lo`
                        let pfx: usize = a
                            .runs
                            .iter()
                            .take_while(|r| r.0 != ar.0)
                            .map(|r| r.1 as usize)
                            .sum();
                        let apo = a_sp + s2 + pfx + (lo - as_);
                        let cpo = c_off + (lo - ra);
                        let n = hi - lo;
                        if apo + n <= anc_img.len() && cpo + n <= img.len() {
                            img[cpo..cpo + n].copy_from_slice(&anc_img[apo..apo + n]);
                        }
                        x = hi;
                    }
                }
                c_off += rl;
            }
        }
        for d in chain.iter().rev() {
            let di = &d.inner;
            let mut q = 0usize;
            for (k, &off) in di.d_off.iter().enumerate() {
                let len = di.d_len[k] as usize;
                if let Some(po) = di.po(off as usize) {
                    if po + len <= img.len() {
                        img[po..po + len].copy_from_slice(&di.d_bytes[q..q + len]);
                    }
                }
                q += len;
            }
        }
        let rc = std::rc::Rc::new(img);
        while self.img_cache.len() >= 256 {
            self.img_cache.pop_front();
        }
        self.img_cache.push_back((s.clone(), rc.clone()));
        Ok(rc)
    }

    fn restore_inner(&mut self, s: &WSnap) -> Result<(), String> {
        let t0 = std::time::Instant::now();
        let img = self.mat_of(s)?;
        *self.prof.entry("mat_ns").or_insert(0) += t0.elapsed().as_nanos() as u64;
        let t1 = std::time::Instant::now();
        let sp = s.inner.sp as usize;
        let cb = s.inner.cov_base as usize;
        let mid = sp + (s.inner.sink_base as usize - cb);
        {
            let data = self.mem().data_mut(&mut self.store);
            data[..sp].copy_from_slice(&img[..sp]);
            data[cb..s.inner.sink_base as usize].copy_from_slice(&img[sp..mid]);
            let mut off = mid;
            for &(ra, rl) in &s.inner.runs {
                let n = rl as usize;
                data[ra as usize..ra as usize + n].copy_from_slice(&img[off..off + n]);
                off += n;
            }
        }
        self.g_sp
            .set(&mut self.store, Val::I32(s.inner.sp as i32))
            .ok();
        self.g_hp
            .set(&mut self.store, Val::I32(s.inner.hp as i32))
            .ok();
        self.store.data_mut().rows_cache.clear();
        self.w = s.inner.w;
        self.fin = s.inner.fin;
        self.last_restored = Some((s.clone(), img));
        *self.prof.entry("wr_ns").or_insert(0) += t1.elapsed().as_nanos() as u64;
        Ok(())
    }

    /// `Game::sample` for the wasm lane, same `{agg}:{path}` DSL
    /// (`sum|min|max|count`, `.` fields, `*` fan, `name=lit` filter)
    /// walked over heap words.
    pub fn sample(&mut self, paths: &[String]) -> Vec<Option<f64>> {
        let _t = std::time::Instant::now();
        let r = self.sample_inner(paths);
        *self.prof.entry("sample").or_insert(0) += _t.elapsed().as_nanos() as u64;
        r
    }
    fn sample_inner(&mut self, paths: &[String]) -> Vec<Option<f64>> {
        paths
            .iter()
            .map(|path| {
                let (agg, p) = match path.split_once(':') {
                    Some((a @ ("sum" | "min" | "max" | "count"), p)) => (a, p),
                    _ => ("", path.as_str()),
                };
                let mut segs = p.split('.');
                let head = segs.next()?;
                if head != "w" {
                    return None;
                }
                let rest: Vec<&str> = segs.collect();
                let wv = self.heap_val(self.w);
                let mut out = Vec::new();
                self.sample_walk(&wv, None, &rest, &mut out);
                let nums = out.iter().flatten().copied();
                Some(match agg {
                    "count" => match self.inspect_at(&wv, &rest) {
                        Some(WVal::Arr(xs)) => xs.len() as f64,
                        _ => out.len() as f64,
                    },
                    "sum" => nums.sum(),
                    "min" => nums.fold(f64::INFINITY, f64::min),
                    "max" => nums.fold(f64::NEG_INFINITY, f64::max),
                    _ => out.first().copied().flatten()?,
                })
                .filter(|x| x.is_finite())
            })
            .collect()
    }

    pub fn set_primcap(&mut self, on: bool) {
        self.store.data_mut().primcap = if on { usize::MAX } else { 0 };
    }
    pub fn set_nodraw(&mut self, b: bool) {
        if b {
            self.draw = None;
        }
    }
    /// `rand`-family natives aren't imported by emitted games that are
    /// deterministic post-compile; games that do import them get a
    /// stubbed 0, the seed knob is a no-op here.
    pub fn set_rng_seed(&mut self, _seed: u64) {}
    pub fn finished(&self) -> bool {
        self.fin
    }
}

impl WSnap {
    pub fn sig(&self) -> u64 {
        self.inner.sig
    }
    pub fn features(&self) -> Vec<f64> {
        self.inner.features.clone()
    }
}

impl crate::explore::Snap for WSnap {
    fn sig(&self) -> u64 {
        self.inner.sig
    }
    fn features(&self) -> Vec<f64> {
        self.inner.features.clone()
    }
}

impl crate::explore::Runner for WasmGame {
    type Snap = WSnap;
    fn feed_and_frame(&mut self, input: Input, events: Vec<Ev>) -> Result<Vec<DrawPrim>, String> {
        WasmGame::feed_and_frame(self, input, events)
    }
    fn finished(&self) -> bool {
        self.fin
    }
    fn snapshot(&mut self) -> Result<WSnap, String> {
        WasmGame::snapshot(self)
    }
    fn restore(&mut self, snap: &WSnap) -> Result<(), String> {
        WasmGame::restore(self, snap)
    }
    fn take_hits(&mut self) -> Hits {
        WasmGame::take_hits(self)
    }
    fn sample(&mut self, paths: &[String]) -> Vec<Option<f64>> {
        WasmGame::sample(self, paths)
    }
    fn set_primcap(&mut self, on: bool) {
        WasmGame::set_primcap(self, on);
    }
    fn set_nodraw(&mut self, b: bool) {
        if b {
            self.draw = None;
        }
    }
    fn set_rng_seed(&mut self, _seed: u64) {}
}

impl Drop for WasmGame {
    fn drop(&mut self) {
        if std::env::var("WGAME_PROF").is_ok() {
            eprintln!("wgame prof: {:?}", self.prof);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_reports_to_metrics() {
        crate::metrics::reset();
        let src = r##"use game;

struct W {
    x: float,
}

fn init() -> W {
    W { x = 0.0, }
}

fn tick(w: W, inp: Input, evs: [Ev]) -> W {
    w.x += 1.0;
    w
}

fn draw(w: W) {
    game::rect(w.x * 1.0px, 10.0px, 20.0px, 20.0px, "#ff0000", "", 0.0px);
}
"##;
        let plan = crate::coverage::instrument(src, None).unwrap();
        let mut g = WasmGame::compile_cov(&plan).unwrap();
        g.feed_and_frame(Input::default(), Vec::new()).unwrap();
        let snap = crate::metrics::snapshot();
        assert_eq!(snap.counters.get("game.frames"), Some(&1));
        assert_eq!(snap.timers["game.frame"].count, 1);
        assert!(!snap.counters.contains_key("game.ops"));
    }
}
