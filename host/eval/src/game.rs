//! Interactive Mimas programs: a `game` native library plus a [`Game`]
//! session that steps a running script one frame at a time.
//!
//! A game is an ordinary page whose top-level code owns the loop. The world
//! lives in the script's registers between frames, so the usual debugger
//! views (`frames`, `describe_top`) see it live:
//!
//! ```lina
//! use game;
//!
//! let w = init();
//! while !game::quitting() {
//!     let inp = game::input();      // held keys, mouse, dt
//!     let evs = game::events();     // edge-triggered events since last frame
//!     w = tick(w, inp, evs);
//!     draw(w);                      // issues game::rect/text/… prims
//!     game::yield_frame();          // hand control back to the host
//! }
//! ```
//!
//! The host fills the [`Input`]/[`Ev`] fixtures, steps the interpreter until
//! `yield_frame` flips the yielded flag (or the program ends), then reads the
//! frame's [`DrawPrim`]s back out. Fixtures can't hold GC handles. Only
//! plain data crosses, which is why drawing is immediate-mode natives rather
//! than a returned image tree.
//!
//! The loop itself is optional, learned from gamercade's optional entry
//! points: a `use game` page that declares `init`/`tick`/`update`/`draw` fns
//! but never yields gets the canonical loop appended at compile ([`Game`]'s
//! `entry_driver`). Missing `init` seeds the world from `game::pack()`
//! (`null` on a pack-less page), missing `tick` leaves it static, missing
//! `draw` falls back to `game::draw(w)` (the built-in scene walk) so a
//! data-only program still paints. A splice that fails to compile falls
//! back to the plain program. Untyped entry params stay `?mimas`
//! (dynamic): `fn tick(w, inp)` compiles, but `inp` can't be indexed,
//! matched, or iterated. Annotate it (`inp: Input`, `evs: [Ev]`) or
//! rebind it typed (`let inp: Input = inp0`) to destructure.
//!
//! Input is player-indexed end to end: `input().players[i]` is each player's
//! full device surface ([`PlayerIn`]), `players[0]` the local one, mirrored
//! onto the legacy top-level fields for old sources, and every [`Ev`]
//! carries which entry produced it. `game::player_count()` reports the fed
//! count and `game::player()` the local session's rank in the author set
//! (the only self-identity lockstep gives, `players[i].local` can't be
//! shared state). `pads[i]` stays the couch-multiplayer gamepad map.
//! Rollback netplay over this surface lives in [`crate::rollback`].
//!
//! Cadence is declared, not derived: `game::set_fps(n)` or the env's `fps`
//! tells the host to divide its pump and feed fixed `dt = 1/fps`;
//! `game::fps()` reads it back and a nonpositive set clears to engine
//! pacing. A `pack` card's parsed JSON arrives in [`GameEnv::pack`],
//! immutable ROM data readable through `game::pack()`, deliberately absent
//! from [`GameSnap`].

pub use lina::vm::{Rebind, Secs};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::hash::{Hash, Hasher};

use lina::vm::{
    api::Api, Ctx, Px, PxRight, PxS, PxS2, PxDown, Rad, SnapNode, SnapVal, SpxRight, SpxDown, SpxX,
    SpxY, Val, WpxRight, WpxDown,
};
use lina::{native, LinaEnum, LinaStruct};

use crate::{parse_hex_color, Burst, DrawPrim, GameOut};

/// A keyboard key, as the DOM's `key` names it. `held` sets and `Ev`
/// key fields carry these so `key == Key::ArrowUp` and
/// `held.contains(Key::W)` read as what they are; a key outside the
/// named set falls through to `Key::Named("f13")` holding its raw
/// lowercased DOM name. Serde keeps the DOM names, so tapes and hosts
/// stay string-shaped on the wire.
#[derive(Debug, Clone, PartialEq, Eq, Hash, LinaEnum)]
pub enum Key {
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
    Space,
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    Insert,
    Home,
    End,
    PageUp,
    PageDown,
    Shift,
    Control,
    Alt,
    Meta,
    CapsLock,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    Num0,
    Num1,
    Num2,
    Num3,
    Num4,
    Num5,
    Num6,
    Num7,
    Num8,
    Num9,
    Minus,
    Equal,
    BracketLeft,
    BracketRight,
    Backslash,
    Semicolon,
    Quote,
    Comma,
    Period,
    Slash,
    Backquote,
    /// Any key outside the named set, holding its raw DOM `key` name
    /// lowercased (`"f13"`, `"audiovolumeup"`, `"unidentified"`, …).
    Named(String),
}

impl Key {
    /// The DOM `key` name for this variant — what `held` serializes to
    /// and what hosts feed back in.
    pub fn dom_name(&self) -> &str {
        match self {
            Key::ArrowLeft => "arrowleft",
            Key::ArrowRight => "arrowright",
            Key::ArrowUp => "arrowup",
            Key::ArrowDown => "arrowdown",
            Key::Space => " ",
            Key::Enter => "enter",
            Key::Escape => "escape",
            Key::Tab => "tab",
            Key::Backspace => "backspace",
            Key::Delete => "delete",
            Key::Insert => "insert",
            Key::Home => "home",
            Key::End => "end",
            Key::PageUp => "pageup",
            Key::PageDown => "pagedown",
            Key::Shift => "shift",
            Key::Control => "control",
            Key::Alt => "alt",
            Key::Meta => "meta",
            Key::CapsLock => "capslock",
            Key::F1 => "f1",
            Key::F2 => "f2",
            Key::F3 => "f3",
            Key::F4 => "f4",
            Key::F5 => "f5",
            Key::F6 => "f6",
            Key::F7 => "f7",
            Key::F8 => "f8",
            Key::F9 => "f9",
            Key::F10 => "f10",
            Key::F11 => "f11",
            Key::F12 => "f12",
            Key::A => "a",
            Key::B => "b",
            Key::C => "c",
            Key::D => "d",
            Key::E => "e",
            Key::F => "f",
            Key::G => "g",
            Key::H => "h",
            Key::I => "i",
            Key::J => "j",
            Key::K => "k",
            Key::L => "l",
            Key::M => "m",
            Key::N => "n",
            Key::O => "o",
            Key::P => "p",
            Key::Q => "q",
            Key::R => "r",
            Key::S => "s",
            Key::T => "t",
            Key::U => "u",
            Key::V => "v",
            Key::W => "w",
            Key::X => "x",
            Key::Y => "y",
            Key::Z => "z",
            Key::Num0 => "0",
            Key::Num1 => "1",
            Key::Num2 => "2",
            Key::Num3 => "3",
            Key::Num4 => "4",
            Key::Num5 => "5",
            Key::Num6 => "6",
            Key::Num7 => "7",
            Key::Num8 => "8",
            Key::Num9 => "9",
            Key::Minus => "-",
            Key::Equal => "=",
            Key::BracketLeft => "[",
            Key::BracketRight => "]",
            Key::Backslash => "\\",
            Key::Semicolon => ";",
            Key::Quote => "'",
            Key::Comma => ",",
            Key::Period => ".",
            Key::Slash => "/",
            Key::Backquote => "`",
            Key::Named(name) => name.as_str(),
        }
    }

    /// The variant's own name (`"ArrowUp"`, `"Named"`) — the Mimas
    /// spelling and the adt layout name.
    pub fn variant_name(&self) -> &'static str {
        match self {
            Key::ArrowLeft => "ArrowLeft",
            Key::ArrowRight => "ArrowRight",
            Key::ArrowUp => "ArrowUp",
            Key::ArrowDown => "ArrowDown",
            Key::Space => "Space",
            Key::Enter => "Enter",
            Key::Escape => "Escape",
            Key::Tab => "Tab",
            Key::Backspace => "Backspace",
            Key::Delete => "Delete",
            Key::Insert => "Insert",
            Key::Home => "Home",
            Key::End => "End",
            Key::PageUp => "PageUp",
            Key::PageDown => "PageDown",
            Key::Shift => "Shift",
            Key::Control => "Control",
            Key::Alt => "Alt",
            Key::Meta => "Meta",
            Key::CapsLock => "CapsLock",
            Key::F1 => "F1",
            Key::F2 => "F2",
            Key::F3 => "F3",
            Key::F4 => "F4",
            Key::F5 => "F5",
            Key::F6 => "F6",
            Key::F7 => "F7",
            Key::F8 => "F8",
            Key::F9 => "F9",
            Key::F10 => "F10",
            Key::F11 => "F11",
            Key::F12 => "F12",
            Key::A => "A",
            Key::B => "B",
            Key::C => "C",
            Key::D => "D",
            Key::E => "E",
            Key::F => "F",
            Key::G => "G",
            Key::H => "H",
            Key::I => "I",
            Key::J => "J",
            Key::K => "K",
            Key::L => "L",
            Key::M => "M",
            Key::N => "N",
            Key::O => "O",
            Key::P => "P",
            Key::Q => "Q",
            Key::R => "R",
            Key::S => "S",
            Key::T => "T",
            Key::U => "U",
            Key::V => "V",
            Key::W => "W",
            Key::X => "X",
            Key::Y => "Y",
            Key::Z => "Z",
            Key::Num0 => "Num0",
            Key::Num1 => "Num1",
            Key::Num2 => "Num2",
            Key::Num3 => "Num3",
            Key::Num4 => "Num4",
            Key::Num5 => "Num5",
            Key::Num6 => "Num6",
            Key::Num7 => "Num7",
            Key::Num8 => "Num8",
            Key::Num9 => "Num9",
            Key::Minus => "Minus",
            Key::Equal => "Equal",
            Key::BracketLeft => "BracketLeft",
            Key::BracketRight => "BracketRight",
            Key::Backslash => "Backslash",
            Key::Semicolon => "Semicolon",
            Key::Quote => "Quote",
            Key::Comma => "Comma",
            Key::Period => "Period",
            Key::Slash => "Slash",
            Key::Backquote => "Backquote",
            Key::Named(_) => "Named",
        }
    }

    /// Parse a DOM `key` name into a `Key`, lowercasing first (DOM names
    /// are case-sensitive; `held` normalizes). Anything outside the
    /// named set lands in `Key::Named`.
    pub fn from_dom(name: &str) -> Key {
        let k = name.to_lowercase();
        match k.as_str() {
            "arrowleft" => Key::ArrowLeft,
            "arrowright" => Key::ArrowRight,
            "arrowup" => Key::ArrowUp,
            "arrowdown" => Key::ArrowDown,
            " " | "spacebar" => Key::Space,
            "enter" | "return" => Key::Enter,
            "escape" | "esc" => Key::Escape,
            "tab" => Key::Tab,
            "backspace" => Key::Backspace,
            "delete" | "del" => Key::Delete,
            "insert" | "ins" => Key::Insert,
            "home" => Key::Home,
            "end" => Key::End,
            "pageup" => Key::PageUp,
            "pagedown" => Key::PageDown,
            "shift" => Key::Shift,
            "control" | "ctrl" => Key::Control,
            "alt" | "option" => Key::Alt,
            "meta" | "cmd" | "command" | "os" => Key::Meta,
            "capslock" => Key::CapsLock,
            "f1" => Key::F1,
            "f2" => Key::F2,
            "f3" => Key::F3,
            "f4" => Key::F4,
            "f5" => Key::F5,
            "f6" => Key::F6,
            "f7" => Key::F7,
            "f8" => Key::F8,
            "f9" => Key::F9,
            "f10" => Key::F10,
            "f11" => Key::F11,
            "f12" => Key::F12,
            "a" => Key::A,
            "b" => Key::B,
            "c" => Key::C,
            "d" => Key::D,
            "e" => Key::E,
            "f" => Key::F,
            "g" => Key::G,
            "h" => Key::H,
            "i" => Key::I,
            "j" => Key::J,
            "k" => Key::K,
            "l" => Key::L,
            "m" => Key::M,
            "n" => Key::N,
            "o" => Key::O,
            "p" => Key::P,
            "q" => Key::Q,
            "r" => Key::R,
            "s" => Key::S,
            "t" => Key::T,
            "u" => Key::U,
            "v" => Key::V,
            "w" => Key::W,
            "x" => Key::X,
            "y" => Key::Y,
            "z" => Key::Z,
            "0" => Key::Num0,
            "1" => Key::Num1,
            "2" => Key::Num2,
            "3" => Key::Num3,
            "4" => Key::Num4,
            "5" => Key::Num5,
            "6" => Key::Num6,
            "7" => Key::Num7,
            "8" => Key::Num8,
            "9" => Key::Num9,
            "-" | "underscore" => Key::Minus,
            "=" | "plus" => Key::Equal,
            "[" => Key::BracketLeft,
            "]" => Key::BracketRight,
            "\\" => Key::Backslash,
            ";" => Key::Semicolon,
            "'" | "\"" => Key::Quote,
            "," | "less" | "<" => Key::Comma,
            "." | "greater" | ">" => Key::Period,
            "/" | "question" | "?" => Key::Slash,
            "`" | "~" => Key::Backquote,
            _ => Key::Named(k),
        }
    }
}

impl serde::Serialize for Key {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.dom_name())
    }
}

impl<'de> serde::Deserialize<'de> for Key {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Key, D::Error> {
        <String as serde::Deserialize>::deserialize(d).map(|s| Key::from_dom(&s))
    }
}

/// `key.name()` — the DOM `key` name the variant serializes to
/// (`Key::A` → `"a"`, `Key::Named("f13")` → `"f13"`). Programs that
/// show or type what was pressed go through this; matching a key does
/// not need it.
#[native]
fn key_name<'gc>(_ctx: Ctx<'gc>, k: Key) -> String {
    k.dom_name().to_string()
}

/// `Key::of("arrowup")` — parse a DOM `key` name back into a `Key`
/// (`Key::of("w")` → `Key::W`, an unknown name → `Key::Named`), the
/// inverse of `key.name()`. For stored key bindings and name tables.
#[native]
fn key_of<'gc>(_ctx: Ctx<'gc>, name: String) -> Key {
    Key::from_dom(&name)
}

/// Per-frame input snapshot the host hands the game via `game::input()`.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct Input {
    /// Currently-held keys (`Key::A`, `Key::ArrowLeft`, `Key::Space`, …).
    pub held: Vec<Key>,
    /// Pointer position the host measured — `spx`, host space: convert
    /// with `game::to_world` before it meets world geometry.
    #[lina_dim("spx→")]
    pub mouse_x: f64,
    #[lina_dim("spx↓")]
    pub mouse_y: f64,
    pub mouse_down: bool,
    /// Seconds since the previous frame.
    #[lina_dim("s")]
    pub dt: f64,
    /// Connected gamepads, standard mapping, `pads[0]` is the first.
    pub pads: Vec<Pad>,
    /// Active touch contacts — `spx` host-measured points like
    /// `mouse_x` — every finger down on the display this frame. `id` is
    /// the pointer's stable identity for the contact's lifetime, so a
    /// two-handed game can tell its players apart. The mouse never
    /// appears here, it reports through `mouse_x`/`mouse_down` only.
    #[serde(default)]
    pub touches: Vec<Touch>,
    /// Live host chrome state (what page is showing, which mode it's
    /// in) so a `use host` driver can poll the world outside its own
    /// session (`host::page() == "keys"` waits for the nav it asked for).
    /// Empty for sessions the host doesn't narrate to.
    pub host: HostState,
    /// The per-player device surface. `players[0]` is the local player,
    /// the same device snapshot `held`/`mouse_*`/`touches` above report,
    /// and further entries are extra players (a second couch partner, a
    /// remote peer's feed over `chan`). Pads stay global: `pads[i]` is
    /// already player i's controller.
    #[serde(default)]
    pub players: Vec<PlayerIn>,
    /// Pointer motion since the previous frame, CSS px, right and down
    /// positive. The host sums every `movementX`/`movementY` it saw, so
    /// mouselook keeps working while the pointer is locked and
    /// `mouse_x`/`mouse_y` stop moving. A plain count: scale it by your
    /// own sensitivity (`yaw += inp.dx * 0.003`).
    #[serde(default)]
    pub dx: f64,
    #[serde(default)]
    pub dy: f64,
    /// The pointer is captured (`game::pointer_lock(true)` and the player
    /// clicked in). Esc releases it; the program sees `false` again.
    #[serde(default)]
    pub locked: bool,
}

/// What the host chrome looks like this frame, as fed to [`Input`]:
/// the open page's name, its UI `mode` (`"edit"`/`"draw"`), how many
/// cards it carries, which one is focused (−1 = none) and whether a
/// foreground game session is running. Read through `host::page()`/
/// `mode()`/`cards()`/`focused()`/`game_on()`.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct HostState {
    pub page: String,
    pub mode: String,
    pub cards: i64,
    pub focused: i64,
    pub game_on: bool,
    /// The viewport a `host::portal_screen` rect lives in, CSS
    /// px — genuinely host space, hence `spx`: `host::view_w()`/
    /// `view_h()` read these.
    #[lina_dim("spx↔")]
    pub view_w: f64,
    #[lina_dim("spx↕")]
    pub view_h: f64,
    /// Viewport centre in *plane* coords, the page's own `wpx` space —
    /// card rects and ink are laid out y-down on the sheet, and page
    /// code reads them the same way. An
    /// ambient session (a `bot` card) anchors to the part of the sheet
    /// being looked at; read through `host::plane_cx()`/`plane_cy()`.
    #[lina_dim("wpx→")]
    pub plane_cx: f64,
    #[lina_dim("wpx↓")]
    pub plane_cy: f64,
    /// An ambient session's own anchor in plane `wpx`, y-down like every
    /// coordinate page code sees — its bot card's rect centre on a
    /// page, or a peer's cursor point when a cursor page's bot runs on
    /// someone else's screen. `host::bot_x()`/`bot_y()`.
    #[lina_dim("wpx→")]
    pub bot_x: f64,
    #[lina_dim("wpx↓")]
    pub bot_y: f64,
    /// Names of pages this session may `host::read`, filled once
    /// `host::watch_pages()` opts the session in; empty until then.
    pub pages: Vec<String>,
    /// Scene text measurements the host knows from earlier frames. Scene
    /// programs read them through `game::text_width`; absent entries use
    /// the documented estimate so old hosts and headless runs still run.
    #[serde(default)]
    pub text_metrics: Vec<TextMetric>,
    /// `host::read` replies the host has delivered, `host::read`
    /// polls this list; a name that never lands stays pending.
    pub reads: Vec<ReadReply>,
    /// `io::*` replies the host has delivered, `io::fetch`/`io::wait`
    /// poll by key and `io::reap` lists them all.
    #[serde(default)]
    pub ios: Vec<IoReply>,
    /// The page's strokes, filled once `host::watch_ink()` opts the
    /// session in; empty until then. `host::ink` reads this list.
    #[serde(default)]
    pub ink: Vec<InkStroke>,
    /// The mic's pitch detector, filled once `host::mic()` opts the
    /// session in; `{hz: 0, level: 0, on: false}` until then.
    /// `host::mic` reads it.
    #[serde(default)]
    pub mic: Mic,
    /// The body the camera sees, filled once `host::pose()` opts the
    /// session in; `on` false until then. `host::pose` reads it.
    #[serde(default)]
    pub pose: Skeleton,
    /// The printed tags the camera sees, filled once `host::tags()` opts
    /// the session in; `on` false until then. `host::tags` reads it.
    #[serde(default)]
    pub tags: Tags,
    /// Raw camera marker observations, filled once `host::markers()` opts
    /// the session in; `on` false until then. `host::markers` reads it.
    #[serde(default)]
    pub markers: MarkerFrame,
    /// The MIDI device snapshot, filled once `midi::ports()` opts the
    /// session in. `access` stays `"off"` until a reader explicitly
    /// connects a device card; `midi::ports()` reads it.
    #[serde(default)]
    pub midi: MidiState,
    /// The permissioned loopback paperbot companion snapshot, filled once
    /// `paperbot::state()` opts the session in. `access` stays `"off"`
    /// until a reader explicitly connects the document-visible device
    /// object; commands still pass the companion endpoint's own lease,
    /// heartbeat, estop, sequence and deadline validation.
    #[serde(default)]
    pub paperbot: PaperbotState,
    /// The page's media clocks — one entry per video/audio element on
    /// screen. Always filled: reading an element's clock costs nothing
    /// and no sensor or grant is involved, so unlike the mic there is
    /// nothing to opt into. `host::media()` reads it.
    #[serde(default)]
    pub media: Vec<Media>,
}

/// One browser-measured scene text run the host feeds back for the next
/// frame. `family` is the CSS family list the spec carried (`""` for the
/// renderer default), `weight`/`stretch` its font metadata. `width` is the
/// Canvas2D advance in the same px space the scene draws in. Measurements
/// are input, not scene authority: the first frame may use the historical
/// estimate, later frames and tape replays carry the measured entry.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct TextMetric {
    pub text: String,
    pub size: f64,
    pub family: String,
    pub weight: i64,
    pub stretch: f64,
    pub width: f64,
}

/// One `host::read` reply the host posts back into `input.host.reads`:
/// `found` false means the name didn't resolve to a readable page,
/// `src` stays empty and `host::read` reports `Some("")`.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct ReadReply {
    pub name: String,
    pub src: String,
    pub found: bool,
}

/// One stroke of page ink the host delivers on `input.host.ink` once
/// `host::watch_ink()` opts the session in: `id` is the stroke's doc
/// id (stable while it lives, gone when it's erased), `xs`/`ys` its
/// points in the game canvas's own px — the same space `mouse_x` is —
/// `color` its `#rrggbb`, `size` its brush width in px. A game reads
/// them through `host::ink()`.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct InkStroke {
    pub id: String,
    pub xs: Vec<f64>,
    pub ys: Vec<f64>,
    pub color: String,
    pub size: f64,
}

// r[impl game.io]
/// One `io` reply the host posts back into `input.host.ios` when an ask
/// completes. `key` is the caller's name for the request, `kind` the op
/// that ran (`"fetch"`, `"wait"`, …). `ok` false means the host refused
/// or the op failed, `error` naming why (`"ambient"`, `"denied"`,
/// `"offline"`, `"network"`, …); `status`/`body` carry the response for
/// kinds that have one.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct IoReply {
    pub key: String,
    pub kind: String,
    pub ok: bool,
    pub status: i64,
    pub body: String,
    pub error: String,
}

// r[impl device.midi.state]
/// One MIDI endpoint as the host last saw it. `key` is the stable
/// port key a program sends to (`"in:<id>"` or `"out:<id>"`), `grant`
/// whether this reader explicitly connected it on this device, and
/// `health` the host's last transport note (`"ok"`, `"missing"`,
/// `"denied"`, or a short error). Identity is display data, never a
/// grant: a replicated page cannot make `grant` true.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct MidiPort {
    pub key: String,
    pub id: String,
    pub name: String,
    pub manufacturer: String,
    pub direction: String,
    pub state: String,
    pub connected: bool,
    pub granted: bool,
    pub health: String,
}

// r[impl device.midi.state]
/// The host's MIDI snapshot for one frame. `access` is `"off"` before
/// any reader-mediated connect, `"granted"` when the browser API is
/// open, `"denied"`/`"unsupported"`/`"error"` for their terminal or
/// diagnostic states. Input itself arrives as [`Ev::Midi`] events.
#[derive(Debug, Clone, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct MidiState {
    pub supported: bool,
    pub access: String,
    pub error: String,
    pub ports: Vec<MidiPort>,
}

impl Default for MidiState {
    fn default() -> Self {
        Self { supported: false, access: "off".into(), error: String::new(), ports: Vec::new() }
    }
}

// r[impl device.paperbot.state]
/// The host's flat paperbot companion snapshot for one frame. The device
/// object grant opens the WebSocket; this frame is inspection data, never
/// authority. Times/ages are milliseconds. `obs_*` is the newest
/// timestamped observation the companion broadcast, `ack_*` the newest
/// command verdict it returned, and `journal` a short newline-separated
/// ring of host-side lease/command/transport events for audit. Empty
/// owner means no writer holds the machine lease.
#[derive(Debug, Clone, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct PaperbotState {
    pub supported: bool,
    pub access: String,
    pub error: String,
    pub url: String,
    pub granted: bool,
    pub connected: bool,
    pub writer: String,
    pub owner: String,
    pub lease: i64,
    pub lease_ttl: f64,
    pub lease_age: f64,
    pub heartbeat_age: f64,
    pub estop: bool,
    pub actuator: String,
    pub x: f64,
    pub v: f64,
    pub state_age: f64,
    pub obs_seq: i64,
    pub obs_id: String,
    pub obs_captured: f64,
    pub obs_value: f64,
    pub obs_confidence: f64,
    pub obs_age: f64,
    pub ack_seq: i64,
    pub ack_accepted: bool,
    pub ack_reason: String,
    pub ack_rtt: f64,
    pub ack_age: f64,
    pub journal: String,
}

impl Default for PaperbotState {
    fn default() -> Self {
        Self {
            supported: false,
            access: "off".into(),
            error: String::new(),
            url: String::new(),
            granted: false,
            connected: false,
            writer: String::new(),
            owner: String::new(),
            lease: 0,
            lease_ttl: 1000.0,
            lease_age: -1.0,
            heartbeat_age: -1.0,
            estop: false,
            actuator: "x".into(),
            x: 0.5,
            v: 0.0,
            state_age: -1.0,
            obs_seq: 0,
            obs_id: String::new(),
            obs_captured: 0.0,
            obs_value: 0.5,
            obs_confidence: 0.0,
            obs_age: -1.0,
            ack_seq: 0,
            ack_accepted: false,
            ack_reason: String::new(),
            ack_rtt: -1.0,
            ack_age: -1.0,
            journal: String::new(),
        }
    }
}

/// The mic's pitch detector this frame, delivered on
/// `input.host.mic` once the game asks for it (`host::mic()` opts in,
/// the first calls answer `on` false while the browser's grant
/// prompt is out). `hz` is the detected fundamental — 0 while
/// nothing pitched sounds, whether that's silence, noise or the mic
/// still off. `level` is the signal's loudness 0..1, a tuner's
/// confidence gate. `peak` and `click` are for short sounds. `peak` is
/// the largest sample 0..1 since the frame before: a finger tap on a
/// table lasts a few milliseconds, so it shows in `peak` and hardly
/// moves `level`. `click` is the largest step between two samples: a
/// voice or a hum is smooth from sample to sample and gives a small
/// `click`, a tap or a paper crease gives a large one. `on` false
/// forever is a denial, the browser answers that itself.
// r[impl game.mic.frame]
// r[impl game.mic.peak]
#[derive(
    Debug, Clone, Copy, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize,
)]
pub struct Mic {
    #[lina_dim("Hz")]
    pub hz: f64,
    #[lina_dim("unorm")]
    pub level: f64,
    pub on: bool,
    #[lina_dim("unorm")]
    pub peak: f64,
    #[lina_dim("unorm")]
    pub click: f64,
}

/// One media element's clock on the page this frame, fed through
/// `input.host.media`: a video or audio card's playback head `t` in
/// seconds, its duration `dur` (0 while the metadata hasn't landed),
/// `playing` whether it's advancing. `card` is the card's `name` prop
/// when it carries one, else the first line of its text — the same
/// handle `page::prop` resolves. Device-local like `host::pose`: the
/// clock is this screen's own, so a session reading it plays its own
/// run rather than lockstepping a merged feed. r[impl game.media.frame]
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct Media {
    pub card: String,
    #[lina_dim("s")]
    pub t: f64,
    #[lina_dim("s")]
    pub dur: f64,
    pub playing: bool,
}

/// One point of a tracked body. `x`/`y` is where the point lands on
/// the game field when the camera's picture is laid over it as a
/// mirror: the host measured it, so it is `spx` like a touch, and it
/// meets world geometry through `game::to_world`. y grows down, as the
/// camera counts its rows, so no page flips an axis. `score` is the model's confidence 0..1 that the
/// point is where it says; a hidden limb scores low.
// r[impl game.pose.frame]
#[derive(
    Debug, Clone, Copy, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize,
)]
pub struct Joint {
    #[lina_dim("spx→")]
    pub x: f64,
    #[lina_dim("spx↓")]
    pub y: f64,
    #[lina_dim("unorm")]
    pub score: f64,
}

/// The body the camera sees this frame, delivered on
/// `input.host.pose` once the game asks for it (`host::pose()` opts
/// in, the first calls answer `on` false while the browser's grant
/// prompt is out and the model loads). `on` is whether the camera and
/// the model are running. `seen` is whether a body is in view. `age`
/// is how old the camera frame behind these points is: the model runs
/// slower than the game, so several game frames read one camera
/// frame. The seventeen joints are named for the person's own left
/// and right. The picture is a mirror, so the person's left hand is on
/// the left of the field.
// r[impl game.pose.frame]
#[derive(
    Debug, Clone, Copy, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize,
)]
pub struct Skeleton {
    pub on: bool,
    pub seen: bool,
    #[lina_dim("s")]
    pub age: f64,
    pub nose: Joint,
    pub left_eye: Joint,
    pub right_eye: Joint,
    pub left_ear: Joint,
    pub right_ear: Joint,
    pub left_shoulder: Joint,
    pub right_shoulder: Joint,
    pub left_elbow: Joint,
    pub right_elbow: Joint,
    pub left_wrist: Joint,
    pub right_wrist: Joint,
    pub left_hip: Joint,
    pub right_hip: Joint,
    pub left_knee: Joint,
    pub right_knee: Joint,
    pub left_ankle: Joint,
    pub right_ankle: Joint,
}

#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct MarkerPoint {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct MarkerObservation {
    pub id: i64,
    pub corners: Vec<MarkerPoint>,
}

#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct MarkerFrame {
    pub on: bool,
    pub seq: i64,
    #[lina_dim("s")]
    pub time: f64,
    #[lina_dim("s")]
    pub age: f64,
    pub width: i64,
    pub height: i64,
    pub markers: Vec<MarkerObservation>,
}

impl Skeleton {
    /// The joints in the order the host sends them (the COCO order
    /// every 17-point body model uses).
    pub const ORDER: [&'static str; 17] = [
        "nose", "left_eye", "right_eye", "left_ear", "right_ear", "left_shoulder",
        "right_shoulder", "left_elbow", "right_elbow", "left_wrist", "right_wrist", "left_hip",
        "right_hip", "left_knee", "right_knee", "left_ankle", "right_ankle",
    ];

    /// `input.host.pose` from the host's JSON: `{on, seen, age,
    /// joints: [[x, y, score] × 17]}`. A short or absent list leaves
    /// the missing joints at zero with score 0.
    // r[impl game.pose.frame]
    pub fn from_json(v: &serde_json::Value) -> Self {
        let j = |i: usize| -> Joint {
            let p = &v["joints"][i];
            Joint {
                x: p[0].as_f64().unwrap_or(0.0),
                y: p[1].as_f64().unwrap_or(0.0),
                score: p[2].as_f64().unwrap_or(0.0),
            }
        };
        Skeleton {
            on: v["on"].as_bool().unwrap_or(false),
            seen: v["seen"].as_bool().unwrap_or(false),
            age: v["age"].as_f64().unwrap_or(0.0),
            nose: j(0),
            left_eye: j(1),
            right_eye: j(2),
            left_ear: j(3),
            right_ear: j(4),
            left_shoulder: j(5),
            right_shoulder: j(6),
            left_elbow: j(7),
            right_elbow: j(8),
            left_wrist: j(9),
            right_wrist: j(10),
            left_hip: j(11),
            right_hip: j(12),
            left_knee: j(13),
            right_knee: j(14),
            left_ankle: j(15),
            right_ankle: j(16),
        }
    }
}

/// One corner of a printed tag, where it lands on the game field when
/// the camera's picture is laid over it whole and centred. The picture
/// is not a mirror: a document camera looks down at a table, and left on
/// the table is left on the field. The host measured the point, so it is
/// `spx` like a touch, with y down.
// r[impl game.tags.field]
#[derive(
    Debug, Clone, Copy, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize,
)]
pub struct TagPt {
    #[lina_dim("spx→")]
    pub x: f64,
    #[lina_dim("spx↓")]
    pub y: f64,
}

/// One printed tag the camera sees: an AprilTag of family tag36h11.
/// `id` is the number the tag carries (0..586). `hamming` is how many
/// of its 36 bits the host corrected to read it: 0 is a clean read, and
/// the host drops a read that needs more than 2. The four corners are
/// the corners of the tag's black square, named for the tag as printed:
/// `tl` is the top-left corner of the upright picture wherever the paper
/// has turned, so the corners carry the tag's turn as well as its place.
// r[impl game.tags.frame]
#[derive(
    Debug, Clone, Copy, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize,
)]
pub struct Tag {
    pub id: i64,
    pub hamming: i64,
    pub tl: TagPt,
    pub tr: TagPt,
    pub br: TagPt,
    pub bl: TagPt,
}

/// The printed tags the camera sees this frame, delivered on
/// `input.host.tags` once the game asks for it (`host::tags()` opts
/// in, the first calls answer `on` false while the browser's grant
/// prompt is out). `on` is whether a camera and the detector are
/// running. `age` is how old the camera frame behind the list is, and
/// `seq` counts camera frames: the camera is slower than the game, so
/// several game frames read one camera frame, and a page that counts
/// looks compares `seq`. `found` lists each tag once.
// r[impl game.tags.frame]
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct Tags {
    pub on: bool,
    #[lina_dim("s")]
    pub age: f64,
    pub seq: i64,
    pub found: Vec<Tag>,
}

impl Tags {
    /// `input.host.tags` from the host's JSON: `{on, age, seq, found:
    /// [[id, hamming, x0, y0, x1, y1, x2, y2, x3, y3], …]}`, the corners
    /// in the order tl, tr, br, bl. A short row is dropped.
    // r[impl game.tags.frame]
    pub fn from_json(v: &serde_json::Value) -> Self {
        let found = v["found"]
            .as_array()
            .map(|rows| {
                rows.iter()
                    .filter_map(|r| {
                        let a = r.as_array()?;
                        if a.len() < 10 {
                            return None;
                        }
                        let n = |i: usize| a[i].as_f64().unwrap_or(0.0);
                        let pt = |i: usize| TagPt { x: n(i), y: n(i + 1) };
                        Some(Tag {
                            id: a[0].as_i64().unwrap_or(-1),
                            hamming: a[1].as_i64().unwrap_or(0),
                            tl: pt(2),
                            tr: pt(4),
                            br: pt(6),
                            bl: pt(8),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        Tags {
            on: v["on"].as_bool().unwrap_or(false),
            age: v["age"].as_f64().unwrap_or(0.0),
            seq: v["seq"].as_i64().unwrap_or(0),
            found,
        }
    }
}

/// One active touch contact, `id` is the browser `pointerId` (stable
/// while the finger stays down), `x`/`y` the point the host measured —
/// `spx`, so a contact only meets world geometry through
/// `game::to_world`. Two `Touch`es in one `input().touches` is two
/// players.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize,
)]
pub struct Touch {
    pub id: i64,
    #[lina_dim("spx→")]
    pub x: f64,
    #[lina_dim("spx↓")]
    pub y: f64,
}

/// One player's device state. The keyboard/pointer/touch half of a
/// [`Input`] player's view (`pads[i]` covers the same player's pad).
/// `local` marks the player this host's own devices feed. Exactly one
/// `PlayerIn` in a live session, though a replayed or remote-only tape
/// may carry none.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct PlayerIn {
    /// Currently-held keys (`Key::A`, `Key::ArrowLeft`, `Key::Space`, …).
    pub held: Vec<Key>,
    /// This player's pointer, `spx` like [`Input::mouse_x`].
    #[lina_dim("spx→")]
    pub mouse_x: f64,
    #[lina_dim("spx↓")]
    pub mouse_y: f64,
    pub mouse_down: bool,
    /// This player's active touch contacts, see [`Input::touches`].
    #[serde(default)]
    pub touches: Vec<Touch>,
    /// True when the session's own devices produced this state.
    #[serde(default)]
    pub local: bool,
}

impl PlayerIn {
    /// Player 0's surface for a feed that arrived without a `players`
    /// array, the top-level single-player fields, marked local.
    pub fn of(input: &Input) -> Self {
        Self {
            held: input.held.clone(),
            mouse_x: input.mouse_x,
            mouse_y: input.mouse_y,
            mouse_down: input.mouse_down,
            touches: input.touches.clone(),
            local: true,
        }
    }
}

/// One gamepad snapshot (the browser's standard mapping): `lx`/`ly`
/// are the left stick, `rx`/`ry` the right (−1..1, y down-positive like
/// every coordinate: a stick pushed up reads −1, as the Gamepad API
/// reports it; the host deadzones it), `lt`/`rt` the analog triggers (0..1),
/// and `buttons` the names of currently-pressed buttons (`"a"`,
/// `"lb"`, `"up"`, `"start"`, …).
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct Pad {
    #[lina_dim("snorm")]
    pub lx: f64,
    #[lina_dim("snorm")]
    pub ly: f64,
    #[lina_dim("snorm")]
    pub rx: f64,
    #[lina_dim("snorm")]
    pub ry: f64,
    #[lina_dim("unorm")]
    pub lt: f64,
    #[lina_dim("unorm")]
    pub rt: f64,
    pub buttons: Vec<String>,
}

/// One scheduled event in a [`Pat`], `t`/`len` in the pattern's cycle
/// units, `tok` the payload: a sample name (`"bd"`), a note (`"eb4"`),
/// a scale degree (`"2"`), or a space-joined voicing (`"eb4 g4 bb4 d5"`).
/// `tag` is the voice label set by [`music::Pat::tag`] (`""` when
/// untagged) so a merged `stack` stream dispatches on `h.tag` without
/// parsing `h.tok`.
#[derive(Debug, Clone, PartialEq, LinaStruct)]
pub struct Hap {
    pub t: f64,
    pub len: f64,
    pub tok: String,
    /// Dispatch label / instrument. `.tag` and `.sound` both write it;
    /// a fire loop routes on it (`sample_note(h.tag, …)`).
    pub tag: String,
    /// `.color`, the token's highlight color (strudel's editor tint);
    /// a page maps names like `"cyan"` to its own hex for the viz.
    pub col: String,
    /// `.adsr` slots, the values `music::adsr`'s table takes. `sustain`
    /// is a *level* (0..1), the others times in seconds.
    #[lina_dim("s")]
    pub attack: f64,
    #[lina_dim("s")]
    pub decay: f64,
    pub sustain: f64,
    #[lina_dim("s")]
    pub release: f64,
    /// `.room`, reverb send 0..1. Rides the hap; a fire loop passes it
    /// as `play_for`'s last arg, which emits it on the `Sfx` event for
    /// the host's wet bus.
    pub room: f64,
    /// `tok` read as a midi note, or −1, rests (`R`/`.`/`_`), samples
    /// (`"bd"`), chords (`"eb4 g4 bb4"`) and bare scale degrees all land
    /// on −1. A cached `music::midi(h.tok)`, every `tok`-rewriting
    /// transform refreshes it (`retok`), so a fire loop tests `h.midi
    /// >= 0` instead of re-parsing.
    pub midi: i64,
    /// Where `tok` sits in the pattern string it came from. `[Tok_at,
    /// tok_end)` as char offsets into [`Pat::spec`], or −1 when the hap
    /// has no source token of its own (the far side of a `stack` of two
    /// different patterns). The host's now-playing glow boxes exactly
    /// this span, and the step grid toggles exactly this step.
    pub tok_at: i64,
    pub tok_end: i64,
}

impl Default for Hap {
    fn default() -> Self {
        Hap {
            t: 0.0,
            len: 0.0,
            tok: String::new(),
            tag: String::new(),
            col: String::new(),
            attack: 0.0,
            decay: 0.0,
            sustain: 0.0,
            release: 0.0,
            room: 0.0,
            midi: -1,
            tok_at: -1,
            tok_end: -1,
        }
    }
}

/// An expanded mini-notation pattern: `haps` laid out over `period`
/// cycles. `music::pat("<0 2 [4 6](3,4,2) 3*2>")` builds one; the
/// methods chain strudel-style (`p.mask("<x@3 ~>").late(0.5)`) and
/// `p.fire(prev, now)` returns the onsets due this frame.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct)]
pub struct Pat {
    pub period: f64,
    pub haps: Vec<Hap>,
    /// The mini-notation (or score) string this pattern expanded from,
    /// the literal a `let bass = pat"…"` binding's grid edits, and what
    /// each hap's `tok_at`/`tok_end` index into. Combinators keep the
    /// receiver's spec; a pattern built any other way has `""`.
    pub spec: String,
    /// The score string a `music::pattern("E5 .25b …")` expanded from,
    /// the same role as `spec` for the note/beat notation, kept apart so
    /// a score never draws as a mini-notation grid. Haps index whichever
    /// is set.
    pub score: String,
}

/// An `image`/`sprite`/`plate` card as a value: `page.ship` hands one
/// to `game::sprite`/`game::tile`, where a typo'd `page.shp` is a
/// compile error instead of a silent no-draw. `name` keeps the raw
/// asset ref, `#frame` tails and all.
// r[impl page.cards]
#[derive(Debug, Clone, Default, PartialEq, LinaStruct)]
pub struct Sprite {
    pub name: String,
}

/// An `audio` card as a value, `page.tune` → `game::sample(page.tune)`.
// r[impl page.cards]
#[derive(Debug, Clone, Default, PartialEq, LinaStruct)]
pub struct Sample {
    pub name: String,
}

/// A `data`/`sheet` card as a value. `data(page.bills.name)` reads it;
/// the handle itself is the card's checked name.
// r[impl page.cards]
#[derive(Debug, Clone, Default, PartialEq, LinaStruct)]
pub struct DataCard {
    pub name: String,
}

/// A `level` card as a value. `level(page.maze.name)` reads it.
// r[impl page.cards]
#[derive(Debug, Clone, Default, PartialEq, LinaStruct)]
pub struct Level {
    pub name: String,
}

/// `sprite.frame(3)` is the `"name#3"` sheet ref, kept inside the
/// handle so `page.deck.frame(i)` animates without rebuilding the
/// string. Anything past the sheet's last frame clamps host-side,
/// same as a mistyped literal ref.
#[native]
#[effects()]
fn frame<'gc>(_ctx: Ctx<'gc>, s: Sprite, i: i64) -> Sprite {
    Sprite {
        name: format!("{}#{}", s.name, i),
    }
}

/// A ZzFX voice. The parameter table `music::synth`/`music::adsr`
/// build, as a named type so the slot mutators (`.freq`, `.slide`,
/// `.noise`, …) and the `music::play*`/`music::sfx` emitters can only
/// ever see a synthesized voice, never a stray float list. `v.params`
/// stays readable. Slots without a named setter are still a number
/// away.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct)]
pub struct Voice {
    /// The 21-slot ZzFX table: `[volume, jitter, freq(Hz), attack(s),
    /// sustain(s), release(s), shape, curve, slide, dslide, pitchJump,
    /// pitchJumpT, repeatT, noise, modulation, crush, echo,
    /// sustainVol, decay, tremolo, filter]`.
    pub params: Vec<f64>,
}

/// One edge-triggered input event; `game::events()` drains the queue.
/// `player` names which entry of [`Input::players`] produced it.
/// 0 (the default) is the local player's devices.
#[derive(Debug, Clone, PartialEq, LinaEnum, serde::Serialize, serde::Deserialize)]
pub enum Ev {
    KeyDown {
        key: Key,
        #[serde(default)]
        player: i64,
    },
    KeyUp {
        key: Key,
        #[serde(default)]
        player: i64,
    },
    MouseMove {
        #[lina_dim("spx→")]
        x: f64,
        #[lina_dim("spx↓")]
        y: f64,
        #[serde(default)]
        player: i64,
    },
    MouseDown {
        #[lina_dim("spx→")]
        x: f64,
        #[lina_dim("spx↓")]
        y: f64,
        button: String,
        #[serde(default)]
        player: i64,
    },
    MouseUp {
        #[lina_dim("spx→")]
        x: f64,
        #[lina_dim("spx↓")]
        y: f64,
        button: String,
        #[serde(default)]
        player: i64,
    },
    // r[impl game.mouse.wheel]
    /// One wheel gesture at the cursor: `x`/`y` the screen point under
    /// it, `dx`/`dy` the deltas already in pixels (the host normalises
    /// `deltaMode`, a line counts 16 and a page 800). What a scroll
    /// means — pan, zoom, cycle — is the game's call.
    Wheel {
        #[lina_dim("spx→")]
        x: f64,
        #[lina_dim("spx↓")]
        y: f64,
        dx: f64,
        dy: f64,
        #[serde(default)]
        player: i64,
    },
    // r[impl game.js.note]
    /// A note a `js` card pushed through its ctx's `emit(card, name,
    /// text)`: `card` the emitting module's name, `name` the note's
    /// topic (a ball landed, a gesture recognized, a tape ended),
    /// `text` the payload — JSON text for structured values.
    JsNote {
        card: String,
        name: String,
        text: String,
        #[serde(default)]
        player: i64,
    },
    // r[impl device.midi.input-event]
    /// One MIDI frame from a connected input port. `bytes` is the
    /// frame as byte-valued ints (the live wire carries the bytes in a
    /// binary feed; this is the in-VM value), `at` the browser's input
    /// timestamp in seconds. `port` is the stable port key.
    Midi {
        port: String,
        bytes: Vec<i64>,
        #[lina_dim("s")]
        at: f64,
        #[serde(default)]
        player: i64,
    },
}

/// One `[[link]]` on the session's page, as the host told us at start,
/// `name` the target, `label` any trailing text, `x`/`y` the link's
/// sheet position — `spx`, host space (the sheet is y-down): convert
/// with `game::to_world` before drawing against world geometry. A
/// present shim draws labelled links as a choice list and bare ones as
/// hotspots; authored games read them for whatever they want.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct GameLink {
    pub name: String,
    pub label: String,
    #[lina_dim("spx→")]
    pub x: f64,
    #[lina_dim("spx↓")]
    pub y: f64,
}

/// Who the host says this user is. Read back through `game::who()`.
/// `id` is a *stable identity*: the browser's public key, from a
/// non-extractable Ed25519 CryptoKey persisted in the `nina-secrets`
/// IndexedDB (host/web/src/secrets.ts). The raw private half never
/// enters JS and can't be exported, so possession *is* the identity,
/// proven to peers via `Endpoint.sign`/`verifySig`. `name` is the
/// presence name (`nina:name`). Durable claims
/// (a username registry, an owned seat lease) key on `id`; liveness
/// keys on the *connection* (`chan::id`), so the same user on two
/// browsers is one identity with two live links.
#[derive(Debug, Clone, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize)]
pub struct GameWho {
    /// Stable user identity, base64url public key, `""` when the host has none.
    pub id: String,
    /// Display name. `""` when the host has none.
    pub name: String,
}

/// What the host knows about this session's surroundings, installed
/// once at start. The linking page's `ctx` payload, this page's
/// `[[links]]`, its book's member names in shelf order and its own
/// name. Programs read it back through `game::context()`/`links()`/
/// `book()`/`page()`/`who()`.
#[derive(Debug, Clone, Default)]
pub struct GameEnv {
    /// The `game::link_ctx` payload, an opaque string (JSON via
    /// `std::parse` keeps it structured).
    pub context: Option<String>,
    /// The page's `[[links]]` with their canvas positions.
    pub links: Vec<GameLink>,
    /// Names of pages claiming the same book, in workspace order.
    pub book: Vec<String>,
    /// This session's page name.
    pub page: String,
    /// `"light"`/`"dark"`, the sheet's theme, so a scene can pick a
    /// palette that sits well on it. Defaults to `"light"`.
    pub theme: String,
    /// The user the host attributes this session to, see [`GameWho`].
    pub who: GameWho,
    /// The session's random seed — installed on the Vm's `Rng` fixture
    /// by [`Game::set_env`], so `float::random`/`int::random`/`choose`/
    /// `shuffle` replay identically on restart and on tape replay.
    /// `None` leaves the stream unseeded (entropy per draw).
    pub seed: Option<u64>,
    /// The declared frame cadence, `game::fps()` reports it until a
    /// `game::set_fps` call overrides, and the host divides its pump
    /// and feeds `dt = 1/fps` to match. `None`/`0` = the host's own
    /// rate (the engine's 60 today).
    pub fps: Option<f64>,
    /// The session's datapack, immutable bulk data the host attached
    /// at start (a `pack` card's parsed content). `game::pack()` reads
    /// it; deliberately outside [`GameSnap`] since a pack can't change
    /// mid-run, it's ROM data, not state.
    pub pack: Option<serde_json::Value>,
    /// What earlier sessions kept with `game::save`, by slot: the text
    /// of the page's `save` cards. `game::load` reads it. Outside
    /// [`GameSnap`] like the pack: a rewind does not undo a save.
    pub saves: std::collections::BTreeMap<String, String>,
}

impl GameEnv {
    /// The env JSON a host hands `gameStartAt` — `{"context", "links":
    /// [{name,label,x,y}…], "book", "page", "theme", "seed", "fps",
    /// "pack", "who": {id,name}}`, every key optional. One parser for
    /// the browser and native tools (a trophy verifier replays with it).
    pub fn from_json(v: &serde_json::Value) -> GameEnv {
        let links = v["links"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|l| GameLink {
                        name: l["name"].as_str().unwrap_or("").into(),
                        label: l["label"].as_str().unwrap_or("").into(),
                        x: l["x"].as_f64().unwrap_or(0.0),
                        y: l["y"].as_f64().unwrap_or(0.0),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let book = v["book"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        GameEnv {
            context: v["context"].as_str().map(String::from),
            links,
            book,
            page: v["page"].as_str().unwrap_or("").into(),
            theme: v["theme"].as_str().unwrap_or("light").into(),
            seed: v["seed"].as_u64(),
            fps: v["fps"].as_f64().filter(|f| *f > 0.0),
            pack: v.get("pack").filter(|p| !p.is_null()).cloned(),
            saves: v["saves"]
                .as_object()
                .map(|m| {
                    m.iter()
                        .filter_map(|(k, t)| t.as_str().map(|t| (k.clone(), t.to_string())))
                        .collect()
                })
                .unwrap_or_default(),
            who: GameWho {
                id: v["who"]["id"].as_str().unwrap_or("").into(),
                name: v["who"]["name"].as_str().unwrap_or("").into(),
            },
        }
    }
}

/// 2D and 3D vectors: std's `Vec2`/`Vec3` (glam's `DVec2`/`DVec3`, f64),
/// one type for game code and std alike. `v.x`/`v.y` fields, infix
/// `+ - * /` (component-wise between vecs, a scalar broadcast on either
/// side), unary `-v`, and `dot`/`len`/`norm`/`dist`/`lerp`/`cross`. A
/// game session has them with no `use` (`host.mim`).
pub use lina::vm::glam::{DVec2 as Vec2, DVec3 as Vec3};

/// sRGB color, channels 0..1. Draw fns take it anywhere a `"#hex"`
/// string goes. `Color::rgb(r,g,b)`, `Color::rgba`, `Color::gray(v)`,
/// `Color::hex("#…")` build one; `.with_alpha`/`.lerp`/`.to_hex` round
/// it out.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, LinaStruct, serde::Serialize, serde::Deserialize,
)]
pub struct Color {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl Color {
    /// 0..1 channels → packed sRGB bytes.
    pub fn rgba8(self) -> [u8; 4] {
        let c = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [c(self.r), c(self.g), c(self.b), c(self.a)]
    }
}

/// An S9 spline through `knots`. A G2-continuous interpolating curve
/// (the `spline` crate, a port of Aurimas Gasiulis's S9,
/// <https://gasiulis.name/new-spline/>). Knots are the whole value,
/// queries re-solve, so a literal or an edited knot list solves
/// identically and stays cheap to splice. `closed` loops the last
/// segment back to knot zero. Pathing is `s.at(t)` over normalized arc
/// length; animation easing is `s.value_at(x)` over knots authored as
/// (input, output) keys.
// r[impl game.spline]
#[derive(Debug, Clone, Default, PartialEq, LinaStruct)]
pub struct Spline {
    /// Knots the curve interpolates, in order.
    pub knots: Vec<Vec2>,
    /// Closed loop, the last segment ends at knot zero.
    pub closed: bool,
}

impl Spline {
    /// Re-solve the S9 curve, none for a degenerate knot list (fewer
    /// than two knots, or two consecutive knots ~coincident).
    fn solved(&self) -> Option<kurbo::Spline> {
        let knots: Vec<kurbo::Point> = self
            .knots
            .iter()
            .map(|k| kurbo::Point::new(k.x, k.y))
            .collect();
        kurbo::Spline::solve(&knots, self.closed)
    }
}

mod col {
    use super::{parse_hex_color, Color};
    use lina::native;
    use lina::vm::Ctx;
    use lina::vm::conversion::Raisable;

    /// `Color::rgb(r, g, b)`. 0..1 channels, opaque.
    #[native]
    #[effects()]
    pub fn rgb<'gc>(_ctx: Ctx<'gc>, r: f64, g: f64, b: f64) -> Color {
        Color { r, g, b, a: 1.0 }
    }

    /// `Color::rgba(r, g, b, a)`. 0..1 channels.
    #[native]
    #[effects()]
    pub fn rgba<'gc>(_ctx: Ctx<'gc>, r: f64, g: f64, b: f64, a: f64) -> Color {
        Color { r, g, b, a }
    }

    /// `Color::gray(v)`, `v` shade of gray, opaque.
    #[native]
    #[effects()]
    pub fn gray<'gc>(_ctx: Ctx<'gc>, v: f64) -> Color {
        Color {
            r: v,
            g: v,
            b: v,
            a: 1.0,
        }
    }

    /// `Color::hex(s)`. `"#rgb"`, `"#rrggbb"`, or `"#rrggbbaa"`. A bad string is
    /// an expected failure, so the sig is honest `str -> Color!`: `!`, `absolve`
    /// or `let c?` all apply.
    #[native]
    #[effects()]
    pub fn hex<'gc>(_ctx: Ctx<'gc>, s: &str) -> Raisable<Color> {
        match parse_hex_color(s) {
            Some([r, g, b, a]) => Raisable::Ok(Color {
                r: r as f64 / 255.0,
                g: g as f64 / 255.0,
                b: b as f64 / 255.0,
                a: a as f64 / 255.0,
            }),
            None => Raisable::Raised(format!("bad hex color {s:?}")),
        }
    }

    /// A literal `"#hex"` is checked at solve time: a good string proves `hex` can't raise
    /// (`Color!` narrows to `Color`), a bad one is a compile error. Computed strings keep
    /// `Color!`. `!`/`?`/`absolve` apply.
    fn valid_hex(args: &[shared::Literal]) -> Result<(), lina::vm::api::LitFault> {
        match args.first() {
            Some(shared::Literal::Str(s)) if parse_hex_color(s).is_none() => {
                Err(lina::vm::api::LitFault::from(format!("bad hex color {s:?}")).arg(0))
            }
            _ => Ok(()),
        }
    }

    lina::vm::inventory::submit! {
        lina::vm::api::NativeValidator {
            path: concat!(module_path!(), "::hex"),
            validate: valid_hex,
        }
    }

    /// `c.with_alpha(a)`, same rgb, new alpha.
    #[native]
    #[effects()]
    pub fn with_alpha<'gc>(_ctx: Ctx<'gc>, c: Color, a: f64) -> Color {
        Color { a, ..c }
    }

    /// `a.lerp(b, t)`, channel-wise blend.
    #[native]
    #[effects()]
    pub fn lerp<'gc>(_ctx: Ctx<'gc>, a: Color, b: Color, t: f64) -> Color {
        let m = |x: f64, y: f64| x + (y - x) * t;
        Color {
            r: m(a.r, b.r),
            g: m(a.g, b.g),
            b: m(a.b, b.b),
            a: m(a.a, b.a),
        }
    }

    /// `c.to_hex()`. `"#rrggbb"`, or `"#rrggbbaa"` when alpha < 1.
    #[native]
    #[effects()]
    pub fn to_hex<'gc>(_ctx: Ctx<'gc>, c: Color) -> String {
        let [r, g, b, a] = c.rgba8();
        if a == 255 {
            format!("#{r:02x}{g:02x}{b:02x}")
        } else {
            format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
        }
    }
}

/// A `fill`/`stroke` argument: `lina_ty` is `None` so the solver passes
/// any value through and conversion happens here. `"#hex"` strings (and
/// bare 6- or 8-digit hex, `"4ec9f5"`),
/// `0xrrggbb` ints, `[r,g,b(,a)]` arrays (0..1 floats or 0..255 bytes),
/// and `Color` instances all work. Anything unparseable draws as
/// no-fill/no-stroke. The old `""` convention.
pub(crate) struct ColorArg(pub(crate) Option<[u8; 4]>);

impl<'gc> lina::vm::conversion::LinaType<'gc> for ColorArg {
    fn lina_ty(_: &lina::vm::Registry) -> Option<lina::vm::Ty> {
        None
    }
    fn from_value(ctx: Ctx<'gc>, v: Val<'gc>) -> Result<Self, lina::vm::conversion::TypeError> {
        Ok(ColorArg(match v {
            // `""` is the old "none"; any other string that is not a hex
            // colour would draw nothing, so it says so (H4).
            // r[impl page.scene.color]
            Val::Str(s) => {
                let c = parse_hex_color(s.as_str());
                if c.is_none() && !s.as_str().is_empty() {
                    ctx.warn(&format!(
                        "`{}` is not a colour, so nothing is painted: write \"#rgb\", \"#rrggbb\", \"rrggbb\", a `Color`, 0xrrggbb or [r, g, b], or null for none",
                        s.as_str()
                    ));
                }
                c
            }
            Val::Int(i) => Some([(i >> 16) as u8, (i >> 8) as u8, i as u8, 255]),
            _ if v.is_seq() => {
                let n = v.seq_len().unwrap_or(0);
                let vals: Vec<f64> = (0..n)
                    .filter_map(|i| v.seq_get(i))
                    .filter_map(as_f64)
                    .collect();
                if vals.len() < 3 {
                    None
                } else {
                    let scale = if vals.iter().any(|v| *v > 1.0) {
                        1.0
                    } else {
                        255.0
                    };
                    let c = |i: usize| (vals[i] * scale).round().clamp(0.0, 255.0) as u8;
                    Some([c(0), c(1), c(2), vals.get(3).map(|_| c(3)).unwrap_or(255)])
                }
            }
            Val::Instance(_) => Color::from_value(ctx, v).ok().map(Color::rgba8),
            _ => None,
        }))
    }
    fn into_value(self, ctx: Ctx<'gc>) -> Val<'gc> {
        match self.0 {
            Some([r, g, b, a]) => Color {
                r: r as f64 / 255.0,
                g: g as f64 / 255.0,
                b: b as f64 / 255.0,
                a: a as f64 / 255.0,
            }
            .into_value(ctx),
            None => Val::Null,
        }
    }
}

/// One or more colors, `lina_ty` is `None` so any shape passes: a
/// lone `"#hex"`/`Color`/`0xrrggbb` or an array mixing all three. Each
/// element converts like [`ColorArg`]; unparseable ones drop out.
struct ColorList(Vec<[u8; 4]>);

impl<'gc> lina::vm::conversion::LinaType<'gc> for ColorList {
    fn lina_ty(_: &lina::vm::Registry) -> Option<lina::vm::Ty> {
        None
    }
    fn from_value(ctx: Ctx<'gc>, v: Val<'gc>) -> Result<Self, lina::vm::conversion::TypeError> {
        let one = |v: Val<'gc>| ColorArg::from_value(ctx, v).ok().and_then(|c| c.0);
        Ok(ColorList(match v.seq_len() {
            // Any sequence shape. `Array`/`IntArray`/`FloatArray` share it.
            Some(n) => (0..n)
                .filter_map(|i| v.seq_get(i))
                .filter_map(one)
                .collect(),
            None => one(v).into_iter().collect(),
        }))
    }
    fn into_value(self, ctx: Ctx<'gc>) -> Val<'gc> {
        Val::Array(
            ctx.new_array(
                self.0
                    .into_iter()
                    .map(|c| ColorArg(Some(c)).into_value(ctx))
                    .collect(),
            ),
        )
    }
}

/// The `page.*` handle check the name-param wrappers share: a bare
/// string passes through (computed refs like `f"{sheet}#{i}"` still
/// work); an instance must be named `want` and carry a `name` str —
/// the card handle's whole shape, checked structurally like the scene
/// walk's `Sprite`-named structs.
// r[impl page.cards]
fn card_ref<'gc>(
    ctx: Ctx<'gc>,
    v: Val<'gc>,
    want: &str,
) -> Result<String, lina::vm::conversion::TypeError> {
    if let Val::Str(s) = v {
        return Ok(s.as_str().to_string());
    }
    let expected = |got: String| lina::vm::conversion::TypeError {
        expected: format!("a str or a {want} card handle"),
        got,
    };
    match ctx.inspect(v) {
        lina::vm::Inspect::Instance {
            type_name, fields, ..
        } => {
            if type_name == want {
                if let Some((_, lina::vm::Inspect::Str(name))) =
                    fields.iter().find(|(k, _)| k == "name")
                {
                    return Ok(name.clone());
                }
            }
            Err(expected(format!("a {type_name}")))
        }
        _ => Err(expected(format!("{v:?}"))),
    }
}

/// `game::sprite`/`tile`'s `name`: a `"ship"`/`"deck#3"` string or a
/// `Sprite` handle (`page.ship`). `lina_ty` is `None` so both pass
/// the solver — anything else is a call-time type error that says what
/// arrived, the same trade `ColorArg` makes for `fill`.
// r[impl page.cards]
pub(crate) struct SpriteRef(pub(crate) String);

impl<'gc> lina::vm::conversion::LinaType<'gc> for SpriteRef {
    fn lina_ty(_: &lina::vm::Registry) -> Option<lina::vm::Ty> {
        None
    }
    fn from_value(
        ctx: Ctx<'gc>,
        v: Val<'gc>,
    ) -> Result<Self, lina::vm::conversion::TypeError> {
        card_ref(ctx, v, "Sprite").map(SpriteRef)
    }
    fn into_value(self, ctx: Ctx<'gc>) -> Val<'gc> {
        Val::Str(ctx.intern(&self.0))
    }
}

/// `game::sample`/`sample_at`'s `name`: a `"bd"` string or a `Sample`
/// handle (`page.tune`). Same pass-anything trade as [`SpriteRef`].
// r[impl page.cards]
struct SampleRef(String);

impl<'gc> lina::vm::conversion::LinaType<'gc> for SampleRef {
    fn lina_ty(_: &lina::vm::Registry) -> Option<lina::vm::Ty> {
        None
    }
    fn from_value(
        ctx: Ctx<'gc>,
        v: Val<'gc>,
    ) -> Result<Self, lina::vm::conversion::TypeError> {
        card_ref(ctx, v, "Sample").map(SampleRef)
    }
    fn into_value(self, ctx: Ctx<'gc>) -> Val<'gc> {
        Val::Str(ctx.intern(&self.0))
    }
}

/// An untyped array of numbers, `lina_ty` is `None` so any list
/// passes and ints coerce to floats (`[0.5, 0.5, 220]` needs no `.0`
/// suffixes, which ZzFX tables never write). Non-numeric entries drop
/// out; a non-array gives an empty list.
struct NumList(Vec<f64>);

impl<'gc> lina::vm::conversion::LinaType<'gc> for NumList {
    fn lina_ty(_: &lina::vm::Registry) -> Option<lina::vm::Ty> {
        None
    }
    fn from_value(_ctx: Ctx<'gc>, v: Val<'gc>) -> Result<Self, lina::vm::conversion::TypeError> {
        Ok(NumList(match v.seq_len() {
            Some(n) => (0..n)
                .filter_map(|i| v.seq_get(i))
                .filter_map(as_f64)
                .collect(),
            None => Vec::new(),
        }))
    }
    fn into_value(self, ctx: Ctx<'gc>) -> Val<'gc> {
        Val::Array(ctx.new_array(self.0.into_iter().map(Val::Float).collect()))
    }
}

/// `v` coerced to a scalar when it's `int`/`float`. Vec ops accept scalar
/// mixes in either position (`v + 1`, `1 - v`).
fn as_f64(v: Val<'_>) -> Option<f64> {
    match v {
        Val::Float(f) => Some(f),
        Val::Int(i) => Some(i as f64),
        _ => None,
    }
}

/// `Spline` methods. The `spline` crate's query surface for games:
/// pathing (`at`/`at_dist`/`tangent`/`closest`/`progress`), drawing
/// (`pts` into `game::path`), and easing (`value_at` on (input, output)
/// knots). Queries re-solve from `knots`. A few dozen µs on a game
/// path, and the value's literal stays just its knots.
// r[impl game.spline.geom]
// r[impl game.spline.ease]
mod spl {
    use super::{Spline, Vec2};
    use lina::native;
    use lina::vm::Ctx;
    use lina::vm::conversion::Raisable;
    use lina::vm::{PxRight, PxDown};

    fn v2(p: kurbo::Point) -> Vec2 {
        Vec2 { x: p.x, y: p.y }
    }

    fn vv(p: kurbo::Vec2) -> Vec2 {
        Vec2 { x: p.x, y: p.y }
    }

    /// `Spline::new(knots, closed)`, solve an S9 spline through the
    /// knots. `closed` joins the last segment back to knot zero. A
    /// degenerate knot list (<2 knots, or two ~coincident neighbors)
    /// raises, so `Spline::new(pts, false)!`, or a hand-built
    /// `Spline { knots, closed }` literal for a curve you want in
    /// source. Only `new` validates: a solved-then-mutated spline that
    /// went degenerate degrades to its first knot instead of raising
    /// mid-frame.
    #[native]
    #[effects()]
    pub fn new<'gc>(_ctx: Ctx<'gc>, knots: Vec<Vec2>, closed: bool) -> Raisable<Spline> {
        let s = Spline { knots, closed };
        match s.solved() {
            Some(_) => Raisable::Ok(s),
            None => Raisable::Raised(if closed {
                "a closed spline needs at least 3 distinct knots".to_string()
            } else {
                "a spline needs at least 2 distinct knots".to_string()
            }),
        }
    }

    /// `s.at(t)`, the point at normalized arc length `t`: `at(0)` is
    /// the first knot, `at(1)` the last (a closed spline returns knot
    /// zero). Constant-speed pathing is `s.at(elapsed * speed /
    /// s.len())`.
    #[native]
    #[effects()]
    pub fn at<'gc>(_ctx: Ctx<'gc>, s: Spline, t: f64) -> Vec2 {
        match s.solved() {
            Some(spl) => v2(spl.at(t)),
            None => s.knots.first().copied().unwrap_or_default(),
        }
    }

    /// `s.at_dist(d)`, the point `d` units of arc length along the
    /// curve, clamped to its ends. Path an entity at fixed speed by
    /// advancing `d` each frame.
    #[native]
    #[effects()]
    pub fn at_dist<'gc>(_ctx: Ctx<'gc>, s: Spline, d: f64) -> Vec2 {
        match s.solved() {
            Some(spl) => {
                let t = if spl.len() > f64::EPSILON {
                    d / spl.len()
                } else {
                    0.0
                };
                v2(spl.at(t))
            }
            None => s.knots.first().copied().unwrap_or_default(),
        }
    }

    /// `s.tangent(t)`, the unit tangent at normalized arc length `t`,
    /// the heading for an entity following the path.
    #[native]
    #[effects()]
    pub fn tangent<'gc>(_ctx: Ctx<'gc>, s: Spline, t: f64) -> Vec2 {
        match s.solved() {
            Some(spl) => vv(spl.tangent(t)),
            None => Vec2 { x: 1.0, y: 0.0 },
        }
    }

    /// `s.len()`, the spline's total arc length.
    #[native]
    #[effects()]
    pub fn len<'gc>(_ctx: Ctx<'gc>, s: Spline) -> f64 {
        s.solved().map(|spl| spl.len()).unwrap_or(0.0)
    }

    /// `s.curvature(t)`, signed curvature at normalized arc length `t`
    /// (turn rate per unit arc; positive bends one way, negative the
    /// other).
    #[native]
    #[effects()]
    pub fn curvature<'gc>(_ctx: Ctx<'gc>, s: Spline, t: f64) -> f64 {
        s.solved().map(|spl| spl.curvature(t)).unwrap_or(0.0)
    }

    /// `s.closest(p)`, the point on the spline nearest `p`.
    #[native]
    #[effects()]
    pub fn closest<'gc>(_ctx: Ctx<'gc>, s: Spline, p: Vec2) -> Vec2 {
        match s.solved() {
            Some(spl) => v2(spl.closest(kurbo::Point::new(p.x, p.y)).0),
            None => s.knots.first().copied().unwrap_or_default(),
        }
    }

    /// `s.progress(p)`, where along the curve `p` is: the normalized
    /// arc length of its closest point, 0 at the first knot, 1 at the
    /// last. For "has the entity passed the halfway mark" checks.
    #[native]
    #[effects()]
    pub fn progress<'gc>(_ctx: Ctx<'gc>, s: Spline, p: Vec2) -> f64 {
        s.solved()
            .map(|spl| spl.closest(kurbo::Point::new(p.x, p.y)).1)
            .unwrap_or(0.0)
    }

    /// `s.pts(n)`, the curve resampled to `n` segments as a list of
    /// `(x, y)` points, what `game::path` draws:
    /// `game::path(s.pts(64), s.closed, "", "#fff", 2.0px)`.
    #[native]
    #[effects()]
    pub fn pts<'gc>(_ctx: Ctx<'gc>, s: Spline, n: i64) -> Vec<(PxRight, PxDown)> {
        let n = (n.clamp(2, 1024)) as usize;
        match s.solved() {
            Some(spl) => (0..=n)
                .map(|i| {
                    let p = spl.at(i as f64 / n as f64);
                    (p.x.into(), p.y.into())
                })
                .collect(),
            None => s
                .knots
                .iter()
                .map(|k| (k.x.into(), k.y.into()))
                .collect(),
        }
    }

    /// `s.value_at(x)` — the y where the curve crosses x: with knots
    /// authored as (input, output) keys — like a bounce or ease-in-out
    /// curve — `value_at(t)` is the eased value at time `t`. Outside
    /// the knot range it clamps to the first/last output. This is the
    /// animation-timing read; `at`/`tangent` are the geometric ones.
    #[native]
    #[effects()]
    pub fn value_at<'gc>(_ctx: Ctx<'gc>, s: Spline, x: f64) -> f64 {
        let Some(spl) = s.solved() else {
            return s.knots.first().map(|k| k.y).unwrap_or(0.0);
        };
        let pts = spl.samples();
        let (Some(first), Some(last)) = (pts.first(), pts.last()) else {
            return 0.0;
        };
        if x <= first.x {
            return first.y;
        }
        if x >= last.x {
            return last.y;
        }
        for seg in pts.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            if (a.x..=b.x).contains(&x) || (b.x..=a.x).contains(&x) {
                let w = b.x - a.x;
                return if w.abs() > f64::EPSILON {
                    a.y + (b.y - a.y) * (x - a.x) / w
                } else {
                    a.y
                };
            }
        }
        last.y
    }
}

/// A hyperbezier spline through `knots`. The same G2-continuous
/// interpolating family as [`Spline`], but built from Raph Levien's
/// hyperbezier pieces (curvature is a 4-parameter function of arc
/// length per span — Euler spiral at bias 1, cusp at 2) rather than
/// S9's Cesàro pieces. Same value contract: knots are the whole
/// value, queries re-solve, `closed` loops back to knot zero.
// r[impl game.hspline]
#[derive(Debug, Clone, Default, PartialEq, LinaStruct)]
pub struct HSpline {
    /// Knots the curve interpolates, in order.
    pub knots: Vec<Vec2>,
    /// Closed loop, the last segment ends at knot zero.
    pub closed: bool,
}

impl HSpline {
    /// Re-solve the hyperbezier curve, none for a degenerate knot
    /// list. Solving is a Newton iteration — a few dozen µs, same
    /// order as S9's tridiagonal solve.
    fn solved(&self) -> Option<kurbo::HSpline> {
        let knots: Vec<kurbo::Point> = self
            .knots
            .iter()
            .map(|k| kurbo::Point::new(k.x, k.y))
            .collect();
        kurbo::HSpline::solve(&knots, self.closed)
    }
}

/// `HSpline` methods — deliberately the same query surface as
/// `Spline`'s (`at`/`at_dist`/`tangent`/`len`/`curvature`/`closest`/
/// `progress`/`pts`/`value_at`), so a page can hold either family and
/// ask identical questions of identical knots.
// r[impl game.hspline.geom]
mod hspl {
    use super::{HSpline, Vec2};
    use lina::native;
    use lina::vm::Ctx;
    use lina::vm::conversion::Raisable;
    use lina::vm::{PxRight, PxDown};

    fn v2(p: kurbo::Point) -> Vec2 {
        Vec2 { x: p.x, y: p.y }
    }

    fn vv(p: kurbo::Vec2) -> Vec2 {
        Vec2 { x: p.x, y: p.y }
    }

    /// `HSpline::new(knots, closed)`, solve a hyperbezier spline
    /// through the knots. Every knot is smooth with auto tangents —
    /// the same input contract as `Spline::new`. Degenerate knot
    /// lists raise identically.
    #[native]
    #[effects()]
    pub fn new<'gc>(_ctx: Ctx<'gc>, knots: Vec<Vec2>, closed: bool) -> Raisable<HSpline> {
        let s = HSpline { knots, closed };
        match s.solved() {
            Some(_) => Raisable::Ok(s),
            None => Raisable::Raised(if closed {
                "a closed spline needs at least 3 distinct knots".to_string()
            } else {
                "a spline needs at least 2 distinct knots".to_string()
            }),
        }
    }

    /// `s.at(t)`, the point at normalized arc length `t`.
    #[native]
    #[effects()]
    pub fn at<'gc>(_ctx: Ctx<'gc>, s: HSpline, t: f64) -> Vec2 {
        match s.solved() {
            Some(spl) => v2(spl.at(t)),
            None => s.knots.first().copied().unwrap_or_default(),
        }
    }

    /// `s.at_dist(d)`, the point `d` units of arc length along the
    /// curve, clamped to its ends.
    #[native]
    #[effects()]
    pub fn at_dist<'gc>(_ctx: Ctx<'gc>, s: HSpline, d: f64) -> Vec2 {
        match s.solved() {
            Some(spl) => {
                let t = if spl.len() > f64::EPSILON {
                    d / spl.len()
                } else {
                    0.0
                };
                v2(spl.at(t))
            }
            None => s.knots.first().copied().unwrap_or_default(),
        }
    }

    /// `s.tangent(t)`, the unit tangent at normalized arc length `t`.
    #[native]
    #[effects()]
    pub fn tangent<'gc>(_ctx: Ctx<'gc>, s: HSpline, t: f64) -> Vec2 {
        match s.solved() {
            Some(spl) => vv(spl.tangent(t)),
            None => Vec2 { x: 1.0, y: 0.0 },
        }
    }

    /// `s.len()`, the spline's total arc length.
    #[native]
    #[effects()]
    pub fn len<'gc>(_ctx: Ctx<'gc>, s: HSpline) -> f64 {
        s.solved().map(|spl| spl.len()).unwrap_or(0.0)
    }

    /// `s.curvature(t)`, signed curvature at normalized arc length
    /// `t` — exact solver values at segment boundaries, the cubic
    /// approximation's own elsewhere. The number a curvature comb
    /// draws.
    #[native]
    #[effects()]
    pub fn curvature<'gc>(_ctx: Ctx<'gc>, s: HSpline, t: f64) -> f64 {
        s.solved().map(|spl| spl.curvature(t)).unwrap_or(0.0)
    }

    /// `s.closest(p)`, the point on the spline nearest `p`.
    #[native]
    #[effects()]
    pub fn closest<'gc>(_ctx: Ctx<'gc>, s: HSpline, p: Vec2) -> Vec2 {
        match s.solved() {
            Some(spl) => v2(spl.closest(kurbo::Point::new(p.x, p.y)).0),
            None => s.knots.first().copied().unwrap_or_default(),
        }
    }

    /// `s.progress(p)`, the normalized arc length of the point on the
    /// spline nearest `p`.
    #[native]
    #[effects()]
    pub fn progress<'gc>(_ctx: Ctx<'gc>, s: HSpline, p: Vec2) -> f64 {
        s.solved()
            .map(|spl| spl.closest(kurbo::Point::new(p.x, p.y)).1)
            .unwrap_or(0.0)
    }

    /// `s.pts(n)`, the curve resampled to `n` segments as `(x, y)`
    /// points for `game::path`.
    #[native]
    #[effects()]
    pub fn pts<'gc>(_ctx: Ctx<'gc>, s: HSpline, n: i64) -> Vec<(PxRight, PxDown)> {
        let n = (n.clamp(2, 1024)) as usize;
        match s.solved() {
            Some(spl) => (0..=n)
                .map(|i| {
                    let p = spl.at(i as f64 / n as f64);
                    (p.x.into(), p.y.into())
                })
                .collect(),
            None => s
                .knots
                .iter()
                .map(|k| (k.x.into(), k.y.into()))
                .collect(),
        }
    }

    /// `s.value_at(x)` — the y where the curve crosses x, for knots
    /// authored as (input, output) easing keys. Clamps outside the
    /// knot range.
    #[native]
    #[effects()]
    pub fn value_at<'gc>(_ctx: Ctx<'gc>, s: HSpline, x: f64) -> f64 {
        let Some(spl) = s.solved() else {
            return s.knots.first().map(|k| k.y).unwrap_or(0.0);
        };
        const N: usize = 128;
        let pts: Vec<kurbo::Point> = (0..=N).map(|i| spl.at(i as f64 / N as f64)).collect();
        let (Some(first), Some(last)) = (pts.first(), pts.last()) else {
            return 0.0;
        };
        if x <= first.x {
            return first.y;
        }
        if x >= last.x {
            return last.y;
        }
        for seg in pts.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            if (a.x..=b.x).contains(&x) || (b.x..=a.x).contains(&x) {
                let w = b.x - a.x;
                return if w.abs() > f64::EPSILON {
                    a.y + (b.y - a.y) * (x - a.x) / w
                } else {
                    a.y
                };
            }
        }
        last.y
    }
}

/// Host↔game channel for one [`Game`]. Fixtures are `NEEDS_TRACE = false`,
/// so everything in here is plain Rust data. Input/events go in before the
/// frame runs, prims come out after it yields.
#[derive(Default)]
struct GameIo {
    input: RefCell<Input>,
    events: RefCell<VecDeque<Ev>>,
    /// This frame's scene: every draw call in call order, both tracks
    /// (`SceneBuf`). Drained to the flat wire list once per frame.
    scene: RefCell<SceneBuf>,
    /// Surroundings installed at start, see [`GameEnv`].
    env: RefCell<GameEnv>,
    /// One-shot effects emitted this frame, cleared by [`Game::feed`]
    /// so a host that never drains still can't leak them across frames.
    out: RefCell<Vec<GameOut>>,
    /// `music::setcpm`'s tempo, cycles per minute; 0 = unset (the
    /// `cpm()` getter then reports strudel's 30 cpm default).
    cpm: Cell<f64>,
    /// `game::set_fps`'s declared cadence — 0 = unset (the env's `fps`
    /// declaration or the host's own rate applies).
    fps: Cell<f64>,
    /// This session's rank in the sorted author set, what
    /// `game::player()` reports. 0 solo; a `Rollback` pins it so a
    /// lockstep game can name its own `players[i]` deterministically
    /// (`local` flags can't be shared state, they differ per peer).
    player_idx: Cell<i64>,
    yielded: Cell<bool>,
    quit: Cell<bool>,
    /// Host-fed bot plays `game::bot_take` drains: side → queued
    /// `[h, x, y]` moves. Rides `GameSnap` so a search branch keeps
    /// its own feed (a sim may consume a queued move in its own
    /// timeline; the restore puts it back).
    bot_moves: RefCell<BTreeMap<i64, VecDeque<[f64; 3]>>>,
    /// Sides `game::bot_take` answers as a puppet (queued move or
    /// `[-1]` idle) rather than `[-2]` "run your own AI".
    bot_puppet: RefCell<BTreeSet<i64>>,
    /// Run headless: `push`/`push_walked` drop the prims and
    /// `draw`/`draw_in` skip the scene walk outright, and
    /// `game::nodrawing()` reports it so shared loops skip the draw
    /// call itself. Opt-in for headless/state-search hosts.
    nodraw: Cell<bool>,
    /// Record prims even under `nodraw`, `push` still fills the
    /// buffer (cheap structs) while the scene walk stays skipped.
    /// Search hosts drain them as observations for a learned policy.
    primcap: Cell<bool>,
    /// `game::watch(name, v)` stashes: a live handle per name the host
    /// inspects on demand (`Game::watch`). The stash follows the
    /// object, so a kit that re-watches its world each tick keeps the
    /// channel pointing at the current one — the headless answer to
    /// "what is the world doing" when no prims exist.
    watches: RefCell<BTreeMap<String, lina::vm::Stashed>>,
    /// `game::fastruns()` reports it: block runs get enough fuel to
    /// finish in the step they started — blocks answer at once. A
    /// headless/sim host pairs it with a lifted op budget (`Game::
    /// set_fastruns`, `Game::set_op_budget`).
    fastruns: Cell<bool>,
    /// `game::push_tf`'s open brackets — `prims` indices of `Tf` heads
    /// whose `n` a matching `pop_tf` (or frame drain, for a bracket
    /// left open) still has to write. `None` for a bracket pushed
    /// under `nodraw` where no head prim exists to patch.
    tf_stack: RefCell<Vec<Option<usize>>>,
    /// The frame inspector is open: each scene node records the source
    /// location of the call that made it (off by default: the hot path
    /// pays one flag test per prim).
    inspect: Cell<bool>,
    /// Open `push_alpha` layers, as `tf_stack` (H4).
    layer_stack: RefCell<Vec<Option<usize>>>,
}

fn io<'gc>(ctx: Ctx<'gc>) -> &'gc GameIo {
    ctx.fixture::<GameIo>()
}

/// `crate::squish` pushes its deformed-mesh prims into the same buffer
/// the `game` natives draw through.
#[cfg(feature = "squish")]
pub(crate) fn push_prim(ctx: Ctx, prim: DrawPrim) {
    push(ctx, prim);
}

// ── Session-side fixture access ─────────────────────────────────────────
//
// `crate::Session` (the step debugger) reaches the same `GameIo` fixture
// `Game` pokes through these. Free fns so `GameIo` stays private to this
// module. Unlike `Game::feed`, `session_feed` does *not* clear `out`: the
// debugger drains effects via `session_take_out` on its own schedule.

/// Set the input snapshot `game::input()` returns and append `events` to
/// the `game::events()` queue.
pub(crate) fn session_feed(vm: &lina::Vm, input: Input, events: Vec<Ev>) {
    let io = vm.fixture::<GameIo>();
    *io.input.borrow_mut() = input;
    io.events.borrow_mut().extend(events);
}

/// Prims buffered since the last `session_take_prims`. Peek, no drain.
pub(crate) fn session_prims(vm: &lina::Vm) -> Vec<DrawPrim> {
    vm.fixture::<GameIo>().scene.borrow().lower()
}

/// Drain the prim buffer.
pub(crate) fn session_take_prims(vm: &lina::Vm) -> Vec<DrawPrim> {
    let io = vm.fixture::<GameIo>();
    close_tfs(&io);
    let prims = io.scene.borrow_mut().drain();
    prims
}

/// One entry of a frame's scene (the scene merge, step 1): a prim, a
/// bracket opening (`push_tf`, `push_alpha`), or the close of the
/// opening at node index `.0`. Brackets are nodes, not patched heads, so
/// both tracks' calls land in one list in call order and the head's
/// `n` is counted once, at the drain.
#[derive(Debug, Clone)]
pub(crate) enum Node {
    Prim(DrawPrim),
    Open(Open),
    Close(usize),
}

/// What a bracket opens.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Open {
    Tf([f64; 6]),
    Layer(f64),
}

/// A frame's scene, held in Rust (never on the VM heap). `nodes` keeps
/// its capacity across frames: `drain` lowers and clears it, so after
/// the first frame a push allocates nothing.
// r[impl page.scene.buffer]
#[derive(Debug, Default)]
pub(crate) struct SceneBuf {
    nodes: Vec<Node>,
    /// The drain's open brackets, (node index, output index); kept for
    /// its capacity.
    heads: Vec<(usize, usize)>,
    /// `.on(key)` hit keys by node index (the scene merge, step 2).
    keys: Vec<(usize, Box<str>)>,
    /// A `Poke` was pushed this frame (by `.on`, `game::poke` or an
    /// `Img::Poke`): the drain then collects the frame's hit regions.
    pokes: bool,
    /// The last drained frame's hit regions, `[x0, y0, x1, y1]` in game
    /// coords with their keys, in draw order: what `game::hit` reads.
    hits: Vec<([f64; 4], String)>,
    /// While the inspector is open: (node index, call site) per node.
    srcs: Vec<(usize, shared::Location)>,
    /// The last drained frame's call sites, parallel to its prims.
    last_srcs: Vec<Option<shared::Location>>,
}

impl SceneBuf {
    fn push(&mut self, p: DrawPrim) {
        self.pokes |= matches!(p, DrawPrim::Poke { .. });
        self.nodes.push(Node::Prim(p));
    }
    fn extend(&mut self, ps: impl IntoIterator<Item = DrawPrim>) {
        for p in ps {
            self.push(p);
        }
    }
    /// Key the latest prim of this frame for hit tests (`game::on`);
    /// with no prim drawn yet it does nothing.
    fn key_last(&mut self, key: &str) {
        if let Some(node) = self.nodes.iter().rposition(|n| matches!(n, Node::Prim(_))) {
            self.keys.push((node, key.into()));
            self.pokes = true;
        }
    }
    /// Open a bracket; answers its node index for the matching close.
    fn open(&mut self, o: Open) -> usize {
        self.nodes.push(Node::Open(o));
        self.nodes.len() - 1
    }
    fn close(&mut self, open: usize) {
        self.nodes.push(Node::Close(open));
    }
    fn clear(&mut self) {
        self.nodes.clear();
    }
    /// The flat wire list: each opening becomes its `Tf`/`Layer` head
    /// with `n` = the prims up to its close (or the frame's end). The
    /// one lowering pass; `nodes` empties and keeps its capacity.
    fn drain(&mut self) -> Vec<DrawPrim> {
        let mut out = Vec::with_capacity(self.nodes.len());
        let mut heads = std::mem::take(&mut self.heads);
        fn set_n(p: &mut DrawPrim, covered: usize) {
            if let DrawPrim::Tf { n, .. } | DrawPrim::Layer { n, .. } = p {
                *n = covered;
            }
        }
        // keyed nodes in node order (a handle may be keyed after later draws)
        let mut keys = std::mem::take(&mut self.keys);
        keys.sort_by_key(|(n, _)| *n);
        let mut kp = 0;
        // the inspector's call sites, one per output prim (off: no work)
        let track = !self.srcs.is_empty();
        let srcs = std::mem::take(&mut self.srcs);
        let mut srcs_out: Vec<Option<shared::Location>> = Vec::new();
        let mut sp = 0;
        for (i, node) in self.nodes.drain(..).enumerate() {
            let loc = if track {
                while sp < srcs.len() && srcs[sp].0 < i {
                    sp += 1;
                }
                srcs.get(sp).filter(|(n, _)| *n == i).map(|(_, l)| *l)
            } else {
                None
            };
            if track && !matches!(node, Node::Close(_)) {
                srcs_out.push(loc);
            }
            match node {
                Node::Prim(p) => {
                    out.push(p);
                    // `.on(key)`: the same `Poke` an `Img::Poke` makes,
                    // right after the node, over the node's own bounds
                    while kp < keys.len() && keys[kp].0 == i {
                        let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
                        crate::prim_grow(&mut b, out.last().unwrap(), &[1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
                        if b[0] <= b[2] && b[1] <= b[3] {
                            let on = std::mem::take(&mut keys[kp].1).into_string();
                            out.push(DrawPrim::Poke { x: b[0], y: b[1], w: b[2] - b[0], h: b[3] - b[1], on, n: 0 });
                            if track {
                                srcs_out.push(loc);
                            }
                        }
                        kp += 1;
                    }
                }
                Node::Open(o) => {
                    heads.push((i, out.len()));
                    out.push(match o {
                        Open::Tf(m) => DrawPrim::Tf { m, n: 0 },
                        Open::Layer(alpha) => DrawPrim::Layer { alpha, n: 0 },
                    });
                }
                Node::Close(open) => {
                    if let Some(k) = heads.iter().rposition(|(node, _)| *node == open) {
                        let (_, head) = heads.remove(k);
                        let covered = out.len() - head - 1;
                        set_n(&mut out[head], covered);
                    }
                }
            }
        }
        // a bracket still open at the frame's end covers the rest
        let len = out.len();
        for (_, head) in heads.drain(..) {
            set_n(&mut out[head], len - head - 1);
        }
        self.heads = heads;
        keys.clear();
        self.keys = keys;
        self.last_srcs = srcs_out;
        // the frame's hit regions, through the brackets that cover them;
        // a frame with no region keeps this pass off the hot path
        self.hits.clear();
        if std::mem::take(&mut self.pokes) {
            collect_hits(&out, &mut self.hits);
        }
        out
    }
    /// [`drain`] without emptying (a peek for the step debugger).
    fn lower(&self) -> Vec<DrawPrim> {
        let mut copy = SceneBuf { nodes: self.nodes.clone(), keys: self.keys.clone(), pokes: self.pokes, ..SceneBuf::default() };
        copy.drain()
    }
}

/// The `Poke` regions of a lowered frame as axis-aligned boxes in game
/// coords, each through the `Tf` brackets that cover it, in draw order.
fn collect_hits(out: &[DrawPrim], hits: &mut Vec<([f64; 4], String)>) {
    let mut tfs: Vec<(usize, [f64; 6])> = Vec::new();
    for (i, p) in out.iter().enumerate() {
        while tfs.last().is_some_and(|(end, _)| i >= *end) {
            tfs.pop();
        }
        let cur = tfs.last().map(|(_, m)| *m).unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        match p {
            DrawPrim::Tf { m, n } => tfs.push((i + n + 1, crate::mat_mul(cur, *m))),
            DrawPrim::Poke { x, y, w, h, on, .. } if !on.is_empty() => {
                let pt = |px: f64, py: f64| (cur[0] * px + cur[2] * py + cur[4], cur[1] * px + cur[3] * py + cur[5]);
                let cs = [pt(*x, *y), pt(x + w, *y), pt(*x, y + h), pt(x + w, y + h)];
                let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
                for (cx, cy) in cs {
                    b = [b[0].min(cx), b[1].min(cy), b[2].max(cx), b[3].max(cy)];
                }
                hits.push((b, on.clone()));
            }
            _ => {}
        }
    }
}

/// Drain the one-shot effects buffer.
pub(crate) fn session_take_out(vm: &lina::Vm) -> Vec<GameOut> {
    std::mem::take(&mut *vm.fixture::<GameIo>().out.borrow_mut())
}

/// Whether `game::yield_frame()` has fired since `session_clear_yield`.
pub(crate) fn session_yielded(vm: &lina::Vm) -> bool {
    vm.fixture::<GameIo>().yielded.get()
}

/// Clear the yield flag. `Session::step_frame` does this before stepping.
pub(crate) fn session_clear_yield(vm: &lina::Vm) {
    vm.fixture::<GameIo>().yielded.set(false);
}

/// Set the flag `game::quitting()` reports.
pub(crate) fn session_request_quit(vm: &lina::Vm) {
    vm.fixture::<GameIo>().quit.set(true);
}

fn push(ctx: Ctx, prim: DrawPrim) {
    let io = io(ctx);
    if io.nodraw.get() && !io.primcap.get() {
        return;
    }
    let mut scene = io.scene.borrow_mut();
    scene.push(prim);
    if io.inspect.get() {
        note_src(ctx, &mut scene);
    }
}

/// The frame inspector: remember the call site of the node just pushed.
// r[impl page.scene.inspect]
fn note_src(ctx: Ctx, scene: &mut SceneBuf) {
    if let Some(loc) = ctx.fixture::<lina::vm::fixtures::DebugInfo>().top_loc() {
        let i = scene.nodes.len() - 1;
        scene.srcs.push((i, loc));
    }
}


/// One `host::portal_*` placement as the host's fx.
fn emit_portal(ctx: Ctx, name: &str, [x, y, w, h]: [f64; 4], anchor: crate::PortalAnchor, mode: &str) {
    let mode = if mode == "readonly" { crate::PortalMode::Readonly } else { crate::PortalMode::Interactive };
    emit(ctx, GameOut::Portal { name: name.into(), x, y, w, h, anchor, mode });
}

/// Push a one-shot effect from another module (`scene::pose`).
pub(crate) fn emit_out(ctx: Ctx, o: GameOut) {
    emit(ctx, o);
}

fn emit(ctx: Ctx, mut o: GameOut) {
    // zzfx's biquad uses `2·|filter|` as the corner, past ~9kHz at
    // 44.1kHz the coefficient `w` exceeds π and the filter explodes
    // (±∞ samples = loud screech). Clamp so a high `cutoff:` draw can
    // never take the host's audio out.
    if let GameOut::Sfx { params, .. } = &mut o {
        if let Some(f) = params.get_mut(20) {
            *f = f.clamp(-9_000.0, 9_000.0);
        }
    }
    io(ctx).out.borrow_mut().push(o);
}

fn stroke_of(c: Option<[u8; 4]>, w: f64) -> Option<([u8; 4], f64)> {
    Some((c?, if w > 0.0 { w } else { 1.0 }))
}

/// `input()`. The frame's input snapshot: keys held, pad buttons, touches.
/// `input().players[i]` is player i's surface, `players[0]` the local
/// devices, the same state the top-level fields report.
#[native]
#[effects(doc)]
fn input<'gc>(ctx: Ctx<'gc>) -> Input {
    io(ctx).input.borrow().clone()
}

/// `player_count()`, how many players the host fed this frame
/// (`input().players.len()`; ≥1 whenever a `players` array was sent or
/// synthesized). A 1-player game can ignore it; a same-screen
/// multiplayer game reads `input().players[i]` per side.
#[native]
#[effects(doc)]
fn player_count<'gc>(ctx: Ctx<'gc>) -> i64 {
    io(ctx).input.borrow().players.len() as i64
}

/// `player()`, *this* session's index in `input().players`, its rank
/// in the sorted author set. 0 solo and on feeds where the host didn't
/// rank anyone; a `Rollback` session pins it at start so a lockstep
/// game can address its own `players[i]` on every peer the same way.
#[native]
#[effects(doc)]
fn player<'gc>(ctx: Ctx<'gc>) -> i64 {
    io(ctx).player_idx.get()
}

/// `game::to_world(x, y)` — cross the screen/world seam: a point the
/// host measured (`spx→`/`spx↓`: `ev.x`/`ev.y` on a mouse event,
/// `input().mouse_x`, a `Touch`'s `x`/`y`, a `GameLink`'s sheet
/// position) becomes the `(wpx→, wpx↓)` pair world geometry uses —
/// draw calls take unspecified `px→`/`px↓`, so the pair flows to them
/// without ceremony. Both spaces are y-down, and the host lands
/// pointer input in field coords already; this names the boundary so
/// a raw host point can't slip into world math unconverted — and if a
/// host ever ships its own convention (viewport-local, say), the
/// conversion lives here and only here.
#[native]
#[effects()]
fn to_world<'gc>(_ctx: Ctx<'gc>, x: SpxRight, y: SpxDown) -> (WpxRight, WpxDown) {
    (WpxRight(x.0), WpxDown(y.0))
}

/// `game::to_screen(x, y)` — the seam the other way: world coords
/// (`wpx→`/`wpx↓`) into the host's `spx` space, for values about to be
/// compared against `host::view_w()`/`host::view_h()` or handed to a
/// screen-space host payload.
#[native]
#[effects()]
fn to_screen<'gc>(_ctx: Ctx<'gc>, x: WpxRight, y: WpxDown) -> (SpxRight, SpxDown) {
    (SpxRight(x.0), SpxDown(y.0))
}

// r[impl tape.keys]
/// `game::keys("right@5 up@2")`. A hand-written input tape: one held-key
/// list per frame, in the music mini-notation. A sequence is serial
/// (`right@5 up@2` is five frames of right then two of up), a stack is
/// parallel (`[up,right]@2` holds both), `~` is nothing held, `<a b>`
/// alternates by cycle. Weights read as frame counts whenever they
/// can. The frame rate is the finest the step boundaries need. Feed the
/// frames to a bot, a test, or a `// tape` card's `keys:` line. A bad
/// literal is a compile error; a computed one warns and yields no frames.
#[native]
#[effects()]
fn keys<'gc>(ctx: Ctx<'gc>, spec: &str) -> Vec<Vec<Key>> {
    match crate::pat::keys_frames(spec) {
        Ok((_, frames)) => frames
            .into_iter()
            .map(|f| f.iter().map(|k| Key::from_dom(k)).collect())
            .collect(),
        Err(e) => {
            ctx.warn(&format!("keys: {e} — no frames"));
            Vec::new()
        }
    }
}

/// `keys"right@5 up@2"`. The tagged-literal spelling of [`keys`], in
/// the prelude (the parser lowers `keys"…"` to `__lit_keys("…")`).
#[native]
#[effects()]
fn __lit_keys<'gc>(ctx: Ctx<'gc>, spec: &str) -> Vec<Vec<Key>> {
    keys(ctx, spec)
}

/// `keys` literals are checked like patterns: a parse error points into
/// the string, and steps too fine to be frames are refused up front.
fn valid_keys(args: &[shared::Literal]) -> Result<(), lina::vm::api::LitFault> {
    let Some(shared::Literal::Str(s)) = args.first() else {
        return Ok(());
    };
    crate::pat::expand_str_at(s)
        .map_err(|(msg, at)| lina::vm::api::LitFault::in_str(msg, 0, s, at))?;
    crate::pat::keys_frames(s)
        .map(|_| ())
        .map_err(|msg| lina::vm::api::LitFault::from(msg))
}
lina::vm::inventory::submit! {
    lina::vm::api::NativeValidator {
        path: concat!(module_path!(), "::keys"),
        validate: valid_keys,
    }
}
lina::vm::inventory::submit! {
    lina::vm::api::NativeValidator {
        path: concat!(module_path!(), "::__lit_keys"),
        validate: valid_keys,
    }
}

/// `events()`. The `Ev` list since the last tick (drains it): key/button presses,
/// releases, taps. A `tick` that reads it sees each event once.
#[native]
#[effects(doc)]
fn events<'gc>(ctx: Ctx<'gc>) -> Vec<Ev> {
    io(ctx).events.borrow_mut().drain(..).collect()
}

/// `bot_puppet(side)`, whether `bot_take` drives this side: `true`
/// means queued host plays execute and an empty queue idles; `false`
/// means the game should run its own opponent logic for it.
#[native]
#[effects(doc)]
fn bot_puppet<'gc>(ctx: Ctx<'gc>, side: f64) -> bool {
    io(ctx).bot_puppet.borrow().contains(&(side as i64))
}

/// `bot_take(side)`. One host-driven move for a puppeted side:
/// `[h, x, y]` to play, `[-1]` when puppeted but idle, `[-2]` when
/// the side is not a puppet (fall back to the game's own AI). Drains
/// a queue entry per call.
#[native]
#[effects(doc)]
fn bot_take<'gc>(ctx: Ctx<'gc>, side: f64) -> Vec<f64> {
    let io = io(ctx);
    if !io.bot_puppet.borrow().contains(&(side as i64)) {
        return vec![-2.0];
    }
    io.bot_moves
        .borrow_mut()
        .get_mut(&(side as i64))
        .and_then(|q| q.pop_front())
        .map(|t| t.to_vec())
        .unwrap_or_else(|| vec![-1.0])
}

/// `rect(x, y, w, h, fill, stroke, sw)`. Draw a `w`×`h` rectangle
/// whose top-left corner is `(x, y)` — y runs down, so the box covers
/// `[y, y + h]` below it. `fill`/`stroke` take `"#f80"`/`"#ff8800"`, a `Color`,
/// `0xff8800` or `[r, g, b, a]`; pass `null` to skip. A colour name
/// (`"red"`) is not a colour: it draws nothing and warns.
#[native]
#[effects(doc)]
#[allow(clippy::too_many_arguments)] // mirrors the mimas signature
fn rect<'gc>(ctx: Ctx<'gc>, x: PxRight, y: PxDown, w: Px, h: Px, fill: ColorArg, stroke: ColorArg, sw: Px) {
    push(
        ctx,
        DrawPrim::Rect {
            x: x.0,
            y: y.0,
            w: w.0,
            h: h.0,
            fill: fill.0,
            stroke: stroke_of(stroke.0, sw.0),
            hatch: None,
        },
    );
}

/// `ellipse(x, y, w, h, fill, stroke, sw)`. Draw an ellipse inside the
/// `w`×`h` box whose top-left corner is `(x, y)`. A circle is
/// `w == h`.
#[native]
#[effects(doc)]
fn ellipse<'gc>(
    ctx: Ctx<'gc>,
    x: PxRight,
    y: PxDown,
    w: Px,
    h: Px,
    fill: ColorArg,
    stroke: ColorArg,
    sw: Px,
) {
    push(
        ctx,
        DrawPrim::Ellipse {
            x: x.0,
            y: y.0,
            w: w.0,
            h: h.0,
            fill: fill.0,
            stroke: stroke_of(stroke.0, sw.0),
            hatch: None,
        },
    );
}

/// `line(x, y, x2, y2, stroke, sw)`. Draw a segment from `(x, y)` to `(x2, y2)`.
#[native]
#[effects(doc)]
fn line<'gc>(ctx: Ctx<'gc>, x: PxRight, y: PxDown, x2: PxRight, y2: PxDown, stroke: ColorArg, sw: Px) {
    push(
        ctx,
        DrawPrim::Line {
            x: x.0,
            y: y.0,
            x2: x2.0,
            y2: y2.0,
            stroke: stroke_of(stroke.0, sw.0),
            dash: None,
            head: 0.0,
        },
    );
}

/// `arrow(x, y, x2, y2, stroke, sw, head)`. A segment like `line` with an
/// arrowhead `head` long at `(x2, y2)`.
#[native]
#[effects(doc)]
fn arrow<'gc>(ctx: Ctx<'gc>, x: PxRight, y: PxDown, x2: PxRight, y2: PxDown, stroke: ColorArg, sw: Px, head: Px) {
    push(
        ctx,
        DrawPrim::Line {
            x: x.0,
            y: y.0,
            x2: x2.0,
            y2: y2.0,
            stroke: stroke_of(stroke.0, sw.0),
            dash: None,
            head: head.0,
        },
    );
}

/// `points` is a `[(x, y),…]` list of `(px→, px↑)` tuples; `closed` draws a polygon.
// r[impl game.coords]
#[native]
#[effects(doc)]
fn path<'gc>(
    ctx: Ctx<'gc>,
    points: Vec<(PxRight, PxDown)>,
    closed: bool,
    fill: ColorArg,
    stroke: ColorArg,
    sw: Px,
) {
    let points = points.into_iter().map(|(x, y)| (x.0, y.0)).collect();
    push(
        ctx,
        DrawPrim::Path {
            points,
            closed,
            fill: fill.0,
            stroke: stroke_of(stroke.0, sw.0),
            dash: None,
            hatch: None,
        },
    );
}

/// `dashed(points, stroke, sw, dash, gap, closed?)`. A `path` stroked
/// `dash` on, `gap` off (a `gap` ≤ 0 repeats `dash`), unfilled: the
/// immediate form of `Img::Dashed`, the same prim the scene walk makes.
// r[impl page.scene.dashed]
#[native]
#[effects(doc)]
#[allow(clippy::too_many_arguments)] // mirrors the mimas signature
fn dashed<'gc>(
    ctx: Ctx<'gc>,
    points: Vec<(PxRight, PxDown)>,
    stroke: ColorArg,
    sw: Px,
    dash: Px,
    gap: Px,
    closed: Option<bool>,
) {
    let points = points.into_iter().map(|(x, y)| (x.0, y.0)).collect();
    push(
        ctx,
        DrawPrim::Path {
            points,
            closed: closed.unwrap_or(false),
            fill: None,
            stroke: stroke_of(stroke.0, sw.0),
            dash: (dash.0 > 0.0).then_some((dash.0, if gap.0 > 0.0 { gap.0 } else { dash.0 })),
            hatch: None,
        },
    );
}

/// `game::on(key)`: key the shape just drawn for hit tests. After
/// `game::rect(…)`, `game::on("start")` makes that rect answer to
/// `"start"`: `game::hit` finds it, and it becomes the same `Poke` region
/// an `Img::Poke` makes, over the rect's own bounds. It keys the latest
/// prim of the frame; before any draw, or headless, it does nothing.
/// (Not `.on` on a returned handle: making `game::rect` return a value
/// breaks every block that ends in a draw call, such as `rival-run`'s.)
// r[impl page.scene.on]
#[native]
#[effects(doc)]
fn on<'gc>(ctx: Ctx<'gc>, key: KeyArg) {
    let io = io(ctx);
    if io.nodraw.get() && !io.primcap.get() {
        return;
    }
    io.scene.borrow_mut().key_last(&key.0);
}

/// A hit key: a `str`, or an `int` (a piano's midi number, a grid cell
/// index), kept as its decimal text so `game::hit` and `game::hit_int`
/// read the same regions. `lina_ty` is `None`, as `ColorArg`'s.
pub(crate) struct KeyArg(String);

impl<'gc> lina::vm::conversion::LinaType<'gc> for KeyArg {
    fn lina_ty(_: &lina::vm::Registry) -> Option<lina::vm::Ty> {
        None
    }
    fn from_value(_ctx: Ctx<'gc>, v: Val<'gc>) -> Result<Self, lina::vm::conversion::TypeError> {
        Ok(KeyArg(match v {
            Val::Str(s) => s.as_str().to_string(),
            Val::Int(i) => i.to_string(),
            _ => String::new(),
        }))
    }
    fn into_value(self, ctx: Ctx<'gc>) -> Val<'gc> {
        Val::Str(ctx.intern(&self.0))
    }
}

/// `game::hit_int(x, y)`: [`hit`] for a region keyed with an `int`
/// (`game::on(m)`), answering that `int`; `null` when no region is
/// there or its key is not a whole number.
// r[impl page.scene.hit]
#[native]
#[effects(doc)]
fn hit_int<'gc>(ctx: Ctx<'gc>, x: PxRight, y: PxDown) -> Option<i64> {
    let scene = io(ctx).scene.borrow();
    scene
        .hits
        .iter()
        .rev()
        .find(|(b, _)| x.0 >= b[0] && x.0 <= b[2] && y.0 >= b[1] && y.0 <= b[3])
        .and_then(|(_, k)| k.parse().ok())
}

/// `game::hit(x, y)`: the key of the region under game point `(x, y)` in
/// the last drawn frame (what the player saw), from either track: a node
/// keyed with `.on`, a `game::poke`, an `Img::Poke`. Last match wins, as
/// the host's `Poke` hit test does. `null` when no region is there.
// r[impl page.scene.hit]
#[native]
#[effects(doc)]
fn hit<'gc>(ctx: Ctx<'gc>, x: PxRight, y: PxDown) -> Option<String> {
    let scene = io(ctx).scene.borrow();
    scene
        .hits
        .iter()
        .rev()
        .find(|(b, _)| x.0 >= b[0] && x.0 <= b[2] && y.0 >= b[1] && y.0 <= b[3])
        .map(|(_, k)| k.clone())
}

/// `poke(id, x, y, w, h)`. A hit region, not a shape: the `w`×`h` rect at
/// `(x, y)` answers to `id`, the same `Poke` prim an `Img::Poke` node
/// makes, so a region drawn with immediate prims is clickable through
/// `Respond` too (H4). Push it after the prims it covers.
// r[impl page.scene.poke]
#[native]
#[effects(doc)]
fn poke<'gc>(ctx: Ctx<'gc>, id: &str, x: PxRight, y: PxDown, w: Px, h: Px) {
    push(ctx, DrawPrim::Poke { x: x.0, y: y.0, w: w.0, h: h.0, on: id.to_string(), n: 0 });
}

/// `text(x, y, text, size, fill)`. Draw `text` in the `size`-tall box
/// whose top-left is `(x, y)`, the baseline riding near its bottom.
#[native]
#[effects(doc)]
fn text<'gc>(ctx: Ctx<'gc>, x: PxRight, y: PxDown, text: &str, size: Px, fill: ColorArg) {
    push(
        ctx,
        DrawPrim::Text {
            x: x.0,
            y: y.0,
            text: text.to_string(),
            size: size.0,
            fill: fill.0,
            align: None,
            weight: None,
            family: None,
            stretch: None,
        },
    );
}

/// Draw `data` as a QR code: dark modules become `fill` rects inside the
/// `w`×`w` box at `(x, y)`, 4-module quiet zone included. EC level M.
/// Runs of dark cards in a row merge into one rect, so a version-2 code
/// is ~150 prims, not ~600. An unencodable payload draws nothing. A
/// blank square where the label should be, not a frame error.
#[native]
#[effects(doc)]
fn qr<'gc>(ctx: Ctx<'gc>, data: &str, x: PxRight, y: PxDown, w: Px, fill: ColorArg) {
    qr_rects(data, x.0, y.0, w.0, |x, y, w, h| {
        push(ctx, DrawPrim::Rect { x, y, w, h, fill: fill.0, stroke: None, hatch: None });
    });
}

/// The dark-module rects of `data`'s QR code in the `w`×`w` box at
/// `(x, y)` (its top-left, y down), 4-module quiet zone included: one `(x, y, w, h)` per
/// merged run. `game::qr` and the scene walk's `Img::Qr` both draw these,
/// so the two tracks paint the same code (H4).
// r[impl page.scene.qr]
pub(crate) fn qr_rects(data: &str, x: f64, y: f64, w: f64, mut out: impl FnMut(f64, f64, f64, f64)) {
    const QUIET: f64 = 4.0;
    if w <= 0.0 {
        return;
    }
    let Some(runs) = qr_runs(data) else {
        return;
    };
    let card = w / (runs.width as f64 + QUIET * 2.0);
    for &(row, col, end) in &runs.runs {
        // row 0 is the code's top band, nearest the box's top edge
        out(
            x + (col as f64 + QUIET) * card,
            y + (row as f64 + QUIET) * card,
            (end - col) as f64 * card,
            card,
        );
    }
}

/// One encoded QR code: the module grid width and the dark runs
/// `(row, first col, end col)`, row-major.
struct QrRuns {
    width: usize,
    runs: Vec<(usize, usize, usize)>,
}

/// QR codes encoded so far, newest last. A game draws the same code every
/// frame; Reed–Solomon encoding it 60 times a second is the expensive part.
const QR_CACHE: usize = 8;

thread_local! {
    static QR_RUNS: std::cell::RefCell<Vec<(String, std::rc::Rc<QrRuns>)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// `data`'s QR runs, from the cache when this payload was drawn recently.
/// `None` for a payload QR can't encode.
fn qr_runs(data: &str) -> Option<std::rc::Rc<QrRuns>> {
    if let Some(hit) = QR_RUNS.with(|c| {
        c.borrow()
            .iter()
            .find(|(k, _)| k == data)
            .map(|(_, v)| std::rc::Rc::clone(v))
    }) {
        return Some(hit);
    }
    let code = qrcode::QrCode::new(data.as_bytes()).ok()?;
    let n = code.width();
    let modules = code.to_colors();
    let mut runs = Vec::new();
    for row in 0..n {
        let mut col = 0;
        while col < n {
            if modules[row * n + col] != qrcode::Color::Dark {
                col += 1;
                continue;
            }
            let mut end = col + 1;
            while end < n && modules[row * n + end] == qrcode::Color::Dark {
                end += 1;
            }
            runs.push((row, col, end));
            col = end;
        }
    }
    let out = std::rc::Rc::new(QrRuns { width: n, runs });
    QR_RUNS.with(|c| {
        let mut c = c.borrow_mut();
        if c.len() >= QR_CACHE {
            c.remove(0);
        }
        c.push((data.to_string(), std::rc::Rc::clone(&out)));
    });
    Some(out)
}

/// Centred text: `x` is the horizontal middle of the run. Manim-style
/// `Text` anchoring for captions and slide bodies.
#[native]
#[effects(doc)]
fn ctext<'gc>(ctx: Ctx<'gc>, x: PxRight, y: PxDown, text: &str, size: Px, fill: ColorArg) {
    push(
        ctx,
        DrawPrim::Text {
            x: x.0,
            y: y.0,
            text: text.to_string(),
            size: size.0,
            fill: fill.0,
            align: Some("center".to_string()),
            weight: None,
            family: None,
            stretch: None,
        },
    );
}

/// Measured scene text advance in px. The browser measures the same
/// Canvas2D font shorthand it paints with and feeds the result back on a
/// later frame; until that entry arrives (or in a headless host) this uses
/// the historical scene estimate, 0.6em per glyph with weight/stretch
/// scaling. `family` is the spec's CSS family list, absent/empty for the
/// default monospace. The function is a metric adapter for layout, never a
/// typesetter: line breaking and shaping still belong to `game::prose`.
#[native]
fn text_width<'gc>(
    ctx: Ctx<'gc>,
    text: &str,
    size: Px,
    family: Option<String>,
    weight: Option<i64>,
    stretch: Option<f64>,
) -> Px {
    let family = family.unwrap_or_default();
    let weight = weight.unwrap_or(400);
    let stretch = stretch.unwrap_or(100.0);
    let measured = {
        let input = io(ctx).input.borrow();
        input.host.text_metrics.iter().rev().find(|m| {
            m.text == text
                && (m.size - size.0).abs() < 0.001
                && m.family == family
                && m.weight == weight
                && (m.stretch - stretch).abs() < 0.001
        }).map(|m| m.width)
    };
    if let Some(width) = measured {
        return Px(width);
    }
    // This fallback is the old scene-wide bounds estimate, kept only so a
    // first frame/headless run is total. Real hosts replace it with the
    // measured advance on a later frame.
    let weight_scale = if weight >= 700 { 1.05 } else if weight >= 600 { 1.025 } else { 1.0 };
    Px(text.chars().count() as f64 * size.0 * 0.6 * (stretch / 100.0).clamp(0.5, 2.0) * weight_scale)
}

/// Draw a named asset as a sprite, rasterized host-side, its top-left
/// at `(x, y)`: `game::sprite("ship", x, y)`, or the card's handle
/// `game::sprite(page.ship, x, y)` — a typo'd `page.shp` is a compile
/// error where a mistyped string silently draws nothing. `name`
/// resolves most-explicit-first: a `sprite`/`image`/`plate` card of
/// that name, then `live_<name>` on this game's own page (its vector
/// base, with any ink overlapping it baked in), then a page named
/// `name`. `w`/`h` left out (or ≤ 0) use the asset's natural size;
/// `angle` rotates about the rect centre in radians (the game's own
/// angle convention, e.g. the ship's heading).
///
/// Sheets: a `sprite` card carrying a `grid CxR` line cuts its bake
/// row-major into frames, `sprite("hero#3")` / `sprite("hero#1x2")`
/// (col,row) draws one frame; `page.hero.frame(i)` builds the same ref
/// inside the handle, `f"{page.hero.name}#{i}"` still works too.
#[native]
#[effects(doc)]
fn sprite<'gc>(
    ctx: Ctx<'gc>,
    name: SpriteRef,
    x: PxRight,
    y: PxDown,
    w: Option<Px>,
    h: Option<Px>,
    angle: Option<Rad>,
) {
    push(
        ctx,
        DrawPrim::Sprite {
            name: name.0,
            x: x.0,
            y: y.0,
            w: w.map_or(0.0, |w| w.0),
            h: h.map_or(0.0, |h| h.0),
            angle: angle.map_or(0.0, |a| a.0),
        },
    );
}

/// Fill the rect with the named asset repeated; `tile` is each repeat's
/// width in px and the height follows the asset's aspect. The `name#f`
/// frame ref works here too, `tile("stone#2", …)` repeats one frame.
#[native]
#[effects(doc)]
fn tile<'gc>(ctx: Ctx<'gc>, name: SpriteRef, x: PxRight, y: PxDown, w: Px, h: Px, tile: Px) {
    push(
        ctx,
        DrawPrim::Tile {
            name: name.0,
            x: x.0,
            y: y.0,
            w: w.0,
            h: h.0,
            tile: tile.0,
        },
    );
}

/// `game::cam(cx, cy, zoom)` centres world point `(cx, cy)` at `zoom`×
/// for every draw after it in the frame. The follow-cam: call it with
/// the player's position once at the top of `draw` and the world draws
/// zoomed-in while `game::text` (always screen-space) stays pinned.
/// Scope is the frame: the camera resets on the next `draw`, so it
/// can't leak between frames or games.
#[native]
#[effects(doc)]
fn cam<'gc>(ctx: Ctx<'gc>, x: PxRight, y: PxDown, zoom: f64) {
    push(
        ctx,
        DrawPrim::Cam {
            x: x.0,
            y: y.0,
            zoom,
        },
    );
}

/// `game::cam_reset()` restores the default camera mid-frame. Draw a
/// HUD's geometry (borders, bars) in raw field coords after a
/// `game::cam` block. (`game::text` is already screen-space and needs
/// no reset.)
#[native]
#[effects(doc)]
fn cam_reset<'gc>(ctx: Ctx<'gc>) {
    push(
        ctx,
        DrawPrim::Cam {
            x: 0.0,
            y: 0.0,
            zoom: 0.0,
        },
    );
}

/// `game::push_tf(x, y, spin, zoom)` opens a transform bracket: every
/// prim until the matching [`pop_tf`] draws under the TRS affine
/// (translate to `(x, y)`, rotate `spin` radians clockwise on the screen,
/// uniform `zoom`).
/// Brackets nest — a `push_tf` inside another composes, the way
/// `love.graphics.push`/`transform`/`pop` does. Subscenes draw in
/// their own coordinates instead of every helper threading offsets.
/// A bracket still open at frame end covers the rest of the frame.
// r[impl game.scene.tf.bracket]
#[native]
#[effects(doc)]
fn push_tf<'gc>(ctx: Ctx<'gc>, x: PxRight, y: PxDown, spin: f64, zoom: f64) {
    let io = io(ctx);
    let head = if io.nodraw.get() && !io.primcap.get() {
        None
    } else {
        let mut scene = io.scene.borrow_mut();
        let i = scene.open(Open::Tf(crate::trs_affine(x.0, y.0, spin, zoom.max(0.0))));
        if io.inspect.get() {
            note_src(ctx, &mut scene);
        }
        Some(i)
    };
    io.tf_stack.borrow_mut().push(head);
}

/// `game::pop_tf()` closes the bracket the latest unclosed
/// [`push_tf`] opened. Extra pops are a no-op.
// r[impl game.scene.tf.bracket]
#[native]
#[effects(doc)]
fn pop_tf<'gc>(ctx: Ctx<'gc>) {
    let io = io(ctx);
    if let Some(Some(open)) = io.tf_stack.borrow_mut().pop() {
        io.scene.borrow_mut().close(open);
    }
}

/// `game::push_alpha(alpha)` opens a layer: every prim until the matching
/// `pop_alpha` draws into an offscreen layer composited once at `alpha`,
/// so overlapping shapes fade as one (H4). `alpha` ≥ 1 opens no layer
/// and costs nothing.
// r[impl page.scene.layer]
#[native]
#[effects(doc)]
fn push_alpha<'gc>(ctx: Ctx<'gc>, alpha: f64) {
    let io = io(ctx);
    let head = if alpha >= 1.0 || (io.nodraw.get() && !io.primcap.get()) {
        None
    } else {
        let mut scene = io.scene.borrow_mut();
        let i = scene.open(Open::Layer(alpha.max(0.0)));
        if io.inspect.get() {
            note_src(ctx, &mut scene);
        }
        Some(i)
    };
    io.layer_stack.borrow_mut().push(head);
}

/// `game::pop_alpha()` closes the latest unclosed [`push_alpha`].
#[native]
#[effects(doc)]
fn pop_alpha<'gc>(ctx: Ctx<'gc>) {
    let io = io(ctx);
    if let Some(Some(open)) = io.layer_stack.borrow_mut().pop() {
        io.scene.borrow_mut().close(open);
    }
}

/// Patch every still-open `Tf` head to cover the rest of the buffer,
/// then clear the stack. Frame drains call this before taking `prims`
/// so a `push_tf` the game never popped still scopes sanely.
fn close_tfs(io: &GameIo) {
    // the drain closes what is still open; only the stacks reset here
    io.layer_stack.borrow_mut().clear();
    io.tf_stack.borrow_mut().clear();
}

/// A typeset Typst block; `w <= 0` uses the natural width. `alpha`
/// (0..1, default opaque) lets a deck fade the block like any mobject.
#[native]
#[effects(doc)]
fn prose<'gc>(ctx: Ctx<'gc>, x: PxRight, y: PxDown, w: Px, markup: &str, alpha: Option<f64>) {
    push(
        ctx,
        DrawPrim::Prose {
            x: x.0,
            y: y.0,
            w: (w.0 > 0.0).then_some(w.0),
            markup: markup.to_string(),
            alpha: alpha.filter(|a| *a < 1.0),
        },
    );
}

/// Play a synthesized sound, `params` is a ZzFX array
/// (`[volume, randomness, frequency, attack, sustain, release, shape,
/// shapeCurve, slide, deltaSlide, pitchJump, pitchJumpTime, repeatTime,
/// noise, modulation, bitCrush, delay, sustainVolume, decay, tremolo,
/// filter]` — trailing entries may be omitted; `[0.5, 0.5, 220]` is a
/// fine blip). `room` is the optional wet-bus send 0..1. Sounds are
/// edge events: they play once when emitted.
#[native]
#[effects(io)]
fn sfx<'gc>(ctx: Ctx<'gc>, params: NumList, room: Option<f64>) {
    emit(
        ctx,
        GameOut::Sfx {
            params: params.0,
            room: room.unwrap_or(0.0),
        },
    );
}

/// Show a sponsor break: "a word from our sponsors" for `secs`
/// (default 6) over the running game. `slot` names the placement the
/// market matches against (`'podium'`, `'halftime'`, `""` for any).
/// The creative comes from the commons — a #ads campaign that pairs
/// to this page — so a game can be sponsored without shipping the ad.
/// An edge ask: the game doesn't wait (pair it with `io::wait` for a
/// real pause), and a viewer with ads off skips it entirely.
#[native]
#[effects(io)]
fn sponsor<'gc>(ctx: Ctx<'gc>, secs: Option<f64>, slot: Option<String>) {
    emit(
        ctx,
        GameOut::Sponsor {
            secs: secs.unwrap_or(6.0).clamp(0.5, 60.0),
            slot,
        },
    );
}

/// Play the named recorded sample. An `audio` card on the game's own
/// page whose first line is `name` (record one with the mic tool), or
/// on the shared `samples` bank page — or the card's handle,
/// `game::sample(page.tune)`. No matching card → the host drops it
/// silently. `room` is the optional wet-bus send 0..1.
#[native]
#[effects(io)]
fn sample<'gc>(ctx: Ctx<'gc>, name: SampleRef, room: Option<f64>) {
    emit(
        ctx,
        GameOut::Sample {
            name: name.0,
            rate: 1.0,
            amp: 1.0,
            room: room.unwrap_or(0.0),
        },
    );
}

/// `sample` with a playback `rate` (pitch shift, `music::rate(st)`
/// converts semitones) and `amp` gain. `game::sample_at("bd", 0.8, 0.6)`
/// plays the kick a fourth down at 60%. `room` is the optional
/// wet-bus send 0..1.
#[native]
#[effects(io)]
fn sample_at<'gc>(ctx: Ctx<'gc>, name: SampleRef, rate: f64, amp: f64, room: Option<f64>) {
    emit(
        ctx,
        GameOut::Sample {
            name: name.0,
            rate,
            amp,
            room: room.unwrap_or(0.0),
        },
    );
}

/// Play `note` on a sampled instrument bank, `bank` names a page
/// holding `audio` cards named by note (`a3`, `ds4`, `c4`…); the host
/// plays the nearest one, rate-shifted to pitch. `amp` is a 0..1 gain,
/// `room` the optional wet-bus send 0..1.
/// `game::sample_note("piano", "E5", 0.8)`.
#[native]
#[effects(io)]
fn sample_note<'gc>(
    ctx: Ctx<'gc>,
    bank: &str,
    note: music::NoteArg,
    amp: f64,
    room: Option<f64>,
) -> bool {
    let m = match music::midi_arg(&note) {
        Ok(m) => m,
        Err(e) => {
            ctx.warn(&format!("{e} — silence"));
            return true;
        }
    };
    if m < 0 {
        return true; // a pattern rest, no sound
    }
    emit(
        ctx,
        GameOut::SampleNote {
            page: bank.to_string(),
            midi: m,
            amp,
            room: room.unwrap_or(0.0),
        },
    );
    true
}

/// Unlock the achievement `name`. The host keeps the first unlock per
/// game and turns it into a trophy anyone can check: the page's code,
/// its seed and every frame's input up to here replay to this same
/// call. Calling it again is harmless.
#[native]
#[effects(io)]
fn achieve<'gc>(ctx: Ctx<'gc>, name: &str) {
    let name = name.trim();
    if !name.is_empty() {
        emit(
            ctx,
            GameOut::Achieve {
                name: name.to_string(),
            },
        );
    }
}

/// Post `value` to the leaderboard `board`. Higher ranks first; the
/// host keeps each player's best. Verified by replay, like `achieve`.
#[native]
#[effects(io)]
fn score<'gc>(ctx: Ctx<'gc>, board: &str, value: f64) {
    let board = board.trim();
    if !board.is_empty() && value.is_finite() {
        emit(
            ctx,
            GameOut::Score {
                board: board.to_string(),
                value,
            },
        );
    }
}

/// Spawn a particle burst at `(x, y)` in game coords, powder: `n`
/// points spray in every direction at `speed` units/s (±50% per
/// particle), each `size` units across, falling under `gravity`
/// units/s² toward +y (down-screen) and fading out over `life` seconds.
/// `colors` is a `"#hex"`/`Color`/`0xrrggbb` or a list of them the
/// particles cycle. A brick's own color plus white reads well.
/// `game::burst(bx, by, 36, 180.0, 4.0, 0.9, 260.0, "#ffd166")`.
#[native]
#[effects(doc)]
#[allow(clippy::too_many_arguments)] // mirrors the mimas signature
fn burst<'gc>(
    ctx: Ctx<'gc>,
    x: PxRight,
    y: PxDown,
    n: f64,
    speed: PxS,
    size: Px,
    life: Secs,
    gravity: PxS2,
    colors: ColorList,
) {
    emit(
        ctx,
        GameOut::Burst(Burst {
            x: x.0,
            y: y.0,
            count: n.max(1.0),
            speed: speed.0,
            size: size.0.max(0.5),
            life: life.0.max(0.05),
            gravity: gravity.0,
            colors: colors.0,
        }),
    );
}

/// Hand control back to the host; the interpreter resumes here next frame.
/// `paused` is the dispatch-loop stop flag. The host's `run_frame` entry
/// checks it per op, so the yield lands mid-batch instead of paying a
/// `debug_step` boundary per op.
#[native]
#[effects(yield)]
fn yield_frame<'gc>(ctx: Ctx<'gc>) {
    io(ctx).yielded.set(true);
    ctx.state().paused.set(true);
}

/// Ask the host to end the game (the game's own loop sees `quitting()`).
#[native]
#[effects(yield)]
fn quit<'gc>(ctx: Ctx<'gc>) {
    io(ctx).quit.set(true);
}

/// Whether a stop was requested. By `quit()` above or by the host
/// (e.g. leaving fullscreen).
#[native]
#[effects(yield)]
fn quitting<'gc>(ctx: Ctx<'gc>) -> bool {
    io(ctx).quit.get()
}

/// Whether the host asked this session to skip drawing
/// (`Game::set_nodraw`). Shared loops (`game_loop`, `time_loop`)
/// read it to skip the `draw` call itself, so a headless run does not
/// pay the draw walk at all — a game that needs to draw anyway (a
/// custom loop, or one that uses its draws for hit feedback) sees the
/// same flag a `game::draw`/`push` gate already honours.
#[native]
#[effects(doc)]
fn nodrawing<'gc>(ctx: Ctx<'gc>) -> bool {
    io(ctx).nodraw.get()
}

/// Whether the host asked for instant block runs
/// (`Game::set_fastruns`). The run scheduler reads it per step: on, a
/// run gets fuel to run to its end inside the step it started, so a
/// block answers at once; off, runs share the frame's `RUN_STEPS` like
/// always.
#[native]
#[effects(doc)]
fn fastruns<'gc>(ctx: Ctx<'gc>) -> bool {
    io(ctx).fastruns.get()
}

/// `game::watch(name, v)`. Keep `v` live under `name` for the host,
/// which inspects it on demand with `Game::watch` — the observation
/// channel for a headless run: a world that never draws can still be
/// read. The stash holds the object, so re-watching each tick keeps
/// the name on the current world; the host sees the state as it is
/// when it asks, not a frozen copy.
#[native]
#[effects(doc)]
fn watch<'gc>(ctx: Ctx<'gc>, name: &str, v: Val<'gc>) {
    io(ctx)
        .watches
        .borrow_mut()
        .insert(name.to_string(), ctx.stash(v));
}

/// `game::link(page)`. Ask the host to swap this session for `page`'s
/// game when the frame yields. Anything the caller wants carried over
/// goes through `link_ctx`; this arrives clean.
#[native]
#[effects(doc)]
fn link<'gc>(ctx: Ctx<'gc>, page: &str) {
    emit(
        ctx,
        GameOut::Link {
            page: page.into(),
            ctx: None,
        },
    );
}

/// `game::link_ctx(page, payload)`. The same swap, with a payload the
/// new session reads via `game::context()` (`std::parse::to_json`
/// keeps it structured).
#[native]
#[effects(doc)]
fn link_ctx<'gc>(ctx: Ctx<'gc>, page: &str, payload: &str) {
    emit(
        ctx,
        GameOut::Link {
            page: page.into(),
            ctx: Some(payload.into()),
        },
    );
}

/// `game::back()`. Ask the host to walk its page trail back one entry,
/// session and all. Collectible leaves use it instead of spelling out
/// where they came from.
#[native]
#[effects(doc)]
fn back<'gc>(ctx: Ctx<'gc>) {
    emit(ctx, GameOut::Back);
}

/// `game::raw_keys(on)`. Claim the whole keyboard: with `on` the host's
/// `g`-stops/`f`-fullscreen shell shortcuts stand down and every key
/// arrives as input, so an instrument page can map `g` to a note. Esc
/// always remains the host's exit (fullscreen → then the session), so a
/// raw page can still be left without a mouse.
#[native]
#[effects(doc)]
fn raw_keys<'gc>(ctx: Ctx<'gc>, on: bool) {
    emit(ctx, GameOut::RawKeys { on });
}

/// `game::pointer_lock(on)`. Ask for the pointer: with `on` the host
/// captures it on the next press inside the display (browsers grant
/// pointer lock only from a click), hides the cursor and feeds raw
/// motion through `game::input().dx`/`dy`. `game::input().locked` says
/// whether the capture is live; Esc always releases it.
// r[impl game.input.pointer-lock]
#[native]
#[effects(doc)]
fn pointer_lock<'gc>(ctx: Ctx<'gc>, on: bool) {
    emit(ctx, GameOut::PointerLock { on });
}

/// `game::context()`. The payload the linking page sent, or null.
#[native]
#[effects(doc)]
fn context<'gc>(ctx: Ctx<'gc>) -> Option<String> {
    io(ctx).env.borrow().context.clone()
}

/// `game::links()`, this page's `[[links]]`: `{name, label, x, y}`
/// structs in canvas order.
#[native]
#[effects(doc)]
fn links<'gc>(ctx: Ctx<'gc>) -> Vec<GameLink> {
    io(ctx).env.borrow().links.clone()
}

/// `game::book()` (names of the pages claiming this page's book, in
/// shelf order) `←`/`→` chapter nav without hardcoding neighbours.
#[native]
#[effects(doc)]
fn book<'gc>(ctx: Ctx<'gc>) -> Vec<String> {
    io(ctx).env.borrow().book.clone()
}

/// `game::theme()`, `"light"`/`"dark"`, the sheet's theme: a scene
/// that paints its own background can match it (`dark` scenes read
/// fine on either, `light` ones don't).
#[native]
#[effects(doc)]
fn theme<'gc>(ctx: Ctx<'gc>) -> String {
    io(ctx).env.borrow().theme.clone()
}

/// `game::page()`, this session's page name.
#[native]
#[effects(doc)]
fn page<'gc>(ctx: Ctx<'gc>) -> String {
    io(ctx).env.borrow().page.clone()
}

/// `game::who()`. The host-attributed user `{id, name}`: `id` is the
/// stable per-user credential (persisted across sessions, shareable
/// across the same user's browsers); `name` is their display name.
/// Both may be `""` for sessions the host doesn't narrate to. Fall
/// back to the channel's connection id (`c.id()`) for those.
#[native]
#[effects(doc)]
fn who<'gc>(ctx: Ctx<'gc>) -> GameWho {
    io(ctx).env.borrow().who.clone()
}

/// A `serde_json` tree as a scene value, `game::pack()`'s conversion.
/// Numbers prefer `Int`, objects become dicts; `null` stays `null`.
fn json_val<'gc>(ctx: Ctx<'gc>, v: &serde_json::Value) -> Val<'gc> {
    use serde_json::Value::*;
    match v {
        Null => Val::Null,
        Bool(b) => Val::Bool(*b),
        Number(n) => n
            .as_i64()
            .or_else(|| n.as_u64().and_then(|u| i64::try_from(u).ok()))
            .map(Val::Int)
            .or_else(|| n.as_f64().map(Val::Float))
            .unwrap_or(Val::Null),
        String(s) => Val::Str(ctx.intern(s)),
        Array(items) => ctx.array_val(items.iter().map(|i| json_val(ctx, i)).collect()),
        Object(map) => Val::Dict(
            ctx.new_dict(
                map.iter()
                    .map(|(k, v)| (ctx.intern(k), json_val(ctx, v)))
                    .collect(),
            ),
        ),
    }
}

/// `game::pack()`, the session's datapack: immutable bulk data the
/// host attached at start (a `pack` card's parsed JSON, level tables,
/// sprite sheets, dialog trees), read back as a scene value. `null`

/// `game::pack()`, the session's datapack: immutable bulk data the
/// host attached at start (a `pack` card's parsed JSON, level tables,
/// sprite sheets, dialog trees), read back as a scene value. `null`
/// when no pack was attached. A pack is ROM data: it rides no
/// snapshot, survives restores, and never changes mid-run.
#[native]
#[effects(doc)]
fn pack<'gc>(ctx: Ctx<'gc>) -> Val<'gc> {
    match &io(ctx).env.borrow().pack {
        Some(p) => json_val(ctx, p),
        None => Val::Null,
    }
}

/// `game::load(slot)`. The text this page kept under `slot` with
/// `game::save`, or `null` when nothing was saved there. A session
/// reads what was on the page when it started, and what it has saved
/// since.
// r[impl game.save.load]
#[native]
#[effects(doc)]
fn load<'gc>(ctx: Ctx<'gc>, slot: &str) -> Option<String> {
    io(ctx).env.borrow().saves.get(slot).cloned()
}

/// `game::save(slot, text)`. Keep `text` on this page under the name
/// `slot`. The host writes it into the page's `save` card of that
/// name, so the reader can open it, read it and change it, and it
/// syncs and shares with the page. Saving the text a slot already
/// holds does nothing. A save is not part of a snapshot: a rewind does
/// not take it back.
// r[impl game.save]
#[native]
#[effects(doc)]
fn save<'gc>(ctx: Ctx<'gc>, slot: &str, text: &str) {
    {
        let mut env = io(ctx).env.borrow_mut();
        if env.saves.get(slot).is_some_and(|old| old == text) {
            return;
        }
        env.saves.insert(slot.to_string(), text.to_string());
    }
    emit(
        ctx,
        GameOut::Save {
            slot: slot.into(),
            text: text.into(),
        },
    );
}

/// `game::set_fps(n)`. Declare the frame cadence the host should pace
/// to: it divides its engine pump and feeds `dt = 1/n` each fed frame,
/// so a `set_fps(30)` game runs fixed-step at half the engine's ticks.
/// `0`/`negative` clears the declaration. The host's own rate and
/// `dt` apply. An env `fps` declaration is the seed this overrides.
#[native]
#[effects(doc)]
fn set_fps<'gc>(ctx: Ctx<'gc>, n: f64) {
    io(ctx).fps.set(n);
}

/// The session's effective cadence: a `set_fps` override, else the
/// env's declared `fps`, else 0 ("host's own rate").
fn fps_declared(io: &GameIo) -> f64 {
    let n = io.fps.get();
    if n > 0.0 {
        n
    } else {
        io.env.borrow().fps.unwrap_or(0.0)
    }
}

/// `game::fps()`. The session's declared frame rate (a `set_fps`
/// override or the env's `fps`); the host's own rate when nothing was
/// declared. 60 on today's pump.
#[native]
#[effects(doc)]
fn fps<'gc>(ctx: Ctx<'gc>) -> f64 {
    let n = fps_declared(io(ctx));
    if n > 0.0 {
        n
    } else {
        60.0
    }
}

/// `use host;`. Programmatic control of the host chrome itself, for
/// scripts that navigate, press keys, type into cards and narrate the
/// whole thing.
mod host {
    use super::*;

    /// `host::say(text)`, put `text` on the narration overlay; it
    /// stays until the next `say` replaces it.
    #[native]
    #[effects(io)]
    pub fn say<'gc>(ctx: Ctx<'gc>, text: &str) {
        emit(ctx, GameOut::Say { text: text.into() });
    }

    /// `host::run(id)`, run the app command `id` (`page.graph`,
    /// `tool.move`, a page's own `my.tidy`) the way the palette would,
    /// as a script: a sensitive command refuses. The HyperCard `send`.
    // r[impl app.cmd.run]
    #[native]
    #[effects(doc)]
    pub fn run<'gc>(ctx: Ctx<'gc>, id: &str) {
        emit(ctx, GameOut::Command { id: id.into() });
    }

    /// `host::press(key)`, one keypress through the host's real
    /// dispatch (`"g"` runs the page's game, `"escape"` backs out a
    /// level, `"tab"` flips draw/edit), a script never needs a
    /// private path for what a user can already press.
    #[native]
    #[effects(doc)]
    pub fn press<'gc>(ctx: Ctx<'gc>, key: &str) {
        emit(ctx, GameOut::Press { key: key.into() });
    }

    /// `host::go(page)`, open `page`; the session asking keeps
    /// running across the swap (a driver) or ends with it (an ordinary
    /// session, its own page went away).
    #[native]
    #[effects(doc)]
    pub fn go<'gc>(ctx: Ctx<'gc>, page: &str) {
        emit(ctx, GameOut::Go { page: page.into() });
    }

    /// `host::focus(n)`, focus the page's `n`th card (0-based), caret
    /// at its start, the way a keyboard `Enter` on it would.
    #[native]
    #[effects(doc)]
    pub fn focus<'gc>(ctx: Ctx<'gc>, index: i64) {
        emit(ctx, GameOut::Focus { index });
    }

    /// `host::spot(n)`, ring card `n` with the attention marker;
    /// −1 clears it. `host::spot(n, sel)` also rings the element
    /// `sel` resolves to inside the card, a DOM selector, so a beat
    /// can point at the kind chip (`.kindsel`) or a button, not just
    /// the box.
    #[native]
    #[effects(doc)]
    pub fn spot<'gc>(ctx: Ctx<'gc>, card: i64, sel: Option<String>) {
        emit(ctx, GameOut::Spot { card, sel });
    }

    /// `host::choices(labels)`, show a row of clickable options under
    /// the narration bar; the click on option `i` feeds the driver the
    /// same event a real `"1+i"` keypress would, so `w.key == Key::Num1`
    /// handling needs no second channel. Emit per frame while the
    /// choice stands, stop and the buttons go away.
    #[native]
    #[effects(doc)]
    pub fn choices<'gc>(ctx: Ctx<'gc>, labels: Vec<String>) {
        emit(ctx, GameOut::Choices { labels });
    }

    /// `host::insert(text)`, type `text` into the focused card's
    /// editor as an ordinary edit: the live pass re-runs, diagnostics
    /// and undo treat it as typed input.
    #[native]
    #[effects(doc)]
    pub fn insert<'gc>(ctx: Ctx<'gc>, text: &str) {
        emit(ctx, GameOut::Insert { text: text.into() });
    }

    /// `host::set_card(index, text)`, replace card `index`'s whole
    /// text (0-based, as `host::cards()` counts). The reset before a
    /// driver types its demo: re-runs don't accumulate copies.
    #[native]
    #[effects(doc)]
    pub fn set_card<'gc>(ctx: Ctx<'gc>, index: i64, text: &str) {
        emit(
            ctx,
            GameOut::SetCard {
                index,
                text: text.into(),
            },
        );
    }

    /// `host::set_const(page, name, value)` (rewrite the numeric
    /// literal of `const name = <num>` on `page`) this page, or a page
    /// in its own book (the book's index page must list this page).
    /// The drag-handle write: a drawing previews a parameter and on
    /// release commits it to the spec page every consumer `use`s.
    #[native]
    #[effects(doc)]
    pub fn set_const<'gc>(ctx: Ctx<'gc>, page: &str, name: &str, value: f64) {
        emit(
            ctx,
            GameOut::SetConst {
                page: page.into(),
                name: name.into(),
                value,
            },
        );
    }

    /// `host::page()`, name of the page currently open (`""` while a
    /// swap is mid-flight).
    #[native]
    #[effects(doc)]
    pub fn page<'gc>(ctx: Ctx<'gc>) -> String {
        io(ctx).input.borrow().host.page.clone()
    }

    /// `host::mode()`, the page's UI mode: `"edit"` or `"draw"`.
    #[native]
    #[effects(doc)]
    pub fn mode<'gc>(ctx: Ctx<'gc>) -> String {
        io(ctx).input.borrow().host.mode.clone()
    }

    /// `host::cards()`, how many cards the open page carries.
    #[native]
    #[effects(doc)]
    pub fn cards<'gc>(ctx: Ctx<'gc>) -> i64 {
        io(ctx).input.borrow().host.cards
    }

    /// `host::focused()`, index of the focused card, or −1.
    #[native]
    #[effects(doc)]
    pub fn focused<'gc>(ctx: Ctx<'gc>) -> i64 {
        io(ctx).input.borrow().host.focused
    }

    /// `host::game_on()`, a foreground game session is running (the
    /// thing `g` starts and `esc`/`g` stops).
    #[native]
    #[effects(doc)]
    pub fn game_on<'gc>(ctx: Ctx<'gc>) -> bool {
        io(ctx).input.borrow().host.game_on
    }

    /// `host::portal_screen(name, x, y, w, h, mode)`, draw page `name`
    /// inside a portal the host renders over the chrome: a bake of its
    /// cards, ink and live draw, in a fixed viewport rect. The rect is in
    /// screen pixels (`spx`), `(x, y)` its top-left, y down from the
    /// frame's top, the space `view_w`/`view_h` report. `mode` is
    /// `"interactive"` (link hits inside the portal walk and clicks stay
    /// inside its rect) or `"readonly"` for an inert raster. Re-emit per
    /// frame while it stands; [`unportal`] retracts early.
    // r[impl eval.portal.space]
    #[native]
    #[effects(doc)]
    pub fn portal_screen<'gc>(ctx: Ctx<'gc>, name: &str, x: SpxX, y: SpxY, w: SpxX, h: SpxY, mode: &str) {
        emit_portal(ctx, name, [x.0, y.0, w.0, h.0], crate::PortalAnchor::Screen, mode);
    }

    /// `host::portal_canvas(name, x, y, w, h, mode)`, the same portal on
    /// the open page's sheet, riding pan and zoom. The rect is in sheet
    /// positions (`spx`, the host's own space), `(x, y)` its top-left
    /// with y down, so a card at sheet `(cx, cy)` sits at `(cx, cy)`.
    #[native]
    #[effects(doc)]
    pub fn portal_canvas<'gc>(ctx: Ctx<'gc>, name: &str, x: SpxX, y: SpxY, w: SpxX, h: SpxY, mode: &str) {
        emit_portal(ctx, name, [x.0, y.0, w.0, h.0], crate::PortalAnchor::Canvas, mode);
    }

    /// `host::unportal(name)`, retract a portal now rather than at the
    /// end of the frame that stopped emitting it.
    #[native]
    #[effects(doc)]
    pub fn unportal<'gc>(ctx: Ctx<'gc>, name: &str) {
        emit(ctx, GameOut::Unportal { name: name.into() });
    }

    /// `host::view_w()`, viewport width in CSS px (`spx↔`); a
    /// `host::portal_screen` rect lives in this space.
    #[native]
    #[effects(doc)]
    pub fn view_w<'gc>(ctx: Ctx<'gc>) -> SpxX {
        SpxX(io(ctx).input.borrow().host.view_w)
    }

    /// `host::view_h()`, viewport height in CSS px (`spx↕`).
    #[native]
    #[effects(doc)]
    pub fn view_h<'gc>(ctx: Ctx<'gc>) -> SpxY {
        SpxY(io(ctx).input.borrow().host.view_h)
    }

    /// `host::plane_cx()`, viewport centre x in *plane* coords: the
    /// page's own `wpx` space, the one card rects and ink live in. Plane
    /// ys grow down as the sheet's do, so `plane_cx()`/`plane_cy()` feed
    /// straight to `game::burst`. An ambient bot anchors its wander to the part
    /// of the sheet being looked at.
    #[native]
    #[effects(doc)]
    pub fn plane_cx<'gc>(ctx: Ctx<'gc>) -> WpxRight {
        WpxRight(io(ctx).input.borrow().host.plane_cx)
    }

    /// `host::plane_cy()`, viewport centre y in plane coords.
    #[native]
    #[effects(doc)]
    pub fn plane_cy<'gc>(ctx: Ctx<'gc>) -> WpxDown {
        WpxDown(io(ctx).input.borrow().host.plane_cy)
    }

    /// `host::bot_x()`, this ambient session's own anchor: its bot
    /// card's rect centre on a page, or a peer's cursor point when the
    /// session is a cursor page's bot running on another screen.
    /// Units are `wpx`, feed straight to `game::burst`/`game::ellipse`.
    #[native]
    #[effects(doc)]
    pub fn bot_x<'gc>(ctx: Ctx<'gc>) -> WpxRight {
        WpxRight(io(ctx).input.borrow().host.bot_x)
    }

    /// `host::bot_y()`, the anchor's y.
    #[native]
    #[effects(doc)]
    pub fn bot_y<'gc>(ctx: Ctx<'gc>) -> WpxDown {
        WpxDown(io(ctx).input.borrow().host.bot_y)
    }

    /// `host::watch_pages()`, opt the session into workspace
    /// introspection: `host::pages()` and the `host::read` reply stream
    /// start flowing next frame. Sessions that never call it see an
    /// empty roster and pay nothing.
    #[native]
    #[effects(doc)]
    pub fn watch_pages<'gc>(ctx: Ctx<'gc>) {
        emit(ctx, GameOut::WantPages);
    }

    /// `host::watch_ink()`, opt the session into page-ink delivery:
    /// `host::ink()` starts listing the page's strokes next frame.
    /// Sessions that never call it see an empty list and pay nothing.
    // r[impl game.ink.watch]
    #[native]
    #[effects(doc)]
    pub fn watch_ink<'gc>(ctx: Ctx<'gc>) {
        emit(ctx, GameOut::WantInk);
    }

    /// `host::ink()`, the page's strokes: each `InkStroke`'s `xs`/`ys`
    /// are its points in the game canvas's own px (the space `mouse_x`
    /// is in), `id` names the stroke so a game can track one across
    /// frames, `color`/`size` are the brush's. The call itself opts the
    /// session in, as `host::mic()` does (H5: one opt-in style): the
    /// first frames answer empty, then the strokes flow.
    /// `host::watch_ink()` stays as the explicit spelling.
    // r[impl game.ink]
    // r[impl game.stream.optin]
    #[native]
    #[effects(doc)]
    pub fn ink<'gc>(ctx: Ctx<'gc>) -> Vec<InkStroke> {
        emit(ctx, GameOut::WantInk);
        io(ctx).input.borrow().host.ink.clone()
    }

    /// `host::mic()`, the mic's pitch detector: `hz` the fundamental
    /// it hears (0 while nothing pitched sounds), `level` the
    /// signal's loudness 0..1, `on` whether the stream is live. For a
    /// short sound (a finger tap, a clap) read `peak`, the largest
    /// sample since the frame before, and `click`, the largest step
    /// between two samples, which a voice hardly moves. The
    /// call itself opts the session in — the host starts the capture
    /// on the next frame and the grant prompt is the browser's own —
    /// so the first calls answer `on` false, and a denied or absent
    /// mic reads `on` false forever. A session that never calls it
    /// never asks for the mic.
    // r[impl game.mic.ask]
    // r[impl game.mic.frame]
    #[native]
    #[effects(doc)]
    pub fn mic<'gc>(ctx: Ctx<'gc>) -> Mic {
        emit(ctx, GameOut::WantMic);
        io(ctx).input.borrow().host.mic
    }

    /// `host::media()`, the page's media clocks this frame: one
    /// `Media` per video/audio element on screen — `card` its name
    /// (the card's `name` prop, else its first text line), `t` the
    /// playback head in seconds, `dur` the duration, `playing` whether
    /// it's advancing. The list is always filled — a clock read costs
    /// nothing and needs no grant — so the first call already answers.
    /// The clock is this screen's own device state: a session that
    /// reads it plays its own run rather than lockstepping a merged
    /// feed, as a pose reader does. Syncing a game to a tape is the
    /// shape: find the entry by `card`, follow its `t` while
    /// `playing`, snap to it when the user scrubs.
    // r[impl game.media.ask]
    // r[impl game.media.frame]
    #[native]
    #[effects(doc)]
    pub fn media<'gc>(ctx: Ctx<'gc>) -> Vec<Media> {
        emit(ctx, GameOut::WantMedia);
        io(ctx).input.borrow().host.media.clone()
    }

    /// `host::pose()`, the body the camera sees: seventeen named
    /// joints (`nose`, `left_wrist`, `right_ankle`, …), each an `x`/`y`
    /// on the game field and a `score` 0..1. The camera's picture is
    /// laid over the field as a mirror, and y grows down as on the
    /// screen, so `game::to_world(p.left_wrist.x, p.left_wrist.y)` is where to
    /// draw the hand. `seen` says whether a body is in view, and `age`
    /// how old the camera frame is. The call itself opts the session
    /// in, as `host::mic()` does: the host starts the camera and loads
    /// the model on the next frame, the grant prompt is the browser's
    /// own, and a denied or absent camera reads `on` false forever.
    /// The picture never leaves the device: only these points reach
    /// the page.
    // r[impl game.pose.ask]
    // r[impl game.pose.frame]
    #[native]
    #[effects(doc)]
    pub fn pose<'gc>(ctx: Ctx<'gc>) -> Skeleton {
        emit(ctx, GameOut::WantPose);
        io(ctx).input.borrow().host.pose
    }

    /// `host::tags()`, the printed tags the camera sees: each `Tag` in
    /// `found` is an AprilTag (family tag36h11) with its `id` and the
    /// four corners of its black square, `tl` `tr` `br` `bl`, on the
    /// game field. The camera's picture is laid over the field whole
    /// and is not a mirror, and y grows down as on the screen, so
    /// `game::to_world(t.tl.x, t.tl.y)` is where to draw the corner.
    /// `seq` counts camera frames and `age` says how old the newest one
    /// is. The call itself opts the session in, as `host::pose()` does:
    /// the host starts the camera on the next frame, the grant prompt is
    /// the browser's own, and a denied or absent camera reads `on`
    /// false forever. The picture never leaves the device: only ids and
    /// corners reach the page. A paper button is a tag that a finger
    /// covers or moves; the paper-kit turns this list and `host::mic()`
    /// into presses.
    // r[impl game.tags.ask]
    // r[impl game.tags.frame]
    #[native]
    #[effects(doc)]
    pub fn tags<'gc>(ctx: Ctx<'gc>) -> Tags {
        emit(ctx, GameOut::WantTags);
        io(ctx).input.borrow().host.tags.clone()
    }

    /// `host::markers()`, the generic marker observations the camera sees:
    /// each observation is an opaque id and four normalized, y-up corners.
    /// The host owns capture and detection only; the page owns all marker
    /// semantics. `seq` counts camera frames and `time`/`age` describe the
    /// newest frame. The call opts the session in, as `host::pose()` does;
    /// a denied, stopped, or absent camera reads `on` false.
    #[native]
    #[effects(doc)]
    pub fn markers<'gc>(ctx: Ctx<'gc>) -> MarkerFrame {
        emit(ctx, GameOut::WantMarkers);
        io(ctx).input.borrow().host.markers.clone()
    }

    /// `host::pages()`, names of the pages this session may read
    /// (the host filters to what the caller's caps reach). The call
    /// itself opts the session in, as `host::mic()` does (H5): the first
    /// frames answer empty. `host::watch_pages()` stays as the explicit
    /// spelling.
    // r[impl game.stream.optin]
    #[native]
    #[effects(doc)]
    pub fn pages<'gc>(ctx: Ctx<'gc>) -> Vec<String> {
        emit(ctx, GameOut::WantPages);
        io(ctx).input.borrow().host.pages.clone()
    }

    /// `host::read(name)`, poll for page `name`'s source: `null`
    /// while the fetch is in flight, `""` once the host reports the
    /// name isn't readable, otherwise the source text. Keep calling
    /// each frame, the reply lands a few frames after the first ask.
    /// Two prefixes widen the read: `"cards:<page>"` answers every
    /// card's text in page order joined by `␞` (U+241E);
    /// `"records:<page>"` answers a JSON array of the cards as
    /// records `{id, kind, text, x, y, w, h}` — the page's cards as
    /// data for a kit that serializes them (`fields!` walks the
    /// records from there). The read gate judges the page the prefix
    /// names. Both prefixes are retired: the open page's own cards are
    /// `page::cards()` (`pagemod.rs`), records with ids, in every
    /// runtime. They stay for the pages that use them.
    #[native]
    #[effects(doc)]
    pub fn read<'gc>(ctx: Ctx<'gc>, name: &str) -> Option<String> {
        let reply = {
            let inp = io(ctx).input.borrow();
            inp.host
                .reads
                .iter()
                .find(|r| r.name.eq_ignore_ascii_case(name))
                .map(|r| (r.found, r.src.clone()))
        };
        match reply {
            Some((found, src)) => Some(if found { src } else { String::new() }),
            None => {
                emit(ctx, GameOut::ReadPage { name: name.into() });
                None
            }
        }
    }

    /// `host::request_read(patterns)`, ask the user once to let this
    /// page read the pages matching `patterns` (`*` = any characters:
    /// `["ta/*", "*/hw1"]`). One prompt names them all; the answer is
    /// remembered for this page. Without a grant, `host::read` of any
    /// page other than this one and its `use` includes asks for that
    /// name alone, and `host::read` keeps returning `null` until the
    /// user answers (`""` after a refusal).
    #[native]
    #[effects(doc)]
    pub fn request_read<'gc>(ctx: Ctx<'gc>, patterns: Vec<String>) {
        emit(ctx, GameOut::RequestRead { patterns });
    }

    /// `host::reads_clear()`, drop every delivered `host::read` reply,
    /// so the next reads re-fetch: a re-grade sees the pages as they
    /// are now, not as they were.
    #[native]
    #[effects(doc)]
    pub fn reads_clear<'gc>(ctx: Ctx<'gc>) {
        emit(ctx, GameOut::ClearReads);
    }

    /// `host::hash(text)`, the BLAKE3 hex of `text`, the same digest
    /// the blob store keys content by. Gradebooks fingerprint a
    /// submission's check block with it; portals pin modules by it.
    #[native]
    #[effects(doc)]
    pub fn hash<'gc>(_ctx: Ctx<'gc>, text: &str) -> String {
        blake3::hash(text.as_bytes()).to_hex().to_string()
    }

    /// `host::checks(source)`, the `check` statements in `source` as a
    /// JSON array of `{line, name, left, right}` in source order,
    /// without running anything. `hash` of the `name`s joined is a
    /// structural fingerprint of a page's check block, an edited or
    /// deleted check changes it.
    #[native]
    #[effects(doc)]
    pub fn checks<'gc>(_ctx: Ctx<'gc>, source: &str) -> String {
        let list = literate_page::checks::matching(source, None, None);
        serde_json::json!(list
            .iter()
            .map(|c| serde_json::json!({
                "line": c.line, "name": c.name,
                "left": c.left, "right": c.right,
            }))
            .collect::<Vec<_>>())
        .to_string()
    }

    /// `host::report(source)`, run `source`'s `check` lines on a
    /// fresh, session-less VM and return the report as JSON:
    /// `{compileError, results: [{line, name, left, right, ok,
    /// message, operands, draws}], passed, count}`. `operands` is the
    /// values the check compared, `draws` per-operand `draw` output —
    /// `null` where a value draws nothing. `use` lines resolve only through
    /// sources already delivered by `host::read`, read them first, or
    /// they report as missing includes. The graded source's `host::*`
    /// fx emit into a fixture nobody drains: they can't touch this
    /// page's chrome.
    #[native]
    #[effects(doc)]
    pub fn report<'gc>(ctx: Ctx<'gc>, source: &str) -> String {
        let map: std::collections::HashMap<String, String> = io(ctx)
            .input
            .borrow()
            .host
            .reads
            .iter()
            .filter(|r| r.found)
            .map(|r| (r.name.to_lowercase(), r.src.clone()))
            .collect();
        let resolve: std::rc::Rc<dyn Fn(&str) -> Option<String>> =
            std::rc::Rc::new(move |n| map.get(&n.to_lowercase()).cloned());
        let r2 = std::rc::Rc::clone(&resolve);
        let json = match crate::splice_includes(source, move |n| r2(n)) {
            Ok(spliced) => {
                // main thread, inside a game frame: one op budget and the
                // main-thread memory budget for the whole submission
                let rep = crate::run_filtered_with(
                    &spliced,
                    None,
                    None,
                    &resolve,
                    crate::CheckLimits::report(),
                );
                serde_json::json!({
                    "compileError": rep.compile_error,
                    "topLevelError": rep.top_level_error,
                    "results": rep.results.iter().map(|r| serde_json::json!({
                        "line": r.check.line, "name": r.check.name,
                        "left": r.check.left, "right": r.check.right,
                        "ok": r.ok, "message": r.message, "notReached": r.not_reached,
                        // the operand values the check compared — the
                        // example object, not just `message`'s text
                        "operands": r.operands.iter().map(crate::inspect_json).collect::<Vec<_>>(),
                        "draws": r.draws.iter().map(|d| {
                            d.as_ref().map(|ps| crate::live_prims_json(ps))
                        }).collect::<Vec<_>>(),
                        // a failed check's recorded rerun — every statement
                        // it ran with the value each left; `null` for a pass
                        // or a check that can't replay (r[impl check.tape])
                        "tape": r.tape.as_ref().map(crate::tape_json),
                        // ops the check's own call consumed (check.ops)
                        "ops": r.ops,
                    })).collect::<Vec<_>>(),
                    "passed": rep.passed(), "count": rep.check_count(),
                    // the whole run's spend: top level + checks + draws + tapes
                    "ops": rep.ops,
                })
            }
            Err(missing) => serde_json::json!({
                "compileError": format!("missing includes: {}", missing.join(", ")),
                "results": [], "passed": 0, "count": 0,
            }),
        };
        json.to_string()
    }

    /// `host::eval(source, expr)`, run `expr` in a fresh VM over
    /// `source` and return the value as inspect JSON: `{value: …}` or
    /// `{error: "…"}`. `use` lines resolve only through the pages
    /// `host::read` already delivered — read them first. The expr is
    /// appended after the source, so `graph!` and the other reflection
    /// macros see every top-level declaration:
    /// `host::eval(src, "graph!(nand)")` reflects a function on a page
    /// you did not write into data your page can use.
    #[native]
    #[effects(doc)]
    pub fn eval<'gc>(ctx: Ctx<'gc>, source: &str, expr: &str) -> String {
        let map: std::collections::HashMap<String, String> = io(ctx)
            .input
            .borrow()
            .host
            .reads
            .iter()
            .filter(|r| r.found)
            .map(|r| (r.name.to_lowercase(), r.src.clone()))
            .collect();
        let resolve: std::rc::Rc<dyn Fn(&str) -> Option<String>> =
            std::rc::Rc::new(move |n| map.get(&n.to_lowercase()).cloned());
        match crate::eval_expr(source, expr, &resolve) {
            Ok((v, ops)) => {
                serde_json::json!({ "value": crate::inspect_json(&v), "ops": ops })
            }
            Err(e) => serde_json::json!({ "error": e }),
        }
        .to_string()
    }
}

/// Inspect a scene value the way `live_scene` capture does. The
/// `game::draw`/`bounds` family shares it.
fn inspect_scene<'gc>(ctx: Ctx<'gc>, v: Val<'gc>) -> lina::vm::Inspect {
    ctx.inspect(v)
}

/// `[x, y, w, h]` from a rect vec, zero-filling the short. Natives
/// never panic on a short arg.
fn rect4(v: &[f64]) -> [f64; 4] {
    [0, 1, 2, 3].map(|i| v.get(i).copied().unwrap_or(0.0))
}

/// Uniform-fit map: `src` (`[x,y,w,h]` in the scene's own coords)
/// centred into `dst` (`[x,y,w,h]` in field coords), preserving aspect.
/// Page and game spaces are both y-down (no flip) so a scene lands
/// exactly as the page draws it.
fn fit_map(src: &[f64], dst: &[f64]) -> crate::Map {
    let [sx, sy, sw, sh] = rect4(src);
    let [dx, dy, dw, dh] = rect4(dst);
    let (sw, sh) = (sw.max(1e-9), sh.max(1e-9));
    let k = (dw / sw).min(dh / sh);
    crate::Map {
        kx: k,
        ky: k,
        bx: dx + (dw - sw * k) / 2.0 - sx * k,
        by: dy + (dh - sh * k) / 2.0 - sy * k,
    }
}

fn push_walked(ctx: Ctx, ins: &lina::vm::Inspect, m: &crate::Map) {
    if io(ctx).nodraw.get() {
        return;
    }
    let mut prims = Vec::new();
    crate::walk_image_m(ins, m, &mut prims);
    // the retained track lands in the same scene, in call order; for the
    // inspector its nodes carry the `game::draw` call site
    let io = io(ctx);
    let mut scene = io.scene.borrow_mut();
    let from = scene.nodes.len();
    scene.extend(prims.into_iter().map(|p| p.prim));
    if io.inspect.get() {
        if let Some(loc) = ctx.fixture::<lina::vm::fixtures::DebugInfo>().top_loc() {
            for i in from..scene.nodes.len() {
                scene.srcs.push((i, loc));
            }
        }
    }
}

/// `game::draw(node)`. Draw a scene value exactly as it inspects, in
/// its own coordinates (y-down page space). Kits use this when they've
/// already composed in the space they want.
#[native]
#[effects(doc)]
fn draw<'gc>(ctx: Ctx<'gc>, node: Val<'gc>) {
    // `nodraw` skips the scene walk itself, the expensive half of
    // `draw`, not just the push the walk feeds.
    if io(ctx).nodraw.get() {
        return;
    }
    let ins = inspect_scene(ctx, node);
    push_walked(
        ctx,
        &ins,
        &crate::Map {
            kx: 1.0,
            ky: 1.0,
            bx: 0.0,
            by: 0.0,
        },
    );
}

/// `game::draw_in(node, src, dst)`. The page→field bridge: fit `src`
/// (`[x,y,w,h]` in the scene's own coords, e.g. `game::bounds`)
/// uniformly into `dst` (`[x,y,w,h]` in field coords) and walk the
/// node under that map. Both spaces are y-down. The scene lands as
/// the page draws it.
#[native]
#[effects(doc)]
fn draw_in<'gc>(ctx: Ctx<'gc>, node: Val<'gc>, src: NumList, dst: NumList) {
    if io(ctx).nodraw.get() {
        return;
    }
    let ins = inspect_scene(ctx, node);
    push_walked(ctx, &ins, &fit_map(&src.0, &dst.0));
}

/// `game::map_pt(src, dst, x, y)` (the same fit `draw_in` applies to
/// extents, for positions) bare-link hotspots land at their own page
/// coords through it.
#[native]
#[effects(doc)]
fn map_pt<'gc>(_ctx: Ctx<'gc>, src: NumList, dst: NumList, x: PxRight, y: PxDown) -> Vec<f64> {
    let (x, y) = fit_map(&src.0, &dst.0).pt(x.0, y.0);
    vec![x, y]
}

/// `game::bounds(node)` — `[x, y, w, h]` covering everything the scene
/// would draw in its own coords, `y` the top edge; text/prose
/// heights are estimates.
#[native]
#[effects(doc)]
fn bounds<'gc>(ctx: Ctx<'gc>, node: Val<'gc>) -> Vec<f64> {
    crate::walk_bounds(&inspect_scene(ctx, node)).to_vec()
}

/// The `music` module. A score layer over `game::sfx`'s raw zzfx
/// wire table: note names, midi→hz, `Voice` synth templates, pattern
/// strings, and automation ramps. The pieces stay declarative,
/// `music::pattern("D1 .5 D1 .5 …")` reads like the sketch it ports.
#[cfg(feature = "gen")] // only mrt's music shim uses it outside this file
pub(crate) use music::midi_of;

mod midi {
    //! `midi`, permissioned WebMIDI device ports. Enumeration is a
    //! frame-fed snapshot (`input.host.midi`), input is edge events,
    //! and output is an explicit one-frame ask. No callbacks cross the
    //! VM boundary.
    use super::*;

    // r[impl device.midi.state]
    /// `midi::ports()` — the host's current MIDI snapshot: whether the
    /// browser supports WebMIDI, whether this reader has opened access,
    /// every known input/output port's identity, grant and last-known
    /// health. Calling it opts the session into MIDI delivery; it does
    /// not ask for or open device access by itself.
    #[native]
    #[effects(io)]
    pub fn ports<'gc>(ctx: Ctx<'gc>) -> MidiState {
        emit(ctx, GameOut::WantMidi);
        io(ctx).input.borrow().host.midi.clone()
    }

    fn bytes_arg<'gc>(ctx: Ctx<'gc>, bytes: Vec<i64>) -> Option<Vec<u8>> {
        if bytes.is_empty() || bytes.len() > 4096 {
            ctx.warn(&format!("midi: a frame is 1…4096 bytes, got {}", bytes.len()));
            return None;
        }
        let mut out = Vec::with_capacity(bytes.len());
        for b in bytes {
            if !(0..=255).contains(&b) {
                ctx.warn(&format!("midi: byte {b} is outside 0…255 — frame dropped"));
                return None;
            }
            out.push(b as u8);
        }
        Some(out)
    }

    // r[impl device.midi.send]
    /// `midi::send(port, bytes)` — send one byte frame to the output
    /// port whose key is `port` (`"out:<id>"`). The ask is edge-shaped:
    /// it is emitted for the frame that calls it, and the host records
    /// success or failure in the port's health on a later frame.
    #[native]
    #[effects(io)]
    pub fn send<'gc>(ctx: Ctx<'gc>, port: &str, bytes: Vec<i64>) {
        if let Some(bytes) = bytes_arg(ctx, bytes) {
            emit(ctx, GameOut::MidiSend { port: port.into(), bytes });
        }
    }

    fn chan7(_what: &str, v: i64, max: i64) -> Option<u8> {
        Some(v.clamp(0, max) as u8)
    }

    // r[impl device.midi.sugar]
    /// `midi::note_on(port, note, velocity?, channel?)` — the Note On
    /// frame for a 0-based MIDI channel. Velocity and channel clamp
    /// into their 7-bit/4-bit ranges.
    #[native]
    #[effects(io)]
    pub fn note_on<'gc>(ctx: Ctx<'gc>, port: &str, note: i64, velocity: Option<i64>, channel: Option<i64>) {
        let n = chan7("note", note, 127).unwrap_or(60);
        let v = chan7("velocity", velocity.unwrap_or(100), 127).unwrap_or(100);
        let c = chan7("channel", channel.unwrap_or(0), 15).unwrap_or(0);
        emit(ctx, GameOut::MidiSend { port: port.into(), bytes: vec![0x90 | c, n, v] });
    }

    // r[impl device.midi.sugar]
    /// `midi::note_off(port, note, velocity?, channel?)` — the Note Off
    /// frame for a 0-based MIDI channel.
    #[native]
    #[effects(io)]
    pub fn note_off<'gc>(ctx: Ctx<'gc>, port: &str, note: i64, velocity: Option<i64>, channel: Option<i64>) {
        let n = chan7("note", note, 127).unwrap_or(60);
        let v = chan7("velocity", velocity.unwrap_or(0), 127).unwrap_or(0);
        let c = chan7("channel", channel.unwrap_or(0), 15).unwrap_or(0);
        emit(ctx, GameOut::MidiSend { port: port.into(), bytes: vec![0x80 | c, n, v] });
    }

    // r[impl device.midi.sugar]
    /// `midi::cc(port, control, value, channel?)` — one Control Change
    /// frame for a 0-based MIDI channel.
    #[native]
    #[effects(io)]
    pub fn cc<'gc>(ctx: Ctx<'gc>, port: &str, control: i64, value: i64, channel: Option<i64>) {
        let ctl = chan7("control", control, 127).unwrap_or(0);
        let v = chan7("value", value, 127).unwrap_or(0);
        let c = chan7("channel", channel.unwrap_or(0), 15).unwrap_or(0);
        emit(ctx, GameOut::MidiSend { port: port.into(), bytes: vec![0xB0 | c, ctl, v] });
    }
}

mod paperbot {
    //! `paperbot`, a permissioned loopback companion effect port. State is
    //! a frame-fed snapshot, output is an explicit one-frame ask, and the
    //! companion endpoint remains the machine-side safety authority.
    use super::*;

    // r[impl device.paperbot.state]
    /// `paperbot::state()` — the host's current companion snapshot:
    /// transport/grant state, lease ownership, actuator state, newest
    /// timestamped observation, newest ack, and a short audit journal.
    /// Calling it opts the session into delivery; it never opens the
    /// WebSocket or grants the endpoint by itself.
    #[native]
    #[effects(io)]
    pub fn state<'gc>(ctx: Ctx<'gc>) -> PaperbotState {
        emit(ctx, GameOut::WantPaperbot);
        io(ctx).input.borrow().host.paperbot.clone()
    }

    // r[impl device.paperbot.lease]
    /// `paperbot::lease()` — request or renew this page's control lease.
    /// The host derives the writer identity from the session page and
    /// attaches the lease id; the endpoint can still refuse or expire it.
    #[native]
    #[effects(io)]
    pub fn lease<'gc>(ctx: Ctx<'gc>) {
        emit(ctx, GameOut::PaperbotLease);
    }

    /// `paperbot::release()` — release this page's lease if it holds one.
    #[native]
    #[effects(io)]
    pub fn release<'gc>(ctx: Ctx<'gc>) {
        emit(ctx, GameOut::PaperbotRelease);
    }

    /// `paperbot::estop(on)` — assert the endpoint estop, or request its
    /// clearance. Assertion is deliberately not lease-gated; clearance is.
    #[native]
    #[effects(io)]
    pub fn estop<'gc>(ctx: Ctx<'gc>, on: bool) {
        emit(ctx, GameOut::PaperbotEstop { on });
    }

    // r[impl device.paperbot.command]
    /// `paperbot::cmd(seq, v, ttl_ms)` — one actuator-intent ask for this
    /// frame. The host attaches the current writer/lease/actuator/deadline
    /// and refuses locally when this page does not hold the lease; the
    /// companion endpoint validates the same contract again before motion.
    #[native]
    #[effects(io)]
    pub fn cmd<'gc>(ctx: Ctx<'gc>, seq: i64, v: f64, ttl_ms: f64) {
        emit(ctx, GameOut::PaperbotCmd { seq, v, ttl: ttl_ms });
    }
}

mod io {
    //! `io`, keyed off-VM requests: the session's io_uring. An ask
    //! re-emits its request each frame until a reply lands on
    //! `input.host.ios`, then answers it — so a program polls for
    //! completions it never blocks on, and asks any number at once.
    use super::*;

    // r[impl game.io.fetch]
    /// `io::fetch(key, url)`, declare a GET under `key`: `null` while
    /// the request is in flight, the `IoReply` once the host delivers
    /// it (`ok`/`status`/`body` from the response, `error` on refusal
    /// or failure). Keep calling each frame, the host dedupes
    /// re-declared keys to one in-flight request and the reply answers
    /// until `io::clear` retires it.
    #[native]
    #[effects(doc)]
    pub fn fetch<'gc>(ctx: Ctx<'gc>, key: &str, url: &str) -> Option<IoReply> {
        let reply = {
            let inp = io(ctx).input.borrow();
            inp.host.ios.iter().find(|r| r.key == key).cloned()
        };
        match reply {
            Some(r) => Some(r),
            None => {
                emit(
                    ctx,
                    GameOut::IoFetch {
                        key: key.into(),
                        url: url.into(),
                    },
                );
                None
            }
        }
    }

    // r[impl game.io.wait]
    /// `io::wait(key, secs)`, a deadline ask: `null` until `secs` have
    /// passed on the host, then a bare `ok` reply — a pause the program
    /// polls rather than counting frames itself.
    #[native]
    #[effects(doc)]
    pub fn wait<'gc>(ctx: Ctx<'gc>, key: &str, secs: f64) -> Option<IoReply> {
        let reply = {
            let inp = io(ctx).input.borrow();
            inp.host.ios.iter().find(|r| r.key == key).cloned()
        };
        match reply {
            Some(r) => Some(r),
            None => {
                emit(ctx, GameOut::IoWait { key: key.into(), secs });
                None
            }
        }
    }

    // r[impl game.io.reap]
    /// `io::reap()`, every reply the host has delivered this session —
    /// the drain for a program running many asks at once.
    #[native]
    #[effects(doc)]
    pub fn reap<'gc>(ctx: Ctx<'gc>) -> Vec<IoReply> {
        io(ctx).input.borrow().host.ios.clone()
    }

    // r[impl game.io.clear]
    /// `io::clear(key)`, drop the reply under `key` so the next ask
    /// re-fires its request; `io::clear_all()` drops them all.
    #[native]
    #[effects(doc)]
    pub fn clear<'gc>(ctx: Ctx<'gc>, key: &str) {
        emit(
            ctx,
            GameOut::IoClear {
                key: Some(key.into()),
            },
        );
    }

    /// `io::clear_all()`, drop every delivered `io` reply.
    #[native]
    #[effects(doc)]
    pub fn clear_all<'gc>(ctx: Ctx<'gc>) {
        emit(ctx, GameOut::IoClear { key: None });
    }
}

// r[impl game.js.call]
mod js {
    //! `js`, calls into the page's `js` cards: a `js` card holds ES
    //! module source, its first line names it, its exports are this
    //! module's callables. The ask rides the same keyed lane `io` does
    //! — replies land on `input.host.ios` with `kind` `"call"`, so
    //! `io::reap`/`io::clear` cover them too. The other direction is
    //! `Ev::JsNote`: a card pushes notes through its ctx's `emit`,
    //! `game::events()` drains them.
    use super::*;

    /// `js::call(key, card, fn, arg)`, call export `fn` of the `js`
    /// card named `card`: `null` while the call is in flight, the
    /// `IoReply` (`kind` `"call"`, `body` the JSON-encoded result)
    /// once the host delivers it. Keep calling each frame; the host
    /// dedupes re-declared keys to one in-flight call and the reply
    /// answers until `io::clear` retires it. `arg` is the caller's
    /// wire form — JSON text for structured payloads.
    #[native]
    #[effects(doc)]
    pub fn call<'gc>(
        ctx: Ctx<'gc>,
        key: &str,
        card: &str,
        func: &str,
        arg: &str,
    ) -> Option<IoReply> {
        let reply = {
            let inp = io(ctx).input.borrow();
            inp.host
                .ios
                .iter()
                .find(|r| r.key == key && r.kind == "call")
                .cloned()
        };
        match reply {
            Some(r) => Some(r),
            None => {
                emit(
                    ctx,
                    GameOut::JsCall {
                        key: key.into(),
                        card: card.into(),
                        func: func.into(),
                        arg: arg.into(),
                    },
                );
                None
            }
        }
    }
}

mod music {
    use super::Voice;
    use crate::GameOut;
    use lina::native;
    use lina::vm::conversion::{LinaType, TypeError};
    use lina::vm::{Ctx, Hz, Registry, Secs, St, Ty, Val};

    /// A `Pat` argument read in place. `fire` runs every frame for every
    /// voice, and converting a `Pat` to Rust copies its whole hap vector
    /// (each `tok`/`tag`/`col` string) on every call. This reads `period`
    /// and each hap's `t` from the instance and converts only the haps
    /// that fire. Typechecks as `Pat`.
    pub struct PatRef<'gc>(lina::vm::Instance<'gc>);

    impl<'gc> LinaType<'gc> for PatRef<'gc> {
        fn lina_ty(reg: &Registry) -> Option<Ty> {
            <super::Pat as LinaType<'gc>>::lina_ty(reg)
        }
        fn from_value(_: Ctx<'gc>, v: Val<'gc>) -> Result<Self, TypeError> {
            v.as_instance().map(PatRef).ok_or_else(|| TypeError {
                expected: "Pat".into(),
                got: format!("{v:?}"),
            })
        }
        fn into_value(self, _: Ctx<'gc>) -> Val<'gc> {
            Val::Instance(self.0)
        }
    }

    /// A float field of an instance (`Pat.period` is field 0, `Hap.t` is
    /// field 0. `LinaStruct` lays fields out in declaration order).
    fn float_field(v: Val<'_>, i: usize) -> Option<f64> {
        let inst = v.as_instance()?;
        let inst = inst.0.borrow();
        match inst.fields.as_slice().get(i)? {
            Val::Float(f) => Some(*f),
            Val::Int(n) => Some(*n as f64),
            _ => None,
        }
    }

    /// A note given as a midi int or a name. `"Bb0"`, `"F#3"`, `"D1"`.
    /// `lina_ty` is `None` so either literal typechecks.
    pub enum NoteArg {
        Midi(i64),
        Named(String),
    }

    impl<'gc> LinaType<'gc> for NoteArg {
        fn lina_ty(_: &Registry) -> Option<Ty> {
            None
        }
        fn from_value(_: Ctx<'gc>, v: Val<'gc>) -> Result<Self, lina::vm::conversion::TypeError> {
            match v {
                Val::Int(i) => Ok(NoteArg::Midi(i)),
                Val::Str(s) => Ok(NoteArg::Named(s.as_str().to_string())),
                other => Err(TypeError {
                    expected: "note name or midi int".into(),
                    got: format!("{other:?}"),
                }),
            }
        }
        fn into_value(self, ctx: Ctx<'gc>) -> Val<'gc> {
            match self {
                NoteArg::Midi(i) => Val::Int(i),
                NoteArg::Named(s) => Val::Str(ctx.intern(&s)),
            }
        }
    }

    /// `A-G` + `#`/`b` accidentals + octave digit → midi (`C4` is 60,
    /// `Bb0` is 22, Sonic Pi's `:e2` is 40).
    pub(crate) fn midi_of(name: &str) -> Option<i64> {
        let b = name.as_bytes();
        let mut semi = match b.first()?.to_ascii_uppercase() {
            b'C' => 0,
            b'D' => 2,
            b'E' => 4,
            b'F' => 5,
            b'G' => 7,
            b'A' => 9,
            b'B' => 11,
            _ => return None,
        };
        let mut i = 1;
        // '#'/'+'/'s' sharpen, 'b' flattens, `note_name` spells sharps
        // as `ds`, `fs`… so both forms must parse
        while i < b.len() && matches!(b[i], b'#' | b'b' | b'+' | b's') {
            semi += if b[i] == b'b' { -1 } else { 1 };
            i += 1;
        }
        let oct: i64 = name[i..].parse().ok()?;
        Some((oct + 1) * 12 + semi)
    }

    pub(crate) fn midi_arg(note: &NoteArg) -> Result<i64, String> {
        match note {
            NoteArg::Midi(i) => Ok(*i),
            // `.add` on a numeric-token pattern emits e.g. "36", a
            // bare number string is a midi value, not a name.
            NoteArg::Named(s) => midi_of(s)
                .or_else(|| s.trim().parse::<f64>().ok().map(|f| f.round() as i64))
                .ok_or_else(|| format!("unknown note {s:?}")),
        }
    }

    /// `music::midi("Bb0")` → midi int; a midi int passes through.
    /// A bad name warns and gives −1, the rest sentinel, so the caller
    /// plays silence there rather than ending the session. (`note` is
    /// the strudel `Pat` constructor now, this is the name→number
    /// form.)
    #[native]
    #[effects()]
    pub fn midi<'gc>(ctx: Ctx<'gc>, note: NoteArg) -> i64 {
        match midi_arg(&note) {
            Ok(m) => m,
            Err(e) => {
                ctx.warn(&format!("{e} — a rest"));
                -1
            }
        }
    }

    /// `music::notes("E3 G3 B3 D4")` → `[int]`, a chord or melody as a
    /// list of midis. An unknown name warns and is skipped; the rest
    /// of the list still plays.
    #[native]
    #[effects()]
    pub fn notes<'gc>(ctx: Ctx<'gc>, spec: &str) -> Vec<i64> {
        let mut out = Vec::new();
        for tok in spec.split(|c: char| c.is_whitespace() || c == '|' || c == ',') {
            if tok.is_empty() {
                continue;
            }
            match midi_of(tok) {
                Some(m) => out.push(m),
                None => ctx.warn(&format!("notes: unknown note {tok:?} — skipped")),
            }
        }
        out
    }

    /// `music::pattern("D1 .5 D1 .5 F1 .25")` → `Pat` — `(note, beats)`
    /// pairs laid out in **beats** where `pat` counts cycles: `period`
    /// is the score's total length and each step is a hap with `len`
    /// its beat count. `R`, `r`, `_`, `.` and `rest` steps fire as haps
    /// with `midi` −1, play loops test `h.midi >= 0` and the viz reads
    /// the whole step list from `p.haps`. `|` and `,` are ignored so
    /// bar lines stay readable, and every `Pat` combinator applies,
    /// `score.every(8, |p| p.transpose(12st))`, `score.fire(prev, t)`.
    /// Counts can carry `b`/`beat`/`meas`/`phrase` (`"e5 1b g5 1meas"`).
    /// A bad token warns and plays a rest; a missing count warns and
    /// gets 1b, a mangled score plays what it can, never ends the run.
    #[native]
    #[effects()]
    pub fn pattern<'gc>(ctx: Ctx<'gc>, spec: &str) -> Pat {
        let words = score_words(spec);
        let mut toks = words.iter().peekable();
        let mut out = Vec::new();
        let mut t = 0.0;
        while let Some(&(n, at, end)) = toks.next() {
            let midi = match midi_of(n) {
                Some(m) => m,
                None if matches!(n, "R" | "r" | "_" | "." | "rest") => -1,
                None => {
                    ctx.warn(&format!("pattern: unknown note {n:?} — a rest plays there"));
                    -1
                }
            };
            // peek so a missing count doesn't eat the next note as its
            // (unparseable) count
            let d = match toks.peek().and_then(|d| beat_count(d.0)) {
                Some(d) => {
                    toks.next();
                    d
                }
                None => {
                    ctx.warn(&format!("pattern: {n:?} needs a beat count — giving it 1b"));
                    1.0
                }
            };
            // a score is a pattern: same ceilings the parser and the
            // combinators live under, so `e5 1e300b` can't mint a
            // period that breaks every downstream tile
            if !d.is_finite() || d <= 0.0 {
                ctx.warn(&format!("pattern: bad beat count {d} — skipping {n:?}"));
                continue;
            }
            if t + d > MAX_PAT_PERIOD {
                ctx.warn(&format!(
                    "pattern: score past {MAX_PAT_PERIOD} beats — truncated"
                ));
                break;
            }
            out.push(Hap {
                t,
                len: d,
                tok: n.to_string(),
                midi,
                tok_at: at as i64,
                tok_end: end as i64,
                ..Default::default()
            });
            t += d;
            if out.len() >= MAX_PAT_HAPS {
                ctx.warn(&format!("pattern: >{MAX_PAT_HAPS} steps — truncated"));
                break;
            }
        }
        if t <= 0.0 {
            if !spec.trim().is_empty() {
                ctx.warn("pattern: nothing playable — silence");
            }
            return score_from(spec, 1.0, out); // an empty 1-beat loop: silence, valid period
        }
        score_from(spec, t, out)
    }

    /// A score's tokens with their char spans — split on blanks, `|`
    /// and `,` (bar lines are free). The spans are what the host's glow
    /// boxes, so they count chars the way the editor does.
    pub(crate) fn score_words(spec: &str) -> Vec<(&str, usize, usize)> {
        let mut out = Vec::new();
        let mut start: Option<(usize, usize)> = None; // (byte, char)
        let mut ci = 0;
        for (bi, c) in spec.char_indices() {
            let sep = c.is_whitespace() || c == '|' || c == ',';
            match (sep, start) {
                (true, Some((b0, c0))) => {
                    out.push((&spec[b0..bi], c0, ci));
                    start = None;
                }
                (false, None) => start = Some((bi, ci)),
                _ => {}
            }
            ci += 1;
        }
        if let Some((b0, c0)) = start {
            out.push((&spec[b0..], c0, ci));
        }
        out
    }

    /// A beat count in a `pattern` score: a bare number, or one
    /// suffixed `b`/`beat`, `meas` (4 beats), `phrase` (16 beats).
    /// Inside a pattern string `b` is the beat, the notation abuse
    /// `units.rs` jokes about (`1b` in Mimas source is a bit).
    fn beat_count(tok: &str) -> Option<f64> {
        let (num, mult) = if let Some(n) = tok.strip_suffix("meas") {
            (n, 4.0)
        } else if let Some(n) = tok.strip_suffix("phrase") {
            (n, 16.0)
        } else if let Some(n) = tok.strip_suffix("beat") {
            (n, 1.0)
        } else if let Some(n) = tok.strip_suffix('b') {
            (n, 1.0)
        } else {
            (tok, 1.0)
        };
        num.parse::<f64>()
            .ok()
            .map(|d| d * mult)
            .filter(|d| *d > 0.0)
    }

    /// midi → hz, `music::hz(music::midi("A4"))` is 440Hz.
    #[native]
    #[effects()]
    pub fn hz<'gc>(_ctx: Ctx<'gc>, midi: i64) -> Hz {
        Hz(440.0 * 2f64.powf((midi - 69) as f64 / 12.0))
    }

    /// Semitones → playback rate for `game::sample_at`,
    /// `music::rate(7st)` is ≈1.5 (a fifth up).
    #[native]
    #[effects()]
    pub fn rate<'gc>(_ctx: Ctx<'gc>, semitones: St) -> f64 {
        2f64.powf(semitones.0 / 12.0)
    }

    /// Build a zzfx `Voice`, a synthesized instrument carrying timbre,
    /// not a note: `shape` is the waveform (0 sine … 2 saw, 5 square,
    /// 4 noise), `curve` bends it (0 square, 1 pure, 2 pointy), `attack`/
    /// `sustain`/`release` are times, `sustain_lvl` the held level,
    /// `cut_hz` a low-pass cutoff (0 for none). Feed the voice to
    /// `music::play`/`play_with`/`play_for`, or tweak a slot the
    /// mutators don't cover via `v.params[i]`.
    /// For a struck-string feel use sustain 0, the note then decays
    /// through `release`, like a held piano key.
    #[native]
    #[effects()]
    pub fn synth<'gc>(
        _ctx: Ctx<'gc>,
        shape: f64,
        curve: f64,
        attack: Secs,
        sustain: Secs,
        sustain_lvl: f64,
        release: Secs,
        cut_hz: Hz,
    ) -> Voice {
        Voice {
            params: synth_table(
                shape,
                curve,
                attack.0,
                sustain.0,
                sustain_lvl,
                release.0,
                cut_hz.0,
            ),
        }
    }

    fn synth_table(
        shape: f64,
        curve: f64,
        attack: f64,
        sustain: f64,
        sustain_lvl: f64,
        release: f64,
        cut_hz: f64,
    ) -> Vec<f64> {
        let mut t = vec![0.0; 21];
        t[0] = 0.4;
        // slot 1 is a *multiplicative* pitch jitter. 0.05 is ±86
        // cents, musically sour; ~0.0012 stays inside ±2 cents. Keep
        // higher values for percussion only.
        t[1] = 0.0012;
        t[3] = attack;
        t[4] = sustain;
        t[5] = release;
        t[6] = shape;
        t[7] = curve;
        t[17] = sustain_lvl;
        if cut_hz > 0.0 {
            t[20] = -cut_hz;
        }
        t
    }

    /// A synth with a real ADSR, the way strudel/superdough shape a note:
    /// `attack` ramps to full, `decay` falls to `sustain_lvl` (0..1),
    /// the level holds for as long as the note is held, then `release`
    /// fades it. Give it to `music::play_for`, which supplies the hold
    /// from the note's length. (`synth` is the older fixed-length
    /// pluck, `sustain` there is a time, not a level.)
    #[native]
    #[effects()]
    pub fn adsr<'gc>(
        _ctx: Ctx<'gc>,
        shape: f64,
        curve: f64,
        attack: Secs,
        decay: Secs,
        sustain_lvl: f64,
        release: Secs,
        cut_hz: Hz,
    ) -> Voice {
        // a level of exactly 0 reads as "unset" to the zzfx engine (a click,
        // not a note), a thousandth is silent enough
        let mut t = synth_table(
            shape,
            curve,
            attack.0,
            0.0,
            sustain_lvl.max(0.001),
            release.0,
            cut_hz.0,
        );
        t[18] = decay.0;
        Voice { params: t }
    }

    /// Set slot `i` of `v.params`, padding with 0.0 as needed.
    fn slot(v: &mut Voice, i: usize, x: f64) -> Voice {
        while v.params.len() <= i {
            v.params.push(0.0);
        }
        v.params[i] = x;
        v.clone()
    }

    /// `v.freq(480Hz)`, the carrier pitch. For notes played through
    /// `play`/`play_for`/`play_with` the note sets this slot per hit;
    /// bake it in for effects emitted with `music::sfx`.
    #[native]
    #[effects()]
    pub fn freq<'gc>(_ctx: Ctx<'gc>, mut v: Voice, hz: Hz) -> Voice {
        slot(&mut v, 2, hz.0)
    }

    /// `v.vol(0.5)`, the voice's base volume; `play_with`'s `amp`
    /// arg still overrides per hit.
    #[native]
    #[effects()]
    pub fn vol<'gc>(_ctx: Ctx<'gc>, mut v: Voice, x: f64) -> Voice {
        slot(&mut v, 0, x)
    }

    /// `v.jitter(0.05)`, random pitch spread per hit. Keep it ~0
    /// (±86 cents at 0.05 is musically sour) unless the sound wants
    /// scatter, percussion and zaps take more.
    #[native]
    #[effects()]
    pub fn jitter<'gc>(_ctx: Ctx<'gc>, mut v: Voice, x: f64) -> Voice {
        slot(&mut v, 1, x)
    }

    /// `v.slide(-0.4)`, pitch sweep per tick: negative dives
    /// (lasers, falls), positive rises (risers, score pings).
    #[native]
    #[effects()]
    pub fn slide<'gc>(_ctx: Ctx<'gc>, mut v: Voice, x: f64) -> Voice {
        slot(&mut v, 8, x)
    }

    /// `v.noise(0.6)`, mix in noise: impacts, hats, explosions.
    #[native]
    #[effects()]
    pub fn noise<'gc>(_ctx: Ctx<'gc>, mut v: Voice, x: f64) -> Voice {
        slot(&mut v, 13, x)
    }

    /// `v.echo(0.25)`, feedback echo amount; the tail rings back
    /// through the zzfx delay.
    #[native]
    #[effects()]
    pub fn echo<'gc>(_ctx: Ctx<'gc>, mut v: Voice, x: f64) -> Voice {
        slot(&mut v, 16, x)
    }

    /// `v.modu(30.0)`, pitch modulation depth (vibrato/chiptune
    /// warble); zzfx's modulation slot.
    #[native]
    #[effects()]
    pub fn modu<'gc>(_ctx: Ctx<'gc>, mut v: Voice, x: f64) -> Voice {
        slot(&mut v, 14, x)
    }

    /// `v.sustain_lvl(0.8)`, the held level while `sustain` runs
    /// (0 collapses the note to a click, that's usually a bug,
    /// `adsr` clamps it to a whisper).
    #[native]
    #[effects()]
    pub fn sustain_lvl<'gc>(_ctx: Ctx<'gc>, mut v: Voice, x: f64) -> Voice {
        slot(&mut v, 17, x)
    }

    /// Emit a voice exactly as built, the effect emit: `music::sfx`
    /// plays the table verbatim (a fixed `freq`, a slide, noise) where
    /// `play`/`play_for`/`play_with` would write a note into it.
    /// `room` is the optional wet-bus send 0..1.
    #[native]
    #[effects(io)]
    pub fn sfx<'gc>(ctx: Ctx<'gc>, v: Voice, room: Option<f64>) {
        let mut t = v.params;
        while t.len() < 21 {
            t.push(0.0);
        }
        super::emit(
            ctx,
            GameOut::Sfx {
                params: t,
                room: room.unwrap_or(0.0),
            },
        );
    }

    /// Play `note` held for `secs` seconds on an `adsr` table: attack and
    /// decay run first, the sustain level holds for whatever is left of
    /// `secs`, then release. A note shorter than attack+decay is cut in
    /// the decay and released from wherever it got to, like a keyboard.
    /// `amp` is the volume, `cut_hz` (>0) the low-pass cutoff, `room`
    /// the optional wet-bus send 0..1, pass a hap's `h.room`.
    #[native]
    #[effects(io)]
    pub fn play_for<'gc>(
        ctx: Ctx<'gc>,
        table: Voice,
        note: NoteArg,
        amp: f64,
        cut_hz: Hz,
        secs: Secs,
        room: Option<f64>,
    ) -> bool {
        let mut t = table.params;
        while t.len() < 21 {
            t.push(0.0);
        }
        let attack = t[3].max(0.0);
        let decay = t[18].max(0.0);
        let held = (secs.0 - attack).max(0.0);
        if held < decay {
            t[18] = held;
            t[4] = 0.0;
        } else {
            t[4] = held - decay;
        }
        hit(ctx, t, &note, Some(amp), Some(cut_hz.0), room)
    }

    /// A bad note warns and plays silence, a livecoding slip shouldn't
    /// end the run; a negative midi is a deliberate rest.
    fn hit<'gc>(
        ctx: Ctx<'gc>,
        mut t: Vec<f64>,
        note: &NoteArg,
        amp: Option<f64>,
        cut: Option<f64>,
        room: Option<f64>,
    ) -> bool {
        let m = match midi_arg(note) {
            Ok(m) => m,
            Err(e) => {
                ctx.warn(&format!("{e} — silence"));
                return true;
            }
        };
        if m < 0 {
            return true; // a pattern rest, no sound
        }
        while t.len() < 21 {
            t.push(0.0);
        }
        t[2] = 440.0 * 2f64.powf((m - 69) as f64 / 12.0);
        if let Some(a) = amp {
            t[0] = a;
        }
        if let Some(c) = cut {
            if c > 0.0 {
                t[20] = -c;
            }
        }
        super::emit(
            ctx,
            GameOut::Sfx {
                params: t,
                room: room.unwrap_or(0.0),
            },
        );
        true
    }

    /// Play `note` on a `synth` table, name or midi int. Emits a
    /// `game::sfx` with the table's own volume and cutoff. `room` is
    /// the optional wet-bus send 0..1.
    #[native]
    #[effects(io)]
    pub fn play<'gc>(ctx: Ctx<'gc>, table: Voice, note: NoteArg, room: Option<f64>) -> bool {
        hit(ctx, table.params, &note, None, None, room)
    }

    /// `play` with per-hit overrides, `amp` replaces the table's
    /// volume, `cut_hz` (>0) its low-pass cutoff, `room` the optional
    /// wet-bus send 0..1. Automation like `cutoff -> 1200Hz over 4
    /// bars` lands here: pass a `music::ramp`.
    #[native]
    #[effects(io)]
    pub fn play_with<'gc>(
        ctx: Ctx<'gc>,
        table: Voice,
        note: NoteArg,
        amp: f64,
        cut_hz: Hz,
        room: Option<f64>,
    ) -> bool {
        hit(ctx, table.params, &note, Some(amp), Some(cut_hz.0), room)
    }

    /// Linear ramp, `music::ramp(350.0, 1200.0, t0, span, t)` holds
    /// `lo` until `t0`, reaches `hi` `span` later, clamps outside.
    #[native]
    #[effects()]
    pub fn ramp<'gc>(_ctx: Ctx<'gc>, lo: f64, hi: f64, t0: f64, span: f64, t: f64) -> f64 {
        if span <= 0.0 {
            return hi;
        }
        let u = ((t - t0) / span).clamp(0.0, 1.0);
        lo + (hi - lo) * u
    }

    // ===== mini-notation. `Pat` values in cycle units =====
    //
    // `music::pat("<0 2 [4 6](3,4,2) 3*2>")` expands a pattern string
    // into a `Pat`. `{ period, haps }`, each hap a `(t, len, tok)`
    // event positioned in cycles. The combinators are Pat methods, so
    // strudel chains port nearly verbatim:
    //   music::pat("bd*2").mask("<x@7 ~>/8")
    //   music::pat("<eb4 d4 c4 b3>/2").struct("[~ x]*2").every(2, -0.125, 0.0)
    // Supported in strings: `a b` shares, `~` rests, `[…]` subdivide,
    // `<…>` per-cycle alternation, `a, b` stack, `a|b` per-cycle
    // deterministic pick, `*`/`!`/`/` speed, `@` weight, `(p,s,r)`
    // euclid, `?` degrade, `tok:n` verbatim.
    use super::{Hap, Pat};
    use lina::vm::api::LitFault;

    /// Combinators work on `Vec<Hap>` directly, `t`/`len`/`tok`/`tag`
    /// all ride along, so transforms never have to know which fields a
    /// downstream consumer reads.
    type Haps = Vec<Hap>;

    // ----- native-work bounds ------------------------------------------
    //
    // Every loop in this module runs inside one `#[native]` call, the
    // VM's op budget decrements per bytecode op and can't see inside
    // these, so each merge/expand/fire carries its own ceiling and
    // reports excess through `or_warn` (the receiver survives, the page
    // keeps playing).

    /// A merged/replicated pattern's period in cycles — the parser's
    /// own [`crate::pat::MAX_PERIOD`], applied to combinator output.
    const MAX_PAT_PERIOD: f64 = 4096.0;
    /// Haps a `Pat` may carry, bounds `tile` output and every merge.
    const MAX_PAT_HAPS: usize = 65_536;
    /// Replications one combinator may schedule (per × haps would
    /// otherwise need `MAX_PAT_HAPS` inner-loop checks).
    const MAX_PAT_REPS: i64 = 16_384;
    /// Inner-iteration budget for coverage merges, `covered`/`covering`
    /// scan the mask linearly, so `reps × haps × mask` is the real work.
    const MAX_PAT_WORK: usize = 8_000_000;
    /// Onsets one `fire` call may return, also the backstop against
    /// float pathology (`k` stalling below `now` at extreme spans).
    const MAX_FIRE_HAPS: usize = 16_384;
    /// Repeats of one hap `fire` may scan, caps empty iterations a
    /// `prev ≪ 0` window would otherwise burn before the first push.
    const MAX_FIRE_SPAN: i64 = 4096;
    /// Echo taps `p.delay(d, taps)` builds.
    const MAX_DELAY_TAPS: i64 = 64;

    fn haps(v: Vec<crate::pat::Hap>) -> Haps {
        v.into_iter()
            .map(|h| {
                let midi = midi_of(&h.tok).unwrap_or(-1);
                Hap {
                    t: h.start,
                    len: h.len,
                    tok: h.tok,
                    midi,
                    tok_at: h.at as i64,
                    tok_end: h.end as i64,
                    ..Default::default()
                }
            })
            .collect()
    }

    /// Swap a hap's payload, re-deriving `midi`, the transforms that
    /// rewrite `tok` go through this so the field never goes stale.
    fn retok(h: &Hap, tok: String) -> Hap {
        let midi = midi_of(&tok).unwrap_or(-1);
        Hap {
            tok,
            midi,
            ..h.clone()
        }
    }

    fn parse_pat(s: &str) -> Result<(f64, Haps), String> {
        let (per, v) = crate::pat::expand_str(s)?;
        Ok((per as f64, haps(v)))
    }

    fn unpat(p: &Pat) -> Haps {
        p.haps.clone()
    }

    /// A pattern over `haps` that remembers `spec`, every combinator
    /// hands its receiver's spec through, so `note("…").add(…)` still
    /// knows the string its haps point into.
    fn repat(src: &Pat, period: f64, haps: Haps) -> Pat {
        Pat {
            period,
            haps,
            spec: src.spec.clone(),
            score: src.score.clone(),
        }
    }
    /// A fresh pattern from a mini-notation string.
    fn pat_from(spec: &str, period: f64, haps: Haps) -> Pat {
        Pat {
            period,
            haps,
            spec: spec.to_string(),
            score: String::new(),
        }
    }
    /// A fresh pattern from a score string.
    fn score_from(score: &str, period: f64, haps: Haps) -> Pat {
        Pat {
            period,
            haps,
            spec: String::new(),
            score: score.to_string(),
        }
    }

    /// `per` replications of a `base`-period pattern, the tile count
    /// every merge loop schedules. Errors rather than truncating: a
    /// half-tiled merge is a *wrong* pattern, while an error warns and
    /// keeps the receiver.
    fn reps_for(per: f64, base: f64) -> Result<i64, String> {
        if !(base.is_finite() && base > 0.0) {
            return Err(format!("period {base} can't tile"));
        }
        let reps = (per / base).round();
        if !reps.is_finite() || reps < 0.0 || reps > MAX_PAT_REPS as f64 {
            return Err(format!("merge needs {reps} replications (max {MAX_PAT_REPS})"));
        }
        Ok(reps as i64)
    }

    /// Pre-flight bound for `reps × haps` pushes, the check is before
    /// the loop so no iteration budget depends on float behavior.
    fn fits(reps: i64, haps: usize) -> Result<(), String> {
        if (reps.max(0) as usize).saturating_mul(haps) > MAX_PAT_HAPS {
            return Err(format!("merge would emit >{MAX_PAT_HAPS} haps"));
        }
        Ok(())
    }

    /// Pre-flight bound on total inner iterations (not just output).
    fn works(units: usize) -> Result<(), String> {
        if units > MAX_PAT_WORK {
            return Err("merge needs too much work".to_string());
        }
        Ok(())
    }

    /// Recoverable pattern failures land here: warn at the call site
    /// and hand back `keep`, a garbled spec plays the untransformed
    /// pattern (or a constructor's silence) rather than ending the run.
    fn or_warn<'gc>(ctx: Ctx<'gc>, r: Result<Pat, String>, keep: Pat) -> Pat {
        match r {
            Ok(p) => p,
            Err(e) => {
                ctx.warn(&format!("{e} — kept as-is"));
                keep
            }
        }
    }

    fn lcm_i(a: i64, b: i64) -> i64 {
        let (mut x, mut y) = (a.abs(), b.abs());
        while y != 0 {
            (x, y) = (y, x % y);
        }
        let g = x.max(1);
        a.abs() / g * b.abs()
    }

    fn do_late(evts: &Haps, period: f64, d: f64) -> Haps {
        let mut out: Haps = evts
            .iter()
            .map(|h| Hap {
                t: (h.t + d).rem_euclid(period),
                ..h.clone()
            })
            .collect();
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        out
    }

    fn do_transpose(evts: &Haps, amt: f64) -> Haps {
        evts.iter()
            .map(|h| retok(h, shift_tok(&h.tok, amt)))
            .collect()
    }

    /// Expand a mini-notation string → `Pat`. A malformed spec warns at
    /// the call site and gives a one-cycle rest, silence, not a halt.
    #[native]
    #[effects()]
    pub fn pat<'gc>(ctx: Ctx<'gc>, s: &str) -> Pat {
        match parse_pat(s) {
            Ok((per, h)) => pat_from(s, per, h),
            Err(e) => {
                ctx.warn(&format!("pat: {e} — silence"));
                pat_from(s, 1.0, Vec::new())
            }
        }
    }

    // r[impl pat.literal.checked]
    /// The compile-time check behind every mini-notation literal,
    /// `pat("…")`, `pat"…"`, `.mask("…")`, `.color("…")`, …: a literal
    /// that doesn't parse is a compile error pointing into the string,
    /// where the runtime path can only warn and play silence. Computed
    /// strings keep the runtime path.
    fn valid_pat(args: &[shared::Literal]) -> Result<(), LitFault> {
        match args.first() {
            Some(shared::Literal::Str(s)) => pat_fault(s),
            _ => Ok(()),
        }
    }
    fn pat_fault(s: &str) -> Result<(), LitFault> {
        crate::pat::expand_str_at(s)
            .map(|_| ())
            .map_err(|(msg, at)| LitFault::in_str(msg, 0, s, at))
    }
    /// `.adsr("a:d:s:r")` / `.add("0,7")` / `.room("<.2 .5>")`, a
    /// control spec is `:`-joined patterns of numbers; each piece is
    /// checked like a pattern. A bare number never reaches a validator
    /// (it's not a string literal).
    fn valid_ctl(args: &[shared::Literal]) -> Result<(), LitFault> {
        let Some(shared::Literal::Str(s)) = args.first() else {
            return Ok(());
        };
        let mut at = 0;
        for seg in split_top(s, ':') {
            if let Err(f) = pat_fault(&seg) {
                return Err(f.shifted(at));
            }
            at += seg.chars().count() + 1;
        }
        Ok(())
    }
    /// `music::pattern("E5 .25b R 1b")`, every token must be a note or
    /// rest followed by a beat count; the runtime warns and plays a rest
    /// where this errors.
    fn valid_score(args: &[shared::Literal]) -> Result<(), LitFault> {
        let Some(shared::Literal::Str(s)) = args.first() else {
            return Ok(());
        };
        let words = score_words(s);
        let mut it = words.iter();
        while let Some(&(n, at, end)) = it.next() {
            if midi_of(n).is_none() && !matches!(n, "R" | "r" | "_" | "." | "rest") {
                return Err(LitFault::span(format!("{n:?} isn't a note"), 0, (at, end)));
            }
            match it.next() {
                Some(&(d, dat, dend)) if beat_count(d).is_none() => {
                    return Err(LitFault::span(
                        format!("{d:?} isn't a beat count"),
                        0,
                        (dat, dend),
                    ));
                }
                Some(_) => {}
                None => {
                    return Err(LitFault::span(
                        format!("{n:?} needs a beat count"),
                        0,
                        (at, end),
                    ));
                }
            }
        }
        Ok(())
    }
    macro_rules! validators {
        ($($name:literal => $f:ident),* $(,)?) => {$(
            lina::vm::inventory::submit! {
                lina::vm::api::NativeValidator {
                    path: concat!(module_path!(), "::", $name),
                    validate: $f,
                }
            }
        )*};
    }
    validators! {
        "pat" => valid_pat,
        "note" => valid_pat,
        "s" => valid_pat,
        "__lit_pat" => valid_pat,
        "mask" => valid_pat,
        "structure" => valid_pat,
        "color" => valid_pat,
        "sound" => valid_pat,
        "add" => valid_ctl,
        "room" => valid_ctl,
        "adsr_pat" => valid_ctl,
        "pattern" => valid_score,
    }

    // r[impl lina.str.tagged]
    /// `pat"bd*2 <cp hh>"`, the tagged literal. The parser lowers
    /// `tag"…"` to `__lit_tag("…")`, so this is `music::pat` under the
    /// name the tag resolves to, in the prelude (no `use music` needed)
    /// and checked at compile time like any literal call. A `Pat` whose
    /// haps are exactly this string's expansion prints back as the same
    /// literal (`repr`), which is what lets a grid edit round-trip.
    #[native]
    #[effects()]
    pub fn __lit_pat<'gc>(ctx: Ctx<'gc>, s: &str) -> Pat {
        pat(ctx, s)
    }

    /// `music::note("c2, eb3 g3 [bb3 c4]")`, strudel's `note()`: the
    /// mini-notation constructor for pitch patterns, the same expansion
    /// as `pat`. (The name→midi helper moved to `music::midi`.) A token
    /// that isn't a note warns, `s()` is where sample names are meant.
    #[native]
    #[effects()]
    pub fn note<'gc>(ctx: Ctx<'gc>, spec: &str) -> Pat {
        let p = pat(ctx, spec);
        for h in &p.haps {
            if h.midi < 0
                && h.tok.parse::<f64>().is_err()
                && !matches!(h.tok.as_str(), "~" | "R" | "r" | "_" | "." | "rest")
            {
                ctx.warn(&format!("note: {:?} isn't a note — a rest", h.tok));
            }
        }
        p
    }

    /// `music::s("bd sd hh")`, strudel's `s()`: the same expansion as
    /// `pat`, named for the sample strings it usually carries.
    #[native]
    #[effects()]
    pub fn s<'gc>(ctx: Ctx<'gc>, spec: &str) -> Pat {
        pat(ctx, spec)
    }

    /// bjorklund, `music::euclid(3, 8, 0)` → `[bool]` hits.
    #[native]
    #[effects()]
    pub fn euclid<'gc>(_ctx: Ctx<'gc>, pulses: i64, steps: i64, rot: i64) -> Vec<bool> {
        crate::pat::euclid(pulses, steps, rot)
    }

    /// `p.fire(prev, now)` → onsets due in `(prev, now]` (cycles),
    /// the absolute-time haps to play this frame. This is the whole
    /// per-voice scheduler: `for h in p.fire(w.prev, cyc) { … }`.
    ///
    /// The per-hap loop is derived-bounded, not condition-bounded: the
    /// k range is computed up front from the window, so a degenerate
    /// period (zero, negative, non-finite, or one so small the float
    /// product `k·period` plateaus below `now`) can't spin forever.
    /// The answer itself is also capped, a wide window over a dense
    /// pattern returns the first [`MAX_FIRE_HAPS`] onsets plus a warn.
    #[native]
    #[effects()]
    pub fn fire<'gc>(ctx: Ctx<'gc>, p: PatRef<'gc>, prev: f64, now: f64) -> Vec<Hap> {
        let mut out = Vec::new();
        let period = float_field(Val::Instance(p.0), 0).unwrap_or(f64::NAN);
        if !(period.is_finite() && period > 0.0)
            || !prev.is_finite()
            || !now.is_finite()
            || now < prev
        {
            return out; // degenerate pattern or window, silence
        }
        let haps_val = p.0 .0.borrow().fields.as_slice().get(1).copied();
        let Some(haps) = haps_val.and_then(|v| v.as_untyped_array(ctx)) else {
            return out;
        };
        // fields 2/3 are `spec`/`score` — the string the due haps' spans
        // index. A due hap with a span emits a `HapDue` effect: the host's
        // glow boxes that token. Telemetry like `warn`, not a world effect.
        let spec: Option<String> = {
            let inst = p.0 .0.borrow();
            let text = |i: usize| {
                inst.fields
                    .as_slice()
                    .get(i)
                    .copied()
                    .and_then(|v| v.as_str())
                    .map(|s| s.as_str().to_string())
                    .filter(|s| !s.is_empty())
            };
            text(2).or_else(|| text(3))
        };
        let haps = haps.0.borrow();
        let mut truncated = false;
        'haps: for &hv in haps.iter() {
            let Some(ht) = float_field(hv, 0) else {
                continue;
            };
            if !ht.is_finite() {
                continue;
            }
            let k0 = (((prev - ht) / period).floor() as i64).saturating_add(1);
            // last k with t ≤ now+ε, further clamped to MAX_FIRE_SPAN
            // repeats, iteration count can't exceed the push budget
            // even when every onset lands before `prev`.
            let k_due = ((now + 1e-9 - ht) / period).floor() as i64;
            let k1 = k_due.min(k0.saturating_add(MAX_FIRE_SPAN));
            if k_due > k1 {
                truncated = true;
            }
            // converted once per hap that fires at least once
            let mut whole: Option<Hap> = None;
            for k in k0..=k1 {
                let t = ht + k as f64 * period;
                if t > prev + 1e-9 {
                    if whole.is_none() {
                        match Hap::from_value(ctx, hv) {
                            Ok(h) => whole = Some(h),
                            Err(_) => continue 'haps,
                        }
                    }
                    let h = Hap {
                        t,
                        ..whole.clone().unwrap()
                    };
                    if let (Some(spec), true) = (&spec, h.tok_at >= 0) {
                        super::emit(
                            ctx,
                            GameOut::HapDue {
                                spec: spec.clone(),
                                at: h.tok_at,
                                end: h.tok_end,
                            },
                        );
                    }
                    out.push(h);
                    if out.len() >= MAX_FIRE_HAPS {
                        truncated = true;
                        break 'haps;
                    }
                }
            }
        }
        if truncated {
            ctx.warn(&format!(
                "fire: more than {MAX_FIRE_HAPS} onsets due — window truncated"
            ));
        }
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        out
    }

    /// Span coverage is wrap-aware: a `late`'d hap may cross the period
    /// boundary — `(tm - m.t) mod mp < m.len` covers both pieces without
    /// fabricating a second onset at cycle 0 (which `fire` would play).
    fn covered(mh: &Haps, mp: f64, t: f64) -> bool {
        let tm = t.rem_euclid(mp);
        mh.iter().any(|m| (tm - m.t).rem_euclid(mp) < m.len - 1e-9)
    }

    /// The hap covering time `t` (wrap-aware), `structure`'s val
    /// lookup and `layer`/`scale`'s covering-spec lookup share it.
    fn covering(vh: &Haps, vp: f64, t: f64) -> Option<&Hap> {
        vh.iter()
            .find(|v| (t.rem_euclid(vp) - v.t).rem_euclid(vp) < v.len - 1e-9)
    }

    fn mask_haps(src: &Pat, evts: &Haps, period: f64, mh: &Haps, mp: f64) -> Result<Pat, String> {
        let per = per_lcm(period, mp)?;
        let reps = reps_for(per, period)?;
        fits(reps, evts.len())?;
        works(
            (reps as usize)
                .saturating_mul(evts.len())
                .saturating_mul(mh.len()),
        )?;
        let mut out = Vec::new();
        for h in evts {
            for k in 0..reps {
                let t = h.t + k as f64 * period;
                if covered(mh, mp, t) {
                    out.push(Hap { t, ..h.clone() });
                }
            }
        }
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        Ok(repat(src, per, out))
    }

    /// `p.mask("<x@3 ~>")`, keep the events whose onsets land on a
    /// non-rest span of the mask pattern; the result's period is
    /// lcm(both).
    #[native]
    #[effects()]
    pub fn mask<'gc>(ctx: Ctx<'gc>, p: Pat, mask_pat: &str) -> Pat {
        match parse_pat(mask_pat) {
            Ok((mp, mh)) => or_warn(ctx, mask_haps(&p, &unpat(&p), p.period, &mh, mp), p),
            Err(e) => {
                ctx.warn(&format!("mask: {e} — kept as-is"));
                p
            }
        }
    }

    /// `p.mask_h(m)`. `.mask` with an already-expanded `Pat` mask,
    /// for masks built through `pat` + `late`/`off` (a phase-shifted
    /// mask has no string form).
    #[native]
    #[effects()]
    pub fn mask_h<'gc>(ctx: Ctx<'gc>, p: Pat, m: Pat) -> Pat {
        or_warn(
            ctx,
            mask_haps(&p, &unpat(&p), p.period, &unpat(&m), m.period),
            p,
        )
    }

    /// `p.stretch(n)`. `.slow(n)`: every onset and the period by `n`.
    /// `p.stretch(1.0 / n)` is `.fast(n)`. `n` is clamped to the same
    /// ceiling the parser enforces, an `inf` period would poison
    /// every combinator that LCMs against it.
    #[native]
    #[effects()]
    pub fn stretch<'gc>(_ctx: Ctx<'gc>, p: Pat, n: f64) -> Pat {
        // clamp(NaN) is NaN, sanitize before clamping so a NaN period
        // can't reach `repat` (every downstream lcm/fire rejects it,
        // but silence is clearer than a poisoned pattern)
        let n = if n.is_finite() { n } else { 1.0 };
        let n = n.clamp(1e-6, MAX_PAT_PERIOD);
        let mut out: Haps = unpat(&p)
            .into_iter()
            .map(|h| Hap {
                t: h.t * n,
                len: h.len * n,
                ..h
            })
            .collect();
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        repat(&p, p.period * n, out)
    }

    /// A control value, a bare number (`.room(.5)`, `.slow(2)`) or a
    /// mini-notation of numbers (`"0.5,1,1.5"`, `"<2 4>"`). `lina_ty`
    /// is `None` so either literal typechecks.
    pub enum CtlArg {
        Num(f64),
        Spec(String),
    }

    impl<'gc> LinaType<'gc> for CtlArg {
        fn lina_ty(_: &Registry) -> Option<Ty> {
            None
        }
        fn from_value(_: Ctx<'gc>, v: Val<'gc>) -> Result<Self, TypeError> {
            match v {
                Val::Int(i) => Ok(CtlArg::Num(i as f64)),
                Val::Float(f) => Ok(CtlArg::Num(f)),
                Val::Str(s) => Ok(CtlArg::Spec(s.as_str().to_string())),
                other => Err(TypeError {
                    expected: "number or pattern".into(),
                    got: format!("{other:?}"),
                }),
            }
        }
        fn into_value(self, ctx: Ctx<'gc>) -> Val<'gc> {
            match self {
                CtlArg::Num(f) => Val::Float(f),
                CtlArg::Spec(s) => Val::Str(ctx.intern(&s)),
            }
        }
    }

    /// f64 → reduced (num, den). Tempo math needs exact fractions,
    /// lcm of lane periods, so refuse what doesn't fit ~4 digits.
    fn to_frac(x: f64) -> Result<(i64, i64), String> {
        if !(x.is_finite() && x.abs() < 1e9) {
            return Err(format!("{x} is not a usable ratio"));
        }
        for d in 1..=4096i64 {
            let n = (x * d as f64).round() as i64;
            if (n as f64 - x * d as f64).abs() < 1e-6 {
                let (mut a, mut b) = (n, d);
                while b != 0 {
                    (a, b) = (b, a % b);
                }
                let g = a.max(1);
                return Ok((n / g, d / g));
            }
        }
        Err(format!("{x} doesn't reduce to a small fraction"))
    }

    fn frac_mul(a: (i64, i64), b: (i64, i64)) -> Result<(i64, i64), String> {
        let n =
            a.0.checked_mul(b.0)
                .ok_or_else(|| "tempo period overflow".to_string())?;
        let d =
            a.1.checked_mul(b.1)
                .ok_or_else(|| "tempo period overflow".to_string())?;
        let (mut x, mut y) = (n, d);
        while y != 0 {
            (x, y) = (y, x % y);
        }
        Ok((n / x.max(1), d / x.max(1)))
    }

    /// lcm on reduced fractions, the smallest q both inputs divide
    /// evenly (`rlcm(1/2, 3/2)` is 3/2).
    fn rlcm(a: (i64, i64), b: (i64, i64)) -> Result<(i64, i64), String> {
        let n = lcm_i(
            a.0.checked_mul(b.1)
                .ok_or_else(|| "tempo period overflow".to_string())?,
            b.0.checked_mul(a.1)
                .ok_or_else(|| "tempo period overflow".to_string())?,
        );
        let d =
            a.1.checked_mul(b.1)
                .ok_or_else(|| "tempo period overflow".to_string())?;
        let (mut x, mut y) = (n, d);
        while y != 0 {
            (x, y) = (y, x % y);
        }
        Ok((n / x.max(1), d / x.max(1)))
    }

    /// `slow`/`fast` shared engine. `inv` flips `fast`. Each factor hap
    /// is a *lane*: the source stretched by its value, audible only
    /// inside the factor's own span, a `,` stack covers everything so
    /// every lane plays its full slowed copy (strudel's tempo canon),
    /// while `<…>`/seq factors tile the cycle into per-span tempos.
    fn speed_pat(p: &Pat, spec: CtlArg, inv: bool) -> Result<Pat, String> {
        let name = if inv { "fast" } else { "slow" };
        let (fp, lanes) = match &spec {
            CtlArg::Num(n) => (1.0, vec![(0.0, 1.0, *n)]),
            CtlArg::Spec(s) => {
                let (fp, fh) = parse_pat(s)?;
                let mut v = Vec::with_capacity(fh.len());
                for h in fh {
                    let f: f64 = h
                        .tok
                        .parse()
                        .map_err(|_| format!("{name}: {:?} isn't a number", h.tok))?;
                    v.push((h.t, h.len, f));
                }
                (fp, v)
            }
        };
        let pf = to_frac(p.period)?;
        let mut per = to_frac(fp)?;
        let mut lanes_f = Vec::with_capacity(lanes.len());
        for (s_i, l_i, v) in lanes {
            let v = if inv { 1.0 / v } else { v };
            if !(v.is_finite() && v > 0.0) {
                return Err(format!("{name}: bad factor {v}"));
            }
            // a lane repeats every P·v output cycles
            let lp = frac_mul(pf, to_frac(v)?)?;
            per = rlcm(per, lp)?;
            lanes_f.push((s_i, l_i, v, lp));
        }
        let tp = per.0 as f64 / per.1 as f64;
        // the same pre-flight bounds `tile` and `mask_haps` take: the loop
        // below pushes `reps × haps` per lane, all inside one native call
        if !(tp.is_finite() && tp > 0.0) || tp > MAX_PAT_PERIOD {
            return Err(format!("{name}: period {tp} cycles (max {MAX_PAT_PERIOD})"));
        }
        let mut reps_total: i64 = 0;
        for &(_, _, _, lp) in &lanes_f {
            let reps = (tp / (lp.0 as f64 / lp.1 as f64)).round();
            if !reps.is_finite() || reps < 0.0 || reps > MAX_PAT_REPS as f64 {
                return Err(format!("{name}: needs {reps} replications (max {MAX_PAT_REPS})"));
            }
            reps_total = reps_total.saturating_add(reps as i64);
        }
        fits(reps_total, p.haps.len())?;
        works((reps_total as usize).saturating_mul(p.haps.len()))?;
        let fpd = fp;
        let mut out = Vec::new();
        for (s_i, l_i, v, lp) in lanes_f {
            let lpf = lp.0 as f64 / lp.1 as f64;
            for k in 0..(tp / lpf).round().max(0.0) as i64 {
                for h in &p.haps {
                    let t = h.t * v + k as f64 * lpf;
                    if t >= tp - 1e-9 {
                        continue;
                    }
                    let u = t.rem_euclid(fpd);
                    if u < s_i - 1e-9 || u >= s_i + l_i - 1e-9 {
                        continue;
                    }
                    out.push(Hap {
                        t,
                        len: h.len * v,
                        ..h.clone()
                    });
                }
            }
        }
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        Ok(repat(&p, tp, out))
    }

    #[cfg(test)]
    #[test]
    fn speed_pat_bounds_its_output() {
        // `x*1024*63` is 64512 haps; `.fast(1000)` would be ~64M of them
        let (per, h) = parse_pat("x*1024*63").unwrap();
        let p = pat_from("", per, h);
        assert!(speed_pat(&p, CtlArg::Num(1000.0), true).is_err());
        let (per, h) = parse_pat("a b").unwrap();
        let p = pat_from("", per, h);
        let q = speed_pat(&p, CtlArg::Num(2.0), true).unwrap();
        assert_eq!(q.haps.len(), 4);
        assert!(speed_pat(&p, CtlArg::Num(1e9), true).is_err());
    }

    /// `p.slow(n)`, strudel's `.slow`. A bare number stretches like
    /// `stretch`; a *pattern* of factors is a tempo map:
    /// `p.slow("0.5,1,1.5")` stacks a copy per factor, each looping at
    /// its own pace (a tempo canon); `"<0.5 1 1.5>"` lets each factor
    /// govern only the cycles its span covers.
    #[native]
    #[effects()]
    pub fn slow<'gc>(ctx: Ctx<'gc>, p: Pat, spec: CtlArg) -> Pat {
        or_warn(ctx, speed_pat(&p, spec, false), p)
    }

    /// `p.fast(n)`. `.slow` with inverted factors:
    /// `p.fast("0.5,1,1.5")` stacks copies at 2×, 1×, ⅔×.
    #[native]
    #[effects()]
    pub fn fast<'gc>(ctx: Ctx<'gc>, p: Pat, spec: CtlArg) -> Pat {
        or_warn(ctx, speed_pat(&p, spec, true), p)
    }

    /// `p.stack(other)`, overlay two patterns; the result's period is
    /// lcm(both), each replicated to cover it. An irreconcilable pair
    /// warns and keeps the receiver.
    #[native]
    #[effects()]
    pub fn stack<'gc>(ctx: Ctx<'gc>, p: Pat, o: Pat) -> Pat {
        let per = match per_lcm(p.period, o.period) {
            Ok(x) => x,
            Err(e) => {
                ctx.warn(&format!("stack: {e} — kept the receiver"));
                return p;
            }
        };
        let (a, b) = (unpat(&p), unpat(&o));
        // the far side's token spans index a different string, unless
        // it's the same pattern (a `jux`/`off` of self), drop them
        let foreign = o.spec != p.spec;
        let mut out = Vec::new();
        for (evts, per0, far) in [(&a, p.period, false), (&b, o.period, foreign)] {
            let reps = match reps_for(per, per0).and_then(|r| fits(r, evts.len()).map(|_| r)) {
                Ok(r) => r,
                Err(e) => {
                    ctx.warn(&format!("stack: {e} — kept the receiver"));
                    return p;
                }
            };
            for k in 0..reps {
                for h in evts {
                    out.push(Hap {
                        t: h.t + k as f64 * per0,
                        tok_at: if far { -1 } else { h.tok_at },
                        tok_end: if far { -1 } else { h.tok_end },
                        ..h.clone()
                    });
                }
            }
        }
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        repat(&p, per, out)
    }

    /// `p.late(d)`, shift every onset `d` cycles, wrapping mod
    /// period. Negative `d` is strudel's `.early`.
    #[native]
    #[effects()]
    pub fn late<'gc>(_ctx: Ctx<'gc>, p: Pat, d: f64) -> Pat {
        repat(&p, p.period, do_late(&unpat(&p), p.period, d))
    }

    /// `p.rev()`, mirror every onset inside the period: `t →
    /// period − t − len`. Canonical `.every(4, |p| p.rev())` fodder.
    #[native]
    #[effects()]
    pub fn rev<'gc>(_ctx: Ctx<'gc>, p: Pat) -> Pat {
        let mut out: Haps = unpat(&p)
            .into_iter()
            .map(|h| Hap {
                t: (p.period - h.t - h.len).rem_euclid(p.period),
                ..h
            })
            .collect();
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        repat(&p, p.period, out)
    }

    // ----- function-valued combinators --------------------------------
    //
    // `p.every(n, f)`, `p.when(m, f)`, `p.sometimes(f)`, `p.off(d, f)`,
    // `p.jux(f)` take a `f: (Pat) -> Pat` transform, the whole point:
    // the combining rule lives in the `pat_*` native, the transform is
    // an ordinary Mimas closure the compiler calls for us (`Intrinsic::
    // ApplyMerge` lowers `p.m(a…, f)` to `pat_*(p, f(p), a…)`, a
    // `#[native]` can't call back into the VM).

    /// Exact lcm on possibly-fractional periods, `lcm_i`'s `as i64`
    /// truncates a 9.25-beat `pattern()` score to 9; `to_frac` keeps it.
    /// The merged period is capped: `rlcm` overflows are already
    /// errors, and anything past [`MAX_PAT_PERIOD`] would only serve to
    /// schedule `per/p.period` replication loops the native's caller
    /// can't see.
    fn per_lcm(a: f64, b: f64) -> Result<f64, String> {
        let r = rlcm(to_frac(a)?, to_frac(b)?)?;
        let v = r.0 as f64 / r.1 as f64;
        if !v.is_finite() || v <= 0.0 {
            return Err("merged period isn't a usable number".to_string());
        }
        if v > MAX_PAT_PERIOD {
            return Err(format!("merged period {v} cycles (max {MAX_PAT_PERIOD})"));
        }
        Ok(v)
    }

    /// `p` replicated across `per`, the shared tile-and-collect both
    /// sides of a merge need.
    fn tile(p: &Pat, per: f64) -> Result<Haps, String> {
        let reps = reps_for(per, p.period)?.max(1);
        fits(reps, p.haps.len())?;
        let mut out = Vec::with_capacity(p.haps.len() * reps as usize);
        for k in 0..reps {
            for h in &p.haps {
                out.push(Hap {
                    t: h.t + k as f64 * p.period,
                    ..h.clone()
                });
            }
        }
        Ok(out)
    }

    /// `pat_every(p, q, n)`, the native half of `p.every(n, f)`: haps
    /// whose cycle index `floor(t)` is a multiple of `n` come from
    /// `q = f(p)`, the rest from `p`. Period is lcm(p, q, n) so the
    /// selection survives replication.
    fn every_merge(p: Pat, q: Pat, n: i64) -> Result<Pat, String> {
        let n = n.max(1);
        let per = per_lcm(per_lcm(p.period, q.period)?, n as f64)?;
        let mut out = Vec::new();
        for h in tile(&p, per)? {
            if (h.t + 1e-9).floor() as i64 % n != 0 {
                out.push(h);
            }
        }
        for h in tile(&q, per)? {
            if (h.t + 1e-9).floor() as i64 % n == 0 {
                out.push(h);
            }
        }
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        Ok(repat(&p, per, out))
    }

    /// `pat_every(p, q, n)`, the native half of `p.every(n, f)`: every `n`th
    /// cycle's haps come from `q = f(p)`, the rest from `p`.
    #[native]
    #[effects()]
    pub fn pat_every<'gc>(ctx: Ctx<'gc>, p: Pat, q: Pat, n: i64) -> Pat {
        or_warn(ctx, every_merge(p.clone(), q, n), p)
    }

    /// `pat_when(p, q, m)`, the native half of `p.when(m, f)`: haps
    /// covered by mask `m` come from `q = f(p)`, uncovered from `p`.
    /// Coverage is the same wrap-aware span test `mask` uses.
    fn when_merge(p: Pat, q: Pat, m: Pat) -> Result<Pat, String> {
        let per = per_lcm(per_lcm(p.period, q.period)?, m.period)?;
        let (mh, mp) = (unpat(&m), m.period);
        let (tp, tq) = (tile(&p, per)?, tile(&q, per)?);
        // `covered` scans `mh` per candidate hap, bound the product
        works(tp.len().saturating_add(tq.len()).saturating_mul(mh.len()))?;
        let mut out = Vec::new();
        for h in tp {
            if !covered(&mh, mp, h.t) {
                out.push(h);
            }
        }
        for h in tq {
            if covered(&mh, mp, h.t) {
                out.push(h);
            }
        }
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        Ok(repat(&p, per, out))
    }

    /// `pat_when(p, q, m)`, the native half of `p.when(m, f)`: haps covered by
    /// mask `m` come from `q = f(p)`, uncovered from `p`.
    #[native]
    #[effects()]
    pub fn pat_when<'gc>(ctx: Ctx<'gc>, p: Pat, q: Pat, m: Pat) -> Pat {
        or_warn(ctx, when_merge(p.clone(), q, m), p)
    }

    /// `pat_off(p, q, d)`, the native half of `p.off(d, f)`: `p`
    /// stacked with `q = f(p)` shifted `d` later, wrapped against the
    /// merged period.
    fn off_merge(p: Pat, q: Pat, d: f64) -> Result<Pat, String> {
        let per = per_lcm(p.period, q.period)?;
        let mut out = tile(&p, per)?;
        for h in tile(&q, per)? {
            out.push(Hap {
                t: (h.t + d).rem_euclid(per),
                ..h
            });
        }
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        Ok(repat(&p, per, out))
    }

    /// `pat_off(p, q, d)`, the native half of `p.off(d, f)`: `p` stacked with
    /// `q = f(p)` shifted `d` later, wrapped against the merged period.
    #[native]
    #[effects()]
    pub fn pat_off<'gc>(ctx: Ctx<'gc>, p: Pat, q: Pat, d: f64) -> Pat {
        or_warn(ctx, off_merge(p.clone(), q, d), p)
    }

    /// `roll(w, salt)`, the deterministic per-window coin `sometimes`
    /// uses: `pat::pick`'s hash of the cycle index, so a `sometimes`
    /// pattern replays identically on a tape (same scheme `x?`/`a|b`
    /// use, no RNG state crosses the boundary).
    fn roll(w: i64, salt: u64) -> f64 {
        crate::pat::pick(w, salt, 65536) as f64 / 65536.0
    }

    /// `pat_sometimes(p, q)`, the native half of `p.sometimes(f)`:
    /// each cycle rolls the `pat::pick` hash; on a win the window's
    /// haps come from `q = f(p)`, else `p`. `pat_sometimes_by` takes
    /// the probability.
    fn sometimes_merge(p: Pat, q: Pat, prob: f64) -> Result<Pat, String> {
        let prob = prob.clamp(0.0, 1.0);
        let per = per_lcm(p.period, q.period)?;
        let mut out = Vec::new();
        for h in tile(&p, per)? {
            if roll((h.t + 1e-9).floor() as i64, 0x50AE_5EED) >= prob {
                out.push(h);
            }
        }
        for h in tile(&q, per)? {
            if roll((h.t + 1e-9).floor() as i64, 0x50AE_5EED) < prob {
                out.push(h);
            }
        }
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        Ok(repat(&p, per, out))
    }

    /// `pat_sometimes(p, q)`, the native half of `p.sometimes(f)`: each cycle
    /// rolls the deterministic `pat::pick` hash; on a win the window's haps come
    /// from `q = f(p)`, else `p`.
    #[native]
    #[effects(rng)]
    pub fn pat_sometimes<'gc>(ctx: Ctx<'gc>, p: Pat, q: Pat) -> Pat {
        or_warn(ctx, sometimes_merge(p.clone(), q, 0.5), p)
    }

    /// `pat_sometimes_by(p, q, prob)`, the `sometimes` merge with the
    /// probability explicit.
    #[native]
    #[effects(rng)]
    pub fn pat_sometimes_by<'gc>(ctx: Ctx<'gc>, p: Pat, q: Pat, prob: f64) -> Pat {
        or_warn(ctx, sometimes_merge(p.clone(), q, prob), p)
    }

    /// `p.transpose(amt)`, note names by `amt` semitones
    /// (`e4`→`fs4`), integer tokens by `amt` (scale degrees). Other
    /// tokens pass through.
    #[native]
    #[effects()]
    pub fn transpose<'gc>(_ctx: Ctx<'gc>, p: Pat, amt: St) -> Pat {
        repat(&p, p.period, do_transpose(&unpat(&p), amt.0))
    }

    /// `p.structure(rhythm)` — `rhythm`'s onsets carry the token of
    /// `p`'s event covering each onset's time. Strudel's
    /// `vals.struct(rhythm)`.
    #[native]
    #[effects()]
    pub fn structure<'gc>(ctx: Ctx<'gc>, p: Pat, rhythm: &str) -> Pat {
        let (rp, rhythm_haps) = match parse_pat(rhythm) {
            Ok(x) => x,
            Err(e) => {
                ctx.warn(&format!("structure: {e} — kept as-is"));
                return p;
            }
        };
        let (vh, vp) = (unpat(&p), p.period);
        let per = match per_lcm(vp, rp) {
            Ok(x) => x,
            Err(e) => {
                ctx.warn(&format!("structure: {e} — kept as-is"));
                return p;
            }
        };
        let reps = match reps_for(per, rp).and_then(|r| {
            works(
                (r as usize)
                    .saturating_mul(rhythm_haps.len())
                    .saturating_mul(vh.len()),
            )
            .map(|_| r)
        }) {
            Ok(r) => r,
            Err(e) => {
                ctx.warn(&format!("structure: {e} — kept as-is"));
                return p;
            }
        };
        let mut out = Vec::new();
        for k in 0..reps {
            for rh in &rhythm_haps {
                let abs = rh.t + k as f64 * rp;
                if let Some(v) = covering(&vh, vp, abs) {
                    let midi = midi_of(&v.tok).unwrap_or(-1);
                    out.push(Hap {
                        t: abs,
                        len: rh.len,
                        tok: v.tok.clone(),
                        midi,
                        ..Default::default()
                    });
                }
            }
        }
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        repat(&p, per, out)
    }

    /// `p.delay(d, taps)` — strudel's `.delay` as a *list* of echo
    /// Pats: taps shifted `d`, `2d`, … `taps·d` cycles. Amp falloff is
    /// the caller's — fire tap `i` at `amp * fb^i`. `taps` is clamped
    /// to [`MAX_DELAY_TAPS`] — each tap clones the full hap list, so
    /// the list itself is the memory bound.
    #[native]
    #[effects()]
    pub fn delay<'gc>(_ctx: Ctx<'gc>, p: Pat, d: f64, taps: i64) -> Vec<Pat> {
        if !d.is_finite() {
            return Vec::new();
        }
        let evts = unpat(&p);
        (1..=taps.clamp(0, MAX_DELAY_TAPS))
            .map(|i| repat(&p, p.period, do_late(&evts, p.period, d * i as f64)))
            .collect()
    }

    /// `p.layer(pairs, scale)`, stack one copy per `[amt, offset]`
    /// pair: transposed `amt` and shifted `offset` cycles (negative =
    /// earlier, strudel's `.early`). `scale` `""` transposes
    /// chromatically (semitones on note names, degrees on ints); a
    /// spec pattern like `"<c:minor!3 c:melodic:minor>/2"` transposes
    /// *diatonically* in whichever scale covers each hap's onset,
    /// strudel's `layer(x => x.scaleTranspose(k).early(d))`.
    #[native]
    #[effects()]
    pub fn layer<'gc>(ctx: Ctx<'gc>, p: Pat, pairs: Vec<(f64, f64)>, scale: &str) -> Pat {
        let evts = unpat(&p);
        let mut out = Vec::new();
        let spec = if scale.is_empty() {
            None
        } else {
            match parse_pat(scale) {
                Ok(x) => Some(x),
                Err(e) => {
                    ctx.warn(&format!("layer: {e} — kept as-is"));
                    return p;
                }
            }
        };
        if pairs.len() > MAX_DELAY_TAPS as usize {
            ctx.warn(&format!("layer: >{} voices — kept as-is", MAX_DELAY_TAPS));
            return p;
        }
        for (amt, d) in pairs {
            let shifted: Haps = match &spec {
                None => do_transpose(&evts, amt),
                Some((sp, sh)) => evts
                    .iter()
                    .map(|h| {
                        let tok = match covering(sh, *sp, h.t) {
                            Some(spec_h) => scale_tok(&h.tok, &spec_h.tok, amt),
                            None => h.tok.clone(),
                        };
                        retok(h, tok)
                    })
                    .collect(),
            };
            out.extend(do_late(&shifted, p.period, d));
            if out.len() > MAX_PAT_HAPS {
                ctx.warn(&format!("layer: >{MAX_PAT_HAPS} haps — kept as-is"));
                return p;
            }
        }
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        repat(&p, p.period, out)
    }

    /// `p.scale(spec)`, map integer tokens (scale degrees) to note
    /// names through the scale covering each onset; `spec` is a
    /// pattern of scale names, e.g. `"<c:minor!3 c:melodic:minor>/2"`
    /// or a constant `"c4:dorian"`. Note-name and sample tokens pass
    /// through.
    #[native]
    #[effects()]
    pub fn scale<'gc>(ctx: Ctx<'gc>, p: Pat, spec: &str) -> Pat {
        let (sp, sh) = match parse_pat(spec) {
            Ok(x) => x,
            Err(e) => {
                ctx.warn(&format!("scale: {e} — kept as-is"));
                return p;
            }
        };
        let per = match per_lcm(p.period, sp) {
            Ok(x) => x,
            Err(e) => {
                ctx.warn(&format!("scale: {e} — kept as-is"));
                return p;
            }
        };
        let evts = unpat(&p);
        let reps = match reps_for(per, p.period).and_then(|r| {
            works(
                (r as usize)
                    .saturating_mul(evts.len())
                    .saturating_mul(sh.len()),
            )
            .map(|_| r)
        }) {
            Ok(r) => r,
            Err(e) => {
                ctx.warn(&format!("scale: {e} — kept as-is"));
                return p;
            }
        };
        let mut out = Vec::new();
        for k in 0..reps {
            for h in &evts {
                let abs = h.t + k as f64 * p.period;
                let tok = match covering(&sh, sp, abs) {
                    Some(spec_h) => match h.tok.parse::<i64>() {
                        Ok(deg) => match scale_spec(&spec_h.tok) {
                            Ok((tonic, iv)) => {
                                let n = iv.len() as i64;
                                let m =
                                    tonic + iv[deg.rem_euclid(n) as usize] + 12 * deg.div_euclid(n);
                                note_name(m)
                            }
                            Err(_) => h.tok.clone(),
                        },
                        Err(_) => h.tok.clone(),
                    },
                    None => h.tok.clone(),
                };
                let mut h = retok(h, tok);
                h.t = abs;
                out.push(h);
            }
        }
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        repat(&p, per, out)
    }

    /// `p.voicing(dict)`, chord-symbol tokens (`"cm7"`, `"g7b13"`)
    /// become space-joined spelled notes (`"eb4 g4 bb4 d5"`) via the
    /// `lefthand`/`guidetones`/`triads` dictionaries, strudel's
    /// `.dict(d).voicing()`. Non-chord tokens pass through; play the
    /// result with `for n in music::notes(h.tok) { … }`. A token that
    /// doesn't spell a chord warns once and passes through.
    #[native]
    #[effects()]
    pub fn voicing<'gc>(ctx: Ctx<'gc>, p: Pat, dict: &str) -> Pat {
        if dict_shapes(dict).is_none() {
            ctx.warn(&format!("voicing: unknown dictionary {dict:?}"));
        }
        repat(&p, 
            p.period,
            unpat(&p)
                .into_iter()
                .map(|h| match chord_notes_of(&h.tok, dict) {
                    Some(ns) => {
                        let tok = ns
                            .iter()
                            .map(|m| note_name(*m))
                            .collect::<Vec<_>>()
                            .join(" ");
                        retok(&h, tok)
                    }
                    None => {
                        ctx.warn(&format!(
                            "voicing: {:?} isn't a chord in {dict:?} — kept",
                            h.tok
                        ));
                        h
                    }
                })
                .collect(),
        )
    }

    /// `p.tag(label)`, set every hap's `tag` field, `p.tag("s")` lets
    /// a merged `stack` stream dispatch on `h.tag` without touching
    /// `h.tok` (which keeps the payload verbatim: `"bd"`, `"eb4"`,
    /// `"eb4 g4 bb4 d5"`).
    #[native]
    #[effects()]
    pub fn tag<'gc>(_ctx: Ctx<'gc>, p: Pat, prefix: &str) -> Pat {
        repat(&p, 
            p.period,
            unpat(&p)
                .into_iter()
                .map(|h| Hap {
                    tag: prefix.to_string(),
                    ..h
                })
                .collect(),
        )
    }

    /// Apply a spec pattern onto `p`'s haps by coverage: `p` repeats
    /// across the lcm period and `set` folds the covering spec hap into
    /// each of `p`'s, the shared mechanics of `sound`/`color`/`room`/
    /// `adsr` (a spec hap with no coverage leaves the field alone).
    fn control_str<'gc>(
        ctx: Ctx<'gc>,
        p: &Pat,
        spec: &str,
        mut set: impl FnMut(&mut Hap, &Hap) -> Result<(), String>,
    ) -> Result<Pat, String> {
        let (sp, sh) = parse_pat(spec)?;
        let tp = per_lcm(p.period, sp)?;
        let pfd = p.period;
        let evts = unpat(p);
        let reps = reps_for(tp, pfd)?.max(1);
        fits(reps, evts.len())?;
        works(
            (reps as usize)
                .saturating_mul(evts.len())
                .saturating_mul(sh.len()),
        )?;
        let mut out = Vec::new();
        for k in 0..reps {
            for h in &evts {
                let t = h.t + k as f64 * pfd;
                let mut h = Hap { t, ..h.clone() };
                if let Some(v) = covering(&sh, sp, t) {
                    // a bad spec token warns and leaves the field, the
                    // rest of the pattern still applies
                    if let Err(e) = set(&mut h, v) {
                        ctx.warn(&e);
                    }
                }
                out.push(h);
            }
        }
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        Ok(repat(&p, tp, out))
    }

    /// `p.sound("piano")`, strudel's `.sound`/`.s` as a modifier: sets
    /// `h.tag` to the instrument covering each onset, so a spec that is
    /// itself a pattern (`"piano rhodes"`, `"<piano!3 fmbell>"`) cycles
    /// instruments through time, same slot `tag` writes. Fire loops
    /// dispatch on it: `game::sample_note(h.tag, music::midi(h.tok)!, a)`.
    #[native]
    #[effects()]
    pub fn sound<'gc>(ctx: Ctx<'gc>, p: Pat, spec: &str) -> Pat {
        or_warn(
            ctx,
            control_str(ctx, &p, spec, |h, v| {
                h.tag = v.tok.clone();
                Ok(())
            }),
            p,
        )
    }

    /// `p.color("<cyan magenta>")`, strudel's `.color`: writes `h.col`
    /// from the token covering each onset. Cosmetic, a page maps the
    /// names to its own hex for the viz, like strudel's editor tint.
    #[native]
    #[effects()]
    pub fn color<'gc>(ctx: Ctx<'gc>, p: Pat, spec: &str) -> Pat {
        or_warn(
            ctx,
            control_str(ctx, &p, spec, |h, v| {
                h.col = v.tok.clone();
                Ok(())
            }),
            p,
        )
    }

    /// `p.room(.5)`, the reverb send lands on `h.room`; a spec pattern
    /// resolves it per onset. Pass `h.room` as `play_for`'s trailing
    /// arg (or `sample_note`'s) and the host routes that share of the
    /// voice through the shared convolver.
    #[native]
    #[effects()]
    pub fn room<'gc>(ctx: Ctx<'gc>, p: Pat, spec: CtlArg) -> Pat {
        match spec {
            CtlArg::Num(n) => {
                let mut haps = unpat(&p);
                for h in &mut haps {
                    h.room = n;
                }
                repat(&p, p.period, haps)
            }
            CtlArg::Spec(s) => or_warn(
                ctx,
                control_str(ctx, &p, &s, |h, v| {
                    h.room = v
                        .tok
                        .parse()
                        .map_err(|_| format!("room: {:?} isn't a number", v.tok))?;
                    Ok(())
                }),
                p,
            ),
        }
    }

    /// `p.adsr("a:d:s:r")`, strudel's colon-chained envelope: each
    /// `:`-separated piece is its own pattern (resolved at the onset)
    /// writing `h.attack`/`h.decay`/`h.sustain`/`h.release`; a piece
    /// left out keeps the field's value. `.adsr("[.1 0]:.2:[1 0]")`
    /// alternates attack and sustain level *inside* the cycle; a bare
    /// `.adsr(0.1)` is a fixed attack. Feed the fields straight into
    /// `music::adsr`'s slots and play with `play_for`.
    #[native]
    #[effects()]
    pub fn adsr_pat<'gc>(ctx: Ctx<'gc>, p: Pat, spec: CtlArg) -> Pat {
        or_warn(ctx, adsr_impl(ctx, &p, &spec), p)
    }

    fn adsr_impl<'gc>(ctx: Ctx<'gc>, p: &Pat, spec: &CtlArg) -> Result<Pat, String> {
        let segs = match spec {
            CtlArg::Num(n) => vec![fmt_num(*n)],
            CtlArg::Spec(s) => split_top(s, ':'),
        };
        if segs.len() > 4 {
            return Err(format!("adsr: at most a:d:s:r (got {})", segs.len()));
        }
        let mut subs = Vec::with_capacity(segs.len());
        let mut tp = p.period;
        for s in &segs {
            let (sp, sh) = parse_pat(s)?;
            tp = per_lcm(tp, sp)?;
            subs.push((sp, sh));
        }
        let pfd = p.period;
        let evts = unpat(p);
        let reps = reps_for(tp, pfd)?.max(1);
        fits(reps, evts.len())?;
        // each onset `covering`-scans every segment's hap list
        works(
            (reps as usize)
                .saturating_mul(evts.len())
                .saturating_mul(subs.iter().map(|(_, sh)| sh.len()).sum::<usize>().max(1)),
        )?;
        let mut out = Vec::new();
        for k in 0..reps {
            for h in &evts {
                let t = h.t + k as f64 * pfd;
                let mut h = Hap { t, ..h.clone() };
                for (i, (sp, sh)) in subs.iter().enumerate() {
                    if let Some(v) = covering(sh, *sp, t) {
                        let f: f64 = match v.tok.parse() {
                            Ok(f) => f,
                            Err(_) => {
                                ctx.warn(&format!("adsr: {:?} isn't a number", v.tok));
                                continue;
                            }
                        };
                        match i {
                            0 => h.attack = f,
                            1 => h.decay = f,
                            2 => h.sustain = f,
                            _ => h.release = f,
                        }
                    }
                }
                out.push(h);
            }
        }
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        Ok(repat(&p, tp, out))
    }

    /// Split on `sep` at bracket depth 0. `:` is a word char inside
    /// tokens (`x:y` suffixes), so adsr's `a:d:s:r` is split before the
    /// pieces reach the parser rather than by it.
    fn split_top(s: &str, sep: char) -> Vec<String> {
        let mut depth = 0i32;
        let mut cur = String::new();
        let mut out = Vec::new();
        for c in s.chars() {
            match c {
                '[' | '<' | '(' => {
                    depth += 1;
                    cur.push(c);
                }
                ']' | '>' | ')' => {
                    depth -= 1;
                    cur.push(c);
                }
                _ if c == sep && depth == 0 => out.push(std::mem::take(&mut cur)),
                _ => cur.push(c),
            }
        }
        out.push(cur);
        out
    }

    /// Token + semitones: each space-separated word transposes (note
    /// names come back sharp-spelled, numbers sum), a voicing's
    /// `"eb4 g4 bb4"` shifts as a chord. A word that is neither a note
    /// nor a number raises.
    fn add_tok(tok: &str, n: f64) -> Result<String, String> {
        tok.split_whitespace()
            .map(|w| {
                if let Some(m) = midi_of(w) {
                    Ok(note_name(m + n.round() as i64))
                } else if let Ok(x) = w.parse::<f64>() {
                    Ok(fmt_num(x + n))
                } else {
                    Err(format!("add: {w:?} isn't a note or number"))
                }
            })
            .collect::<Result<Vec<_>, _>>()
            .map(|v| v.join(" "))
    }

    fn fmt_num(x: f64) -> String {
        format!("{x}")
    }

    /// `p.add(v)` (strudel's `.add`: an inner join against the spec
    /// pattern) every overlap of a source hap and a spec hap emits on
    /// their *intersection*, the token transposed by the spec's
    /// semitones. `note("c2").add("0,7")` doubles every hit a fifth up;
    /// `add("<0 <1 -1>>")` transposes per cycle (0,1,0,-1 over 4).
    /// A token that isn't transposable warns and keeps its pitch.
    #[native]
    #[effects()]
    pub fn add<'gc>(ctx: Ctx<'gc>, p: Pat, spec: CtlArg) -> Pat {
        // a control spec resolved to (period, [(t, len, value) haps])
        type SpecLanes = Result<(f64, Vec<(f64, f64, f64)>), String>;
        let lanes: SpecLanes = match &spec {
            CtlArg::Num(n) => Ok((1.0, vec![(0.0, 1.0, *n)])),
            CtlArg::Spec(s) => parse_pat(s).and_then(|(fp, fh)| {
                fh.into_iter()
                    .map(|h| {
                        h.tok
                            .parse::<f64>()
                            .map(|f| (h.t, h.len, f))
                            .map_err(|_| format!("add: {:?} isn't a number", h.tok))
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .map(|v| (fp, v))
            }),
        };
        let (bp, bh) = match lanes {
            Ok(x) => x,
            Err(e) => {
                ctx.warn(&format!("add: {e} — kept as-is"));
                return p;
            }
        };
        let tp = match per_lcm(p.period, bp) {
            Ok(x) => x,
            Err(e) => {
                ctx.warn(&format!("add: {e} — kept as-is"));
                return p;
            }
        };
        // inner join, `reps_a × haps_a × reps_b × haps_b` overlap tests
        let pre = (|| {
            let (ra, rb) = (reps_for(tp, p.period)?.max(1), reps_for(tp, bp)?.max(1));
            works(
                (ra as usize)
                    .saturating_mul(p.haps.len())
                    .saturating_mul(rb as usize)
                    .saturating_mul(bh.len()),
            )?;
            Ok::<(i64, i64), String>((ra, rb))
        })();
        let (ra, rb) = match pre {
            Ok(x) => x,
            Err(e) => {
                ctx.warn(&format!("add: {e} — kept as-is"));
                return p;
            }
        };
        let mut out = Vec::new();
        for ka in 0..ra {
            for a in unpat(&p) {
                let a0 = a.t + ka as f64 * p.period;
                let a1 = a0 + a.len;
                for kb in 0..rb {
                    for &(bt, bl, n) in &bh {
                        let b0 = bt + kb as f64 * bp;
                        let (s, e) = (a0.max(b0), a1.min(b0 + bl));
                        if e > s + 1e-9 {
                            let tok = match add_tok(&a.tok, n) {
                                Ok(tok) => tok,
                                Err(e) => {
                                    ctx.warn(&e);
                                    a.tok.clone()
                                }
                            };
                            let mut h = retok(&a, tok);
                            h.t = s;
                            h.len = e - s;
                            out.push(h);
                        }
                    }
                }
                // the join can emit up to the work product, stop
                // before the Vec itself becomes the memory bomb
                if out.len() > MAX_PAT_HAPS {
                    ctx.warn(&format!("add: >{MAX_PAT_HAPS} overlaps — kept as-is"));
                    return p;
                }
            }
        }
        out.sort_by(|a, b| a.t.total_cmp(&b.t));
        repat(&p, tp, out)
    }

    /// `music::setcpm(60)`, strudel's `setcpm`: records the tempo in
    /// the session (`music::cpm` reads it back) and returns seconds
    /// per cycle, `let spc = music::setcpm(60)` is the whole setup a
    /// `fire` loop needs (`cyc += dt / spc`). A bad tempo warns and
    /// keeps the session's.
    #[native]
    #[effects(doc)]
    pub fn setcpm<'gc>(ctx: Ctx<'gc>, cpm: CtlArg) -> f64 {
        let keep = || {
            let c = super::io(ctx).cpm.get();
            60.0 / if c > 0.0 { c } else { 30.0 }
        };
        let n = match cpm {
            CtlArg::Num(n) => n,
            CtlArg::Spec(_) => {
                ctx.warn("setcpm: a number, not a pattern — tempo kept");
                return keep();
            }
        };
        if !(n.is_finite() && n > 0.0) {
            ctx.warn(&format!("setcpm: {n} isn't a tempo — tempo kept"));
            return keep();
        }
        super::io(ctx).cpm.set(n);
        60.0 / n
    }

    /// `music::cpm()`, the session tempo in cycles per minute
    /// (`setcpm`'s write, or strudel's 30 when unset).
    #[native]
    #[effects(doc)]
    pub fn cpm<'gc>(ctx: Ctx<'gc>) -> f64 {
        let c = super::io(ctx).cpm.get();
        if c > 0.0 {
            c
        } else {
            30.0
        }
    }

    /// `music::chord_notes("cm7", "lefthand")` → `[midi]`, the
    /// one-off form of `p.voicing(dict)` for playing a chord outside
    /// a pattern. An unknown symbol warns and gives `[]`.
    #[native]
    #[effects()]
    pub fn chord_notes<'gc>(ctx: Ctx<'gc>, sym: &str, dict: &str) -> Vec<i64> {
        match chord_notes_of(sym, dict) {
            Some(ns) => ns,
            None => {
                ctx.warn(&format!("unknown chord {sym:?} in {dict:?}"));
                Vec::new()
            }
        }
    }

    // ----- scales + voicings -----------------------------------------

    /// midi → `"cs4"`-style name (the spelling `midi_of` accepts).
    fn note_name(m: i64) -> String {
        const NAMES: [&str; 12] = [
            "c", "cs", "d", "ds", "e", "f", "fs", "g", "gs", "a", "as", "b",
        ];
        format!(
            "{}{}",
            NAMES[m.rem_euclid(12) as usize],
            m.div_euclid(12) - 1
        )
    }

    const SCALES: &[(&str, &[i64])] = &[
        ("major", &[0, 2, 4, 5, 7, 9, 11]),
        ("minor", &[0, 2, 3, 5, 7, 8, 10]),
        ("melodic:minor", &[0, 2, 3, 5, 7, 9, 11]),
        ("harmonic:minor", &[0, 2, 3, 5, 7, 8, 11]),
        ("dorian", &[0, 2, 3, 5, 7, 9, 10]),
        ("phrygian", &[0, 1, 3, 5, 7, 8, 10]),
        ("lydian", &[0, 2, 4, 6, 7, 9, 11]),
        ("mixolydian", &[0, 2, 4, 5, 7, 9, 10]),
        ("locrian", &[0, 1, 3, 5, 6, 8, 10]),
        ("major:pent", &[0, 2, 4, 7, 9]),
        ("minor:pent", &[0, 3, 5, 7, 10]),
    ];

    /// `"c:minor"` / `"c4:melodic:minor"` / `"eb3:dorian"` →
    /// (tonic midi, octave intervals). Bare `"minor"` roots at c4.
    fn scale_spec(spec: &str) -> Result<(i64, &'static [i64]), String> {
        let (root, name) = match spec.split_once(':') {
            Some((r, n)) => (r, n.to_ascii_lowercase()),
            None => ("c4", spec.to_ascii_lowercase()),
        };
        let iv = SCALES
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, iv)| *iv)
            .ok_or_else(|| format!("unknown scale {spec:?}"))?;
        let b = root.as_bytes();
        let mut semi = match b.first().map(|c| c.to_ascii_uppercase()) {
            Some(b'C') => 0,
            Some(b'D') => 2,
            Some(b'E') => 4,
            Some(b'F') => 5,
            Some(b'G') => 7,
            Some(b'A') => 9,
            Some(b'B') => 11,
            _ => return Err(format!("bad scale root in {spec:?}")),
        };
        let mut i = 1;
        while i < b.len() && matches!(b[i], b'#' | b'b' | b'+') {
            semi += if b[i] == b'b' { -1 } else { 1 };
            i += 1;
        }
        let oct: i64 = if i < b.len() {
            root[i..]
                .parse()
                .map_err(|_| format!("bad scale root in {spec:?}"))?
        } else {
            4
        };
        Ok(((oct + 1) * 12 + semi, iv))
    }

    /// `scaleTranspose(amt)` on one note token within `spec`'s scale,
    /// strudel's `scaleOffset`: pitch-class → degree lookup, walk
    /// `amt` degrees, octave follows the degree walk. Non-member pcs
    /// quantize down to the nearest scale degree; non-note tokens
    /// pass through.
    fn scale_tok(tok: &str, spec: &str, amt: f64) -> String {
        let a = amt.round() as i64;
        if a == 0 {
            return tok.to_string();
        }
        let Some(m) = midi_of(tok) else {
            return tok.to_string();
        };
        let Ok((tonic, iv)) = scale_spec(spec) else {
            return tok.to_string();
        };
        let n = iv.len() as i64;
        let pc = m.rem_euclid(12);
        // degree index of the note's pc, walking iv up from the tonic
        // pc, cyclic, so the degree's octave offset stays relative to
        // the note's own octave: base = midi − iv[i0]
        let i0 = (0..n).find(|&i| (tonic + iv[i as usize]).rem_euclid(12) == pc);
        let (i0, base) = match i0 {
            Some(i) => (i, m - iv[i as usize]),
            None => {
                // non-member, snap to the scale degree just below:
                // the member pc the note sits the least above
                let mut best = 12i64;
                let mut best_i = n - 1;
                for i in 0..n {
                    let rel = (pc - (tonic + iv[i as usize]).rem_euclid(12)).rem_euclid(12);
                    if rel > 0 && rel < best {
                        best = rel;
                        best_i = i;
                    }
                }
                (best_i, m - best)
            }
        };
        let d = i0 + a;
        note_name(base + iv[d.rem_euclid(n) as usize] + 12 * d.div_euclid(n))
    }

    /// Interval shorthand → semitones: `3m`=3, `5P`=7, `7m`=10,
    /// `9M`=14, `13m`=20… (degree number + quality letter).
    fn interval_semis(s: &str) -> Option<i64> {
        let q = s.chars().last()?;
        let deg: i64 = s[..s.len() - q.len_utf8()].parse().ok()?;
        if deg < 1 {
            return None;
        }
        const BASE: [i64; 7] = [0, 2, 4, 5, 7, 9, 11];
        let cls = (deg - 1).rem_euclid(7);
        let base = BASE[cls as usize] + 12 * (deg - 1).div_euclid(7);
        let perfect = matches!(cls, 0 | 3 | 4);
        let off = match q {
            'P' if perfect => 0,
            'M' if !perfect => 0,
            'm' if !perfect => -1,
            'A' => 1,
            'd' if perfect => -1,
            'd' => -2,
            _ => return None,
        };
        Some(base + off)
    }

    /// Voicing dictionaries, strudel's interval-shape tables (each
    /// entry a space-joined shape above the chord root; the first
    /// shape is used, strudel's stateful voice-leading choice is out
    /// of scope for a stateless expansion).
    fn dict_shapes(dict: &str) -> Option<&'static [(&'static str, &'static [&'static str])]> {
        const LEFTHAND: &[(&str, &[&str])] = &[
            ("m7", &["3m 5P 7m 9M", "7m 9M 10m 12P"]),
            ("7", &["3M 6M 7m 9M", "7m 9M 10M 13M"]),
            ("^7", &["3M 5P 7M 9M", "7M 9M 10M 12P"]),
            ("69", &["3M 5P 6A 9M"]),
            ("m7b5", &["3m 5d 7m 8P", "7m 8P 10m 12d"]),
            ("7b9", &["3M 6m 7m 9m", "7m 9m 10M 13m"]),
            ("7b13", &["3M 6m 7m 9m", "7m 9m 10M 13m"]),
            ("o7", &["1P 3m 5d 6M", "5d 6M 8P 10m"]),
            ("7#11", &["7m 9M 11A 13A"]),
            ("7#9", &["3M 7m 9A"]),
            ("mM7", &["3m 5P 7M 9M", "7M 9M 10m 12P"]),
            ("m6", &["3m 5P 6M 9M", "6M 9M 10m 12P"]),
        ];
        const GUIDETONES: &[(&str, &[&str])] = &[
            ("m7", &["3m 7m", "7m 10m"]),
            ("m9", &["3m 7m", "7m 10m"]),
            ("7", &["3M 7m", "7m 10M"]),
            ("^7", &["3M 7M", "7M 10M"]),
            ("^9", &["3M 7M", "7M 10M"]),
            ("69", &["3M 6M"]),
            ("6", &["3M 6M", "6M 10M"]),
            ("m7b5", &["3m 7m", "7m 10m"]),
            ("7b9", &["3M 7m", "7m 10M"]),
            ("7b13", &["3M 7m", "7m 10M"]),
            ("o7", &["3m 6M", "6M 10m"]),
            ("7#11", &["3M 7m", "7m 10M"]),
            ("7#9", &["3M 7m", "7m 10M"]),
            ("mM7", &["3m 7M", "7M 10m"]),
            ("m6", &["3m 6M", "6M 10m"]),
        ];
        const TRIADS: &[(&str, &[&str])] = &[
            ("", &["1P 3M 5P", "3M 5P 8P", "5P 8P 10M"]),
            ("M", &["1P 3M 5P", "3M 5P 8P", "5P 8P 10M"]),
            ("m", &["1P 3m 5P", "3m 5P 8P", "5P 8P 10m"]),
            ("o", &["1P 3m 5d", "3m 5d 8P", "5d 8P 10m"]),
            ("aug", &["1P 3m 5A", "3m 5A 8P", "5A 8P 10m"]),
        ];
        match dict {
            "lefthand" => Some(LEFTHAND),
            "guidetones" => Some(GUIDETONES),
            "triads" => Some(TRIADS),
            _ => None,
        }
    }

    /// `"cm7"` → `(root pitch-class, "m7")`, letter, accidentals,
    /// then the quality string, normalized (`maj7`→`^7`, `dim7`→`o7`…).
    fn chord_parts(sym: &str) -> Option<(i64, String)> {
        let b = sym.as_bytes();
        let mut semi: i64 = match b.first()?.to_ascii_uppercase() {
            b'C' => 0,
            b'D' => 2,
            b'E' => 4,
            b'F' => 5,
            b'G' => 7,
            b'A' => 9,
            b'B' => 11,
            _ => return None,
        };
        let mut i = 1;
        while i < b.len() && matches!(b[i], b'#' | b'b' | b'+') {
            semi += if b[i] == b'b' { -1 } else { 1 };
            i += 1;
        }
        let q = match sym[i..].to_ascii_lowercase().as_str() {
            "maj7" | "major7" => "^7".into(),
            "min7" => "m7".into(),
            "dim7" => "o7".into(),
            "hdim7" | "min7b5" => "m7b5".into(),
            "mmaj7" | "minmaj7" => "mM7".into(),
            q => q.into(),
        };
        Some((semi.rem_euclid(12), q))
    }

    /// `"cm7"` in `"lefthand"` → `[63, 67, 70, 74]`, the
    /// dictionary's first shape over the root, octave-shifted into
    /// F3–A4 (strudel's `lefthand` range). Unknown symbols or
    /// qualities → `None`.
    fn chord_notes_of(sym: &str, dict: &str) -> Option<Vec<i64>> {
        let (pc, q) = chord_parts(sym)?;
        let shapes = dict_shapes(dict)?;
        let shape = shapes
            .iter()
            .find(|(k, _)| q == k.to_ascii_lowercase())
            .map(|(_, sh)| sh[0])?;
        let semis: Vec<i64> = shape.split(' ').filter_map(interval_semis).collect();
        if semis.is_empty() {
            return None;
        }
        // octave: place the shape inside the lefthand range F3..A4
        let mut base = pc + 60;
        while base + semis.iter().max()? > 81 {
            base -= 12;
        }
        while base + semis.iter().min()? < 53 {
            base += 12;
        }
        Some(semis.iter().map(|s| base + s).collect())
    }

    fn shift_tok(tok: &str, amt: f64) -> String {
        let a = amt.round() as i64;
        if a == 0 {
            return tok.to_string();
        }
        // a chord hap's tok is the voicing's note names space-joined,
        // transpose each word; unparseable words (drum samples) pass
        // through untouched
        if tok.contains(' ') {
            return tok
                .split(' ')
                .map(|w| shift_tok(w, amt))
                .collect::<Vec<_>>()
                .join(" ");
        }
        if let Some(m) = midi_of(tok) {
            return note_name(m + a);
        }
        if let Ok(i) = tok.parse::<i64>() {
            return (i + a).to_string();
        }
        tok.to_string()
    }
}

/// The music combinators written in Nina (`music.mim`), shipped with the
/// library through `Library::add_source` like std's opp operations.
pub const MUSIC_SRC: &str = include_str!("music.lina");
/// The scene vocabulary (`Img`) and the host pacts (`Draw`, `Respond`,
/// `Drag`, `Game`, `LitEv`, the drag machinery), library source like
/// `MUSIC_SRC`, so the host never depends on a page including `img` (H3).
pub const HOST_SRC: &str = include_str!("host.lina");

/// `Vm::compile` install closure contribution. Registers `Input`/`Ev`/
/// `Vec2`/`Vec3` and the `game` module's natives. Compose with
/// [`lina::library::std`].
pub fn install<'gc>(api: &mut Api<'_, 'gc>) {
    // Adding a native or a value type? Neither this table nor the
    // module table below is automatic — docs/host-natives.md is the
    // checklist, written after host::media took three round-trips.
    api.add_adt::<Key>(); // before Input/Ev, a field's Ty resolves eagerly
    api.add_adt::<Pad>(); // before Input, a field's Ty resolves eagerly
    api.add_adt::<Touch>(); // same, input.touches resolves eagerly
    api.add_adt::<TextMetric>(); // same, hostState.text_metrics resolves eagerly
    api.add_adt::<ReadReply>(); // same, hostState.reads resolves eagerly
    api.add_adt::<IoReply>(); // same, hostState.ios resolves eagerly
    api.add_adt::<InkStroke>(); // same, hostState.ink resolves eagerly
    api.add_adt::<Mic>(); // same, hostState.mic resolves eagerly
    api.add_adt::<MarkerPoint>();
    api.add_adt::<MarkerObservation>();
    api.add_adt::<MarkerFrame>();
    api.add_adt::<Joint>(); // before Skeleton, a field's Ty resolves eagerly
    api.add_adt::<Skeleton>(); // same, hostState.pose resolves eagerly
    api.add_adt::<TagPt>(); // before Tag, a field's Ty resolves eagerly
    api.add_adt::<Tag>(); // before Tags
    api.add_adt::<Tags>(); // same, hostState.tags resolves eagerly
    api.add_adt::<MidiPort>(); // before MidiState, a field's Ty resolves eagerly
    api.add_adt::<MidiState>(); // same, hostState.midi resolves eagerly
    api.add_adt::<PaperbotState>(); // hostState.paperbot resolves eagerly
    api.add_adt::<Media>(); // same, hostState.media resolves eagerly
    api.add_adt::<HostState>(); // same, input.host resolves eagerly
    api.add_adt::<PlayerIn>(); // same, input.players resolves eagerly
    api.add_adt::<Input>();
    api.add_adt::<GameLink>();
    api.add_adt::<GameWho>();
    api.add_adt::<Hap>(); // before Pat, same eager field-Ty rule
    api.add_adt::<Pat>();
    api.add_adt::<Voice>();
    api.add_adt::<Ev>();
    api.add_adt::<Color>();
    api.add_adt::<Spline>(); // std's Vec2 is installed first, spline.knots resolves eagerly
    api.add_adt::<HSpline>(); // same, hspline.knots resolves eagerly
    api.add_adt::<Sprite>(); // the `page.*` card handles
    api.add_adt::<Sample>();
    api.add_adt::<DataCard>();
    api.add_adt::<Level>();
    api.add_method(frame);
    api.add_method_named("name", key_name);
    api.add_assoc_of::<Key, _, _>("of", key_of);
    api.add_assoc_of::<Color, _, _>("rgb", col::rgb);
    api.add_assoc_of::<Color, _, _>("rgba", col::rgba);
    api.add_assoc_of::<Color, _, _>("gray", col::gray);
    api.add_assoc_of::<Color, _, _>("hex", col::hex);
    api.add_method(col::with_alpha);
    api.add_method(col::lerp);
    api.add_method(col::to_hex);
    api.add_assoc_of::<Spline, _, _>("new", spl::new);
    api.add_method(spl::at);
    api.add_method(spl::at_dist);
    api.add_method(spl::tangent);
    api.add_method(spl::len);
    api.add_method(spl::curvature);
    api.add_method(spl::closest);
    api.add_method(spl::progress);
    api.add_method(spl::pts);
    api.add_method(spl::value_at);
    api.add_assoc_of::<HSpline, _, _>("new", hspl::new);
    api.add_method(hspl::at);
    api.add_method(hspl::at_dist);
    api.add_method(hspl::tangent);
    api.add_method(hspl::len);
    api.add_method(hspl::curvature);
    api.add_method(hspl::closest);
    api.add_method(hspl::progress);
    api.add_method(hspl::pts);
    api.add_method(hspl::value_at);
    crate::coverage::install_hints(api);
    // tagged literals resolve in the prelude: `pat"…"` → `__lit_pat`
    api.add(music::__lit_pat);
    api.add(__lit_keys);
    let mut m = api.module("game");
    m.add(input);
    m.add(player_count);
    m.add(player);
    m.add(to_world);
    m.add(to_screen);
    m.add(events);
    m.add(bot_puppet);
    m.add(bot_take);
    m.add(rect);
    m.add(ellipse);
    m.add(line);
    m.add(arrow);
    m.add(path);
    m.add(dashed);
    m.add(poke);
    m.add(on);
    m.add(hit);
    m.add(hit_int);
    m.add(text);
    m.add(ctext);
    m.add(text_width);
    m.add(qr);
    m.add(sprite);
    m.add(tile);
    m.add(cam);
    m.add(cam_reset);
    m.add(push_tf);
    m.add(pop_tf);
    m.add(push_alpha);
    m.add(pop_alpha);
    m.add(prose);
    m.add(sfx);
    m.add(sample);
    m.add(sample_at);
    m.add(sample_note);
    m.add(burst);
    m.add(yield_frame);
    m.add(quit);
    m.add(quitting);
    m.add(nodrawing);
    m.add(fastruns);
    m.add(watch);
    m.add(link);
    m.add(link_ctx);
    m.add(back);
    m.add(raw_keys);
    m.add(pointer_lock);
    m.add(keys);
    m.add(achieve);
    m.add(score);
    m.add(sponsor);
    m.add(context);
    m.add(links);
    m.add(book);
    m.add(page);
    m.add(theme);
    m.add(who);
    m.add(pack);
    m.add(load);
    m.add(save);
    m.add(fps);
    m.add(set_fps);
    m.add(draw);
    m.add(draw_in);
    m.add(map_pt);
    m.add(bounds);
    #[cfg(feature = "squish")]
    crate::squish::install(api);
    // Manual registration, not a scan: a native missing here compiles
    // clean in Rust and fails every page that calls it with "no field
    // or method named". See docs/host-natives.md.
    let mut h = api.module("host");
    h.add(host::say);
    h.add(host::press);
    h.add(host::run);
    h.add(host::go);
    h.add(host::focus);
    h.add(host::spot);
    h.add(host::choices);
    h.add(host::insert);
    h.add(host::set_card);
    h.add(host::set_const);
    h.add(host::page);
    h.add(host::mode);
    h.add(host::cards);
    h.add(host::focused);
    h.add(host::game_on);
    h.add(host::portal_screen);
    h.add(host::portal_canvas);
    h.add(host::unportal);
    h.add(host::view_w);
    h.add(host::view_h);
    h.add(host::plane_cx);
    h.add(host::plane_cy);
    h.add(host::bot_x);
    h.add(host::bot_y);
    h.add(host::watch_pages);
    h.add(host::watch_ink);
    h.add(host::ink);
    h.add(host::mic);
    h.add(host::pose);
    h.add(host::tags);
    h.add(host::markers);
    h.add(host::media);
    h.add(host::pages);
    h.add(host::read);
    h.add(host::reads_clear);
    h.add(host::request_read);
    h.add(host::hash);
    h.add(host::checks);
    h.add(host::report);
    h.add(host::eval);
    // r[impl device.midi]
    let mut md = api.module("midi");
    md.add(midi::ports);
    md.add(midi::send);
    md.add(midi::note_on);
    md.add(midi::note_off);
    md.add(midi::cc);
    // r[impl device.paperbot]
    let mut pb = api.module("paperbot");
    pb.add(paperbot::state);
    pb.add(paperbot::lease);
    pb.add(paperbot::release);
    pb.add(paperbot::estop);
    pb.add(paperbot::cmd);
    // r[impl game.io]
    let mut i = api.module("io");
    i.add(io::fetch);
    i.add(io::wait);
    i.add(io::reap);
    i.add(io::clear);
    i.add(io::clear_all);
    let mut j = api.module("js");
    j.add(js::call);
    let mut mu = api.module("music");
    mu.add(music::note);
    mu.add(music::s);
    mu.add(music::midi);
    mu.add(music::notes);
    mu.add(music::pattern);
    mu.add(music::hz);
    mu.add(music::rate);
    mu.add(music::synth);
    mu.add(music::play);
    mu.add(music::play_with);
    mu.add(music::adsr);
    mu.add(music::play_for);
    mu.add(music::sfx);
    mu.add(music::ramp);
    mu.add(music::pat);
    mu.add(music::euclid);
    mu.add(music::chord_notes);
    mu.add(music::setcpm);
    mu.add(music::cpm);
    // the combining rules behind the function-valued combinators, the
    // combinators themselves are Nina (`music.mim`): `p.every(n, f)` is
    // `music::pat_every(p, f(p), n)`, `f` an ordinary closure
    mu.add(music::pat_every);
    mu.add(music::pat_when);
    mu.add(music::pat_sometimes);
    mu.add(music::pat_sometimes_by);
    mu.add(music::pat_off);
    // Pat combinators are methods, `p.mask("…").late(0.5)` chains
    api.add_method(music::fire);
    api.add_method(music::mask);
    api.add_method(music::mask_h);
    api.add_method(music::stretch);
    api.add_method(music::slow);
    api.add_method(music::fast);
    api.add_method(music::add);
    api.add_method(music::color);
    api.add_method_named("adsr", music::adsr_pat);
    api.add_method(music::room);
    api.add_method(music::stack);
    api.add_method(music::late);
    api.add_method(music::rev);
    api.add_method(music::transpose);
    api.add_method(music::structure);
    api.add_method(music::layer);
    api.add_method(music::delay);
    api.add_method(music::scale);
    api.add_method(music::voicing);
    api.add_method(music::tag);
    api.add_method(music::sound);
    // Voice slot mutators, `v.freq(480Hz).slide(-0.4)` chains
    api.add_method(music::freq);
    api.add_method(music::vol);
    api.add_method(music::jitter);
    api.add_method(music::slide);
    api.add_method(music::noise);
    api.add_method(music::echo);
    api.add_method(music::modu);
    api.add_method(music::sustain_lvl);
    // r[impl music.nina-source]
    // the function-valued combinators (`every`, `when`, `sometimes`,
    // `sometimes_by`, `off`, `jux`) are Nina source shipped with the
    // library, a closure is just a closure there
    api.library.add_source("<music>", MUSIC_SRC);
    // r[impl page.host-pacts]
    api.library.add_source("<host>", HOST_SRC);
    // `layout`, pure rect computation over taffy; page drivers and game
    // sessions share it, so it installs alongside rather than only in
    // `compile_page`.
    crate::layout::install(api);
    // `chan` — embedded-CRDT channels; a program's only door out of the
    // VM. See `crate::chan`'s module docs for the transport contract.
    crate::chan::install(api);
}

/// A compiled game program's shareable half. [`Game::compile_parts`]
/// emits it, [`Game::from_parts`] instantiates a fresh Vm from it, and
/// [`crate::sim::sweep_prebuilt`] reuses it across a whole hunt.
pub type Parts = (lina::vm::Program, lina::vm::Sources);

/// A running interactive program: a [`lina::Vm`] stepped one bytecode op at
/// a time until `game::yield_frame()` returns control to the host. Unlike
/// [`crate::Session`] the thread is expected to stay alive indefinitely,
/// game state is the point, not a side effect.
pub struct Game {
    /// The stepped program, exposed read-mostly for debug/test dumps
    /// (`vm.frames()` locals inspection is what `sample` reads).
    pub vm: lina::Vm,
    /// The program finished or faulted; `frame` is a no-op afterwards.
    pub finished: bool,
    /// Total bytecode ops executed across all frames.
    pub steps: u64,
    /// Deck containers [`observe`](Self::observe) diffs for plays
    /// (e.g. `["w.decks"]`, element index = side). Empty = no
    /// tracking. A play is a card leaving the hand zone, so produced
    /// units (spawner buildings) never register, only real plays do.
    pub deck_watch: Vec<String>,
    /// Hand size: the first `play_hand` queue elements are the hand;
    /// a card that leaves that zone was played. 0 = no diffing.
    pub play_hand: usize,
    /// Plays observed so far, `(side, card)` in order. Public
    /// information: it is exactly what a spectator sees hit the
    /// field, never the unplayed deck. Snapshot/restore carries it,
    /// so search rollouts keep a consistent log.
    pub plays: Vec<(f64, f64)>,
    /// Last hand seen per side under `deck_watch`, the diff state
    /// [`observe`](Self::observe) plays are computed from.
    hands: BTreeMap<i64, Vec<i64>>,
    /// The op budget one `frame` may run before the entry faults:
    /// `FRAME_OP_BUDGET + 1` unless [`set_op_budget`](Self::set_op_budget)
    /// overrides it.
    op_budget: u64,
}

/// Ops one frame may run before we assume the loop forgot `yield_frame`
/// (an infinite `while` with no yield would otherwise hang the host).
const FRAME_OP_BUDGET: u64 = 1_000_000;

fn inspect_field(v: &lina::vm::Inspect, seg: &str) -> Option<lina::vm::Inspect> {
    use lina::vm::Inspect;
    match v {
        Inspect::Instance { fields, .. } | Inspect::Dict(fields) => {
            fields.iter().find(|(n, _)| n == seg).map(|(_, v)| v.clone())
        }
        Inspect::Array(xs) => xs.get(seg.parse::<usize>().ok()?).cloned(),
        Inspect::Ints(xs) => xs.get(seg.parse::<usize>().ok()?).map(|x| Inspect::Int(*x)),
        Inspect::Floats(xs) => xs.get(seg.parse::<usize>().ok()?).map(|x| Inspect::Float(*x)),
        _ => None,
    }
}

fn inspect_number(v: &lina::vm::Inspect) -> Option<f64> {
    use lina::vm::Inspect;
    match v {
        Inspect::Int(i) => Some(*i as f64),
        Inspect::Float(x) => Some(*x),
        Inspect::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        // a variant reads as its declaration ordinal. `Out::Playing` is 0 like
        // the int flag it replaced, decided variants are nonzero
        Inspect::Instance {
            variant: Some(ord), ..
        } => Some(*ord as f64),
        _ => None,
    }
}

/// Every value `segs` reaches from `v` (`Some` when numeric). A `*`
/// segment fans an array out over its elements (a dict over its field
/// values; anything else passes through, so `side=Red.*.hp` can follow
/// a filter without re-descending). A `name=lit` segment keeps only
/// the array elements whose `name` field reads as `lit` (a number, or
/// a variant by name) so `w.units.side=Red.*.hp` names "hp of
/// everything on the red side" and `count:w.units.side=Red.*` its
/// headcount.
fn sample_walk<'a>(v: &'a lina::vm::Inspect, segs: &[&str], out: &mut Vec<Option<f64>>) {
    use lina::vm::Inspect;
    if segs.is_empty() {
        out.push(inspect_number(v));
        return;
    }
    let seg = segs[0];
    let rest = &segs[1..];
    if seg == "*" {
        match v {
            Inspect::Array(xs) => xs.iter().for_each(|x| sample_walk(x, rest, out)),
            Inspect::Ints(xs) => xs.iter().for_each(|x| sample_walk(&Inspect::Int(*x), rest, out)),
            Inspect::Floats(xs) => xs.iter().for_each(|x| sample_walk(&Inspect::Float(*x), rest, out)),
            Inspect::Dict(fs) => fs.iter().for_each(|(_, x)| sample_walk(x, rest, out)),
            _ => sample_walk(v, rest, out),
        }
        return;
    }
    if let Some((name, lit)) = seg.split_once('=') {
        if let Inspect::Array(xs) = v {
            let want = lit.parse::<f64>().ok();
            for x in xs {
                let field = inspect_field(x, name);
                let hit = match want {
                    Some(n) => field.as_ref().and_then(inspect_number) == Some(n),
                    // a variant by name: `side=Red` matches `Team::Red`
                    None => field.is_some_and(|f| variant_is(&f, lit)),
                };
                if hit {
                    sample_walk(x, rest, out);
                }
            }
        }
        return;
    }
    if let Some(next) = inspect_field(v, seg) {
        sample_walk(&next, rest, out);
    }
}

/// Does `v` name the variant `lit`. `Team::Red` for `Red` or `Team::Red`?
fn variant_is(v: &lina::vm::Inspect, lit: &str) -> bool {
    matches!(v, lina::vm::Inspect::Instance { type_name, fields, .. }
        if fields.is_empty()
            && (type_name == lit || type_name.rsplit_once("::").is_some_and(|(_, n)| n == lit)))
}

impl Game {
    /// Compile `source` with std + the `game` library. `check` lines
    /// still compile in as `#[test]` bodies, same as `live_draws`.
    pub fn compile(source: &str) -> Result<Self, String> {
        Self::compile_inner(source, false)
    }

    /// Compile a [`coverage::instrument`](crate::coverage::instrument)ed
    /// program, its `cov::` probes fill the counts [`take_hits`](Self::take_hits) drains.
    pub fn compile_cov(plan: &crate::coverage::Plan) -> Result<Self, String> {
        Self::compile_inner(&plan.text, true)
    }

    /// Drain the probe counts since the last call (empty when not
    /// instrumented).
    pub fn take_hits(&self) -> crate::coverage::Hits {
        crate::coverage::take_hits(&self.vm)
    }

    /// Drain the comparison-operand log, the cmplog buffer a fuzzer
    /// harvests for constants and redqueen substitutions.
    pub fn take_cmps(&self) -> Vec<crate::coverage::CmpRec> {
        crate::coverage::take_cmps(&self.vm)
    }

    fn compile_vm(source: &str, cov: bool) -> Result<lina::Vm, String> {
        crate::runtime::check_modules(source, crate::runtime::Runtime::Game)?;
        let source = crate::manifest::with_host_marks(source);
        lina::vm::Vm::compile(source.as_ref(), |api| {
            crate::runtime::install(api, crate::runtime::Runtime::Game);
            if cov {
                crate::coverage::install(api);
            }
        })
        .map(|mut vm| {
            crate::tiering::maybe_enable(&mut vm);
            crate::runtime::set(&vm, crate::runtime::Runtime::Game);
            vm
        })
        .map_err(|e| e.to_string())
    }

    fn compile_inner(source: &str, cov: bool) -> Result<Self, String> {
        let mut vm = Self::compile_vm(source, cov)?;
        // Entry-point mode: a program that declares `init`/`tick`/
        // `update`/`draw` fns but never yields a frame itself gets the
        // canonical loop synthesized after its top level, the probe's
        // item table is the same compile the explicit-loop path uses.
        // A splice that fails to compile falls back to the plain
        // program: the driver is strictly additive, never the reason a
        // previously-valid source stops compiling. Whether the program
        // yields a frame itself is the checker's inferred top-level
        // effect set, not a text search: a comment or a string that
        // names `yield_frame` does not count.
        // r[impl page.manifest.yields]
        let fx = vm.script_fx().iter().fold(shared::Fx::empty(), |a, (_, f)| a | *f);
        // An ungraded call makes the set a floor with every flag on, so it
        // cannot say no: then the manifest answers, from whether the top
        // level reaches `game::yield_frame` by resolved names (still no
        // text: a comment does not count). The evalworld tour hit this:
        // its loop yields through ungraded calls, and the driver ran
        // `tick` on a world it never built.
        let yields = if fx.contains(shared::Fx::UNAUDITED) {
            crate::manifest::manifest(source).map(|m| m.yields).unwrap_or(true)
        } else {
            crate::manifest::fx_yields(fx)
        };
        if !yields {
            if let Some(driver) = Self::entry_driver(&mut vm) {
                if let Ok(v) = Self::compile_vm(&format!("{source}\n{driver}"), cov) {
                    vm = v;
                }
            }
        }
        if cov {
            vm.fixture::<crate::coverage::CovHits>().record_hints();
        }
        // games run on the main thread next to the user's documents
        vm.set_mem_budget(crate::game_mem_budget());
        Ok(Self {
            vm,
            finished: false,
            steps: 0,
            deck_watch: Vec::new(),
            play_hand: 0,
            plays: Vec::new(),
            hands: BTreeMap::new(),
            op_budget: FRAME_OP_BUDGET + 1,
        })
    }
    /// - `tick`/`update` steps it, `tick(w)`, `tick(w, input)` or
    ///   `tick(w, input, events)` by arity, and a `tick()` with no
    ///   world arg runs unassigned for global-state styles,
    /// - `step` (or `tick`) returning `Recur<W, Outcome>` runs as a
    ///   coalgebraic game loop: `Recur::Next(w)` advances and draws,
    ///   `Recur::Done(outcome)` draws `draw_done` (or `draw`), yields a
    ///   final frame, and exits the loop cleanly,
    /// - `draw` renders it, `draw(w)`/`draw()` by arity, or, with no
    ///   `draw` fn, the built-in `game::draw(w)` scene walk: a plain
    ///   `tick`+data program still paints.
    ///
    /// The checked spelling is `impl Game for W` (the pact in
    /// `img.mimas`): the world is a `Draw`, `tick` steps it on input and
    /// events, `update` on `dt`, `paint` renders — the last two default
    /// in the pact, so the impl may write only `tick`. Pact membership
    /// wins over the free fns when both exist, and the loop calls through
    /// the pact (via `__game_frame`), so a type's own `tick` beside its
    /// impl never stands in for the pact's.
    // r[impl page.host-pacts.dispatch]
    fn entry_driver(vm: &mut lina::Vm) -> Option<String> {
        let struct_names = vm.struct_names();
        let f = |n: &str| vm.root().function(n);
        let init = if f("init").is_some() {
            "let __w = init();"
        } else {
            // `let __w = null` is a bare-null binding (compile error), so
            // seed through the datapack, dynamic-typed, `null` at runtime
            // when the page has no pack card.
            "let __w = game::pack();"
        };
        let game_pact = vm
            .root()
            .types
            .values()
            .any(|t| t.implements.iter().any(|p| p == "Game"));
        if game_pact {
            // The world binds as a `Game`. `Game::tick(__w, ..)` answers
            // the pact's `Self`, which the checker types as `Game`, so a
            // binding typed `W` by `init()` cannot take it back and the
            // whole driver splice fails (then nothing ever paints). The
            // value stays the page's `W`, and each call dispatches to its
            // impl.
            let init = if f("init").is_some() {
                "let __w: Game = init();"
            } else {
                init
            };
            return Some(format!(
                "\n// host driver — `impl Game`, no explicit loop\n{init}\n\
                 while !game::quitting() {{\n    \
                 let __inp = game::input();\n    \
                 __w = __game_frame(__w, __inp, game::events());\n    \
                 game::yield_frame();\n}}\n"
            ));
        }
        let returns_recur = |n: &str| {
            f(n).and_then(|g| vm.signature(g.body)).is_some_and(|h| {
                matches!(
                    &*h.return_ty,
                    shared::Ty::Adt(aid, args)
                        if args.len() == 2
                            && struct_names.get(aid.index()).is_some_and(|nm| nm == "Recur")
                )
            })
        };
        let arity = |n: &str| {
            f(n)
                .and_then(|g| vm.signature(g.body))
                .map(|h| h.parameters.len())
                .unwrap_or(1)
        };
        let draw = f("draw").is_some();
        let draw_line = match (draw, arity("draw")) {
            (true, 0) => "draw();".to_string(),
            (true, n) => format!("draw(__w{});", ", null".repeat(n.saturating_sub(1))),
            (false, _) => "game::draw(__w);".to_string(),
        };
        // Coalgebraic game loop: `step(...) -> Recur<W, Outcome>` or
        // `tick(...) -> Recur<W, Outcome>`. `Recur::Next(w)` continues;
        // `Recur::Done(outcome)` paints the final frame and exits cleanly.
        if let Some(coalg) = ["step", "tick"].iter().copied().find(|n| returns_recur(n)) {
            let call = match arity(coalg) {
                0 => format!("{coalg}()"),
                n => {
                    let mut args = vec!["__w".to_string()];
                    if n >= 2 {
                        args.push("game::input()".into());
                    }
                    if n >= 3 {
                        args.push("game::events()".into());
                    }
                    while args.len() < n {
                        args.push("null".into());
                    }
                    format!("{coalg}({})", args.join(", "))
                }
            };
            let done_draw = if f("draw_done").is_some() {
                match arity("draw_done") {
                    0 => "draw_done();".to_string(),
                    1 => "draw_done(__done);".to_string(),
                    n => format!(
                        "draw_done(__w, __done{});",
                        ", null".repeat(n.saturating_sub(2))
                    ),
                }
            } else {
                draw_line.clone()
            };
            return Some(format!(
                "\n// host driver — coalgebraic `{coalg}` -> `Recur<W, Outcome>`\n{init}\n\
                 while !game::quitting() {{\n    \
                 match {call} {{\n        \
                 Recur::Next(__next) => {{\n            \
                 __w = __next;\n            \
                 {draw_line}\n            \
                 game::yield_frame();\n        \
                 }}\n        \
                 Recur::Done(__done) => {{\n            \
                 let _ = __done;\n            \
                 {done_draw}\n            \
                 game::yield_frame();\n            \
                 break;\n        \
                 }}\n    \
                 }}\n}}\n"
            ));
        }
        let tick = ["tick", "update"].iter().find(|n| f(n).is_some());
        if tick.is_none() && f("init").is_none() && !draw {
            return None;
        }
        let mut s = String::from("\n// host driver — entry points, no explicit loop\n");
        s.push_str(init);
        s.push('\n');
        s.push_str("while !game::quitting() {\n");
        if let Some(t) = tick {
            let call = match arity(t) {
                0 => format!("{t}()"),
                n => {
                    let mut args = vec!["__w".to_string()];
                    if n >= 2 {
                        args.push("game::input()".into());
                    }
                    if n >= 3 {
                        args.push("game::events()".into());
                    }
                    while args.len() < n {
                        args.push("null".into());
                    }
                    format!("__w = {t}({})", args.join(", "))
                }
            };
            s.push_str(&format!("    {call};\n"));
        }
        s.push_str(&format!("    {draw_line}\n"));
        s.push_str("    game::yield_frame();\n}\n");
        Some(s)
    }

    /// Compile `source` once into reusable [`Parts`],
    /// sweeps instantiate one VM per node per seed, and the front end
    /// (parse/solve/lower/emit) is the same work for all of them.
    pub fn compile_parts(source: &str) -> Result<Parts, String> {
        crate::runtime::check_modules(source, crate::runtime::Runtime::Game)?;
        let source = crate::manifest::with_host_marks(source);
        lina::vm::Vm::compile_parts(&[("<compile>", source.as_ref())], |api| {
            crate::runtime::install(api, crate::runtime::Runtime::Game);
        })
        .map_err(|e| e.to_string())
    }

    /// Instantiate a [`compile_parts`] program, `compile` minus the
    /// front end; the natives still install into this VM's arena.
    pub fn from_parts(program: lina::vm::Program, sources: lina::vm::Sources) -> Self {
        let mut vm = lina::vm::Vm::new();
        vm.load_prebuilt(program, sources, |api| {
            crate::runtime::install(api, crate::runtime::Runtime::Game);
        });
        crate::tiering::maybe_enable(&mut vm);
        crate::runtime::set(&vm, crate::runtime::Runtime::Game);
        vm.set_mem_budget(crate::game_mem_budget());
        Self {
            vm,
            finished: false,
            steps: 0,
            deck_watch: Vec::new(),
            play_hand: 0,
            plays: Vec::new(),
            hands: BTreeMap::new(),
            op_budget: FRAME_OP_BUDGET + 1,
        }
    }

    /// Install this session's surroundings, called once right after
    /// compile, before the first frame. A `seed` in it pins the random
    /// stream before `__init` runs (top-level code first executes inside
    /// the opening [`frame`](Self::frame)).
    pub fn set_env(&mut self, env: GameEnv) {
        if let Some(s) = env.seed {
            self.set_rng_seed(s);
        }
        *self.vm.fixture::<GameIo>().env.borrow_mut() = env;
    }

    /// Pin this session's rank in the sorted author set, `game::player()`
    /// reads it. `Rollback` sets it at start; hosts with their own ranking
    /// can too (0 = the solo shape, which is also the default).
    pub fn set_player_idx(&mut self, idx: i64) {
        self.vm.fixture::<GameIo>().player_idx.set(idx);
    }

    /// The input last fed, tape/rollback hosts verify what a frame
    /// actually saw (`players[]` after synthesis, `dt`, `host`).
    pub fn fed_input(&self) -> Input {
        self.vm.fixture::<GameIo>().input.borrow().clone()
    }

    /// Queue already-decoded edge events for the next frame. A binary
    /// host feed (MIDI input) uses this: unlike `feed`, it touches
    /// neither the input snapshot nor the frame's drained effects.
    pub fn queue_events(&mut self, events: Vec<Ev>) {
        self.vm.fixture::<GameIo>().events.borrow_mut().extend(events);
    }

    /// Set this frame's input snapshot and append its edge events.
    pub fn feed(&mut self, input: Input, events: Vec<Ev>) {
        let io = self.vm.fixture::<GameIo>();
        // A feed without a `players` array is single-player: player 0
        // mirrors the top-level fields so `players[0]` always exists.
        let mut input = input;
        if input.players.is_empty() {
            input.players = vec![PlayerIn::of(&input)];
        }
        *io.input.borrow_mut() = input;
        io.events.borrow_mut().extend(events);
        io.out.borrow_mut().clear();
    }

    /// Set the flag `game::quitting()` reports, e.g. the host leaving
    /// fullscreen. The game's own `while !quitting()` loop decides what to
    /// do with it.
    pub fn request_quit(&mut self) {
        self.vm.fixture::<GameIo>().quit.set(true);
    }

    /// Whether `game::quit()` or `request_quit` has fired.
    pub fn quitting(&self) -> bool {
        self.vm.fixture::<GameIo>().quit.get()
    }

    /// The session's declared frame cadence, a `game::set_fps`
    /// override or the env's `fps`; 0 when nothing was declared, in
    /// which case the host paces at its own rate. Riding every
    /// `gameFrame` rep, it's what the host's pump divider reads.
    pub fn declared_fps(&self) -> f64 {
        fps_declared(&self.vm.fixture::<GameIo>())
    }

    /// `nodraw` on/off: run the game headless. Shared loops
    /// (`game_loop`, `time_loop`) read `game::nodrawing()` each frame
    /// and skip the `draw` call itself, so the draw code's ops are
    /// never spent; a draw that runs anyway (a custom loop's, or one
    /// called mid-tick) still has prim construction and the
    /// `draw`/`draw_in` scene walk gated on the same flag. State stays
    /// exact — `tick` owns the rules, `draw` only paints them — and
    /// `primcap` keeps pushes observable when a host wants the frame's
    /// output without its cost.
    pub fn set_nodraw(&self, on: bool) {
        self.vm.fixture::<GameIo>().nodraw.set(on);
    }

    /// Whether [`set_nodraw`](Self::set_nodraw) is on.
    pub fn nodraw(&self) -> bool {
        self.vm.fixture::<GameIo>().nodraw.get()
    }

    /// `fastruns` on/off: when on, `game::fastruns()` tells the world's
    /// run scheduler to give each block run enough fuel to finish in
    /// the step it started — blocks answer at once instead of over
    /// many frames. A headless/sim host pairs it with a lifted
    /// [`set_op_budget`](Self::set_op_budget), since a whole run lands
    /// inside one frame.
    pub fn set_fastruns(&self, on: bool) {
        self.vm.fixture::<GameIo>().fastruns.set(on);
    }

    /// Whether [`set_fastruns`](Self::set_fastruns) is on.
    pub fn fastruns(&self) -> bool {
        self.vm.fixture::<GameIo>().fastruns.get()
    }

    /// The op budget `frame` enforces each entry, in bytecode ops.
    /// `FRAME_OP_BUDGET + 1` by default; a sim host that wants a long
    /// step to land in one frame raises it here.
    pub fn set_op_budget(&mut self, ops: u64) {
        self.op_budget = ops;
    }

    /// `primcap` on/off: under `nodraw`, keep `push` collecting the
    /// emitted `DrawPrim`s so a search host can read the frame's
    /// scene objects as policy observations. The expensive half,
    /// the `draw`/`draw_in` scene walk, stays skipped.
    pub fn set_primcap(&self, on: bool) {
        self.vm.fixture::<GameIo>().primcap.set(on);
    }

    /// True once the program has exited its main loop (e.g. via `Recur::Done`
    /// in a coalgebraic game loop, `game::quitting()`, or end of top level).
    pub fn is_finished(&self) -> bool {
        self.finished
    }

    /// [`feed`] + [`frame`], the common host operation.
    pub fn feed_and_frame(
        &mut self,
        input: Input,
        events: Vec<Ev>,
    ) -> Result<Vec<DrawPrim>, String> {
        self.feed(input, events);
        self.frame()
    }

    /// Step until `yield_frame`, program end, a fault, or the op budget.
    /// Returns the prims drawn since the last frame (the buffer drains).
    /// `run_frame` batches FUEL ops per dispatch; `yield_frame` pauses it
    /// mid-batch via `State::paused`, so one frame is one entry.
    pub fn frame(&mut self) -> Result<Vec<DrawPrim>, String> {
        if self.finished {
            return self.frame_inner();
        }
        let started = web_time::Instant::now();
        let steps_before = self.steps;
        let out = self.frame_inner();
        crate::metrics::count("game.frames", 1);
        crate::metrics::count("game.ops", self.steps.saturating_sub(steps_before));
        crate::metrics::time_ms("game.frame", started.elapsed().as_secs_f64() * 1000.0);
        out
    }

    fn frame_inner(&mut self) -> Result<Vec<DrawPrim>, String> {
        let io = self.vm.fixture::<GameIo>();
        io.yielded.set(false);
        self.vm.set_op_budget(self.op_budget);
        if !self.finished {
            match self.vm.run_frame() {
                Ok(true) => self.finished = true,
                Ok(false) => {}
                Err(e) => {
                    self.finished = true;
                    self.steps += self.op_budget - self.vm.ops_left();
                    if e.downcast_ref::<lina::vm::LocatedRtErr>()
                        .is_some_and(|l| matches!(l.kind, lina::vm::RtErr::OutOfFuel))
                    {
                        return Err(format!(
                            "frame ran {FRAME_OP_BUDGET} ops without yield_frame"
                        ));
                    }
                    // Land the fault on its source line, a bare runtime
                    // error string leaves you guessing which op died.
                    let at = self
                        .vm
                        .current_position()
                        .and_then(|(body, pc, loc)| {
                            self.vm.source_text(loc.file_id).map(|text| {
                                let line =
                                    text[..loc.span.start.min(text.len())].matches('\n').count()
                                        + 1;
                                let name = self.vm.chunk_name(body).unwrap_or("?");
                                format!(" (in {name}, pc {pc}, line {line})")
                            })
                        })
                        .unwrap_or_default();
                    return Err(format!("{e}{at}"));
                }
            }
            self.steps += self.op_budget - self.vm.ops_left();
        }
        close_tfs(&io);
        let prims = io.scene.borrow_mut().drain();
        Ok(prims)
    }

    /// The frame's one-shot effects, sounds and particle bursts,
    /// drained once here (call after [`frame`]). These are edge events,
    /// not retained draws: the host plays/spawns each exactly once.
    pub fn take_out(&mut self) -> Vec<GameOut> {
        std::mem::take(&mut *self.vm.fixture::<GameIo>().out.borrow_mut())
    }

    /// Open or close the frame inspector for this session: while open,
    /// each drawn node remembers the source line of the call that made it.
    // r[impl page.scene.inspect]
    pub fn set_inspect(&self, on: bool) {
        self.vm.fixture::<GameIo>().inspect.set(on);
    }

    /// The last frame's call-site lines, 1-based, parallel to its prims
    /// (0 where unknown). Empty while the inspector is closed.
    pub fn prim_lines(&self) -> Vec<usize> {
        let io = self.vm.fixture::<GameIo>();
        let scene = io.scene.borrow();
        let mut tables = std::collections::HashMap::new();
        scene
            .last_srcs
            .iter()
            .map(|loc| {
                let Some(loc) = loc.filter(|l| !l.is_synthetic()) else { return 0 };
                let Some(src) = self.vm.source_text(loc.file_id()) else { return 0 };
                let table = tables.entry(loc.file_id()).or_insert_with(|| crate::LineTable::new(&src));
                table.line_col16(&src, loc.span.start(), loc.span.len()).0
            })
            .collect()
    }

    /// `page::` in a game session (H7: every runtime). Has the program
    /// read its page? Then the host feeds the cards (`set_page_cards`)
    /// whenever they change; the first reads answer empty.
    // r[impl page.mod.session]
    pub fn page_wanted(&self) -> bool {
        crate::pagemod::wanted(&self.vm)
    }

    /// Feed the page's cards to `page::cards()` and friends.
    pub fn set_page_cards(&self, cards: Vec<crate::pagemod::Card>) {
        crate::pagemod::set_cards(&self.vm, cards);
    }

    /// `ink::` in a game session: the sprite names the program has read.
    /// The host feeds each one's bake (`set_ink`) and feeds again when
    /// the bake changes.
    // r[impl game.ink.feed]
    pub fn ink_wanted(&self) -> Vec<String> {
        crate::inkmod::wanted(&self.vm)
    }

    /// Feed sprite `name`'s bake to `ink::`: `w`×`h` RGBA, rows top-down.
    pub fn set_ink(&self, name: &str, w: usize, h: usize, rgba: Vec<u8>) -> Result<(), String> {
        crate::inkmod::set_raster(&self.vm, name, w, h, rgba)
    }

    /// The `page::` ops the frames since the last call recorded, for the
    /// host to apply through its op dispatcher.
    pub fn take_scene(&self) -> Vec<crate::scene::SceneCmd> {
        crate::scene::take_cmds(&self.vm)
    }

    /// Feed the frame's `scenePeers` to `scene::peers()`.
    pub fn scene_feed(&self, v: &serde_json::Value) {
        crate::scene::feed_json(&self.vm, v);
    }

    pub fn take_page_ops(&self) -> Vec<serde_json::Value> {
        crate::pagemod::take_ops(&self.vm)
    }

    /// The value a `game::watch(name, v)` kept, inspected live: the
    /// headless observation channel — a run with `set_nodraw` draws
    /// nothing, so the host reads state, not pixels. `None` when no
    /// frame has watched that name yet.
    pub fn watch(&self, name: &str) -> Option<lina::vm::Inspect> {
        self.vm
            .fixture::<GameIo>()
            .watches
            .borrow()
            .get(name)
            .and_then(|s| self.vm.inspect_stashed(s))
    }

    /// The `op-count` build's per-function op tally: `(name, ops)`
    /// rows, largest first — the answer to "which function ate the
    /// frame budget". `None` when built without `--features op-count`;
    /// for per-frame totals, diff [`steps`](Self::steps) around
    /// `frame`, which is always counted.
    pub fn op_histogram(&self) -> Option<Vec<(String, u64)>> {
        #[cfg(feature = "op-count")]
        {
            Some(self.vm.op_histogram())
        }
        #[cfg(not(feature = "op-count"))]
        {
            None
        }
    }

    /// The op-cost call tree: `(depth, name, incl, own)` rows in DFS
    /// order — `incl` counts every op run under that call edge, `own`
    /// the ops spent in the callee itself. Always on; see
    /// `Vm::op_tree` for the edge semantics.
    pub fn op_tree(&self) -> Vec<(usize, String, u64, u64)> {
        self.vm.op_tree()
    }

    /// Call frequency per callee: `(name, count)` rows, largest first —
    /// how often each function was entered, next to `op_histogram`'s
    /// cost. Always on; reads `Trace.calls` without draining it.
    pub fn call_histogram(&self) -> Vec<(String, u64)> {
        self.vm.call_histogram()
    }

    // ----- `chan` embedded-CRDT transport -----------------------------------
    //
    // The host-side pump: each `chan:<name>` wire list on the page carries
    // opaque `export(updates)` frames between this session's inner docs and
    // everyone else's. See `crate::chan`'s module docs for the contract.

    /// Names of every channel the program has opened, feed each one its
    /// pending wire frames (via [`Game::chan_feed`]) before stepping.
    pub fn chan_names(&self) -> Vec<String> {
        crate::chan::chan_names(&self.vm)
    }

    /// Deliver wire frames to `name`'s embedded doc, `import_batch`
    /// merges, so duplicates and reorder are both fine.
    pub fn chan_feed(&mut self, name: &str, frames: Vec<Vec<u8>>) -> Result<(), String> {
        crate::chan::feed_chan_frames(&self.vm, name, frames)
    }

    /// `(name, frame)` pairs emitted since the last take, append each to
    /// the page's `chan:<name>` list to put it on the wire.
    pub fn chan_take(&mut self) -> Result<Vec<(String, Vec<u8>)>, String> {
        crate::chan::take_chan_frames(&self.vm)
    }

    /// Deterministic peer ids for channel docs, a sim harness calls this
    /// before the program's first `chan::open`.
    pub fn set_chan_seed(&self, seed: u64) {
        crate::chan::set_chan_seed(&self.vm, seed)
    }

    /// Deterministic stream for every `random`/`shuffle`/`choose` op,
    /// the other half of "chan is the only door": library randomness
    /// draws from the per-Vm [`lina::vm::fixtures::Rng`], so seeding it
    /// here makes the whole run replayable. Unseeded keeps fresh entropy
    /// per draw, same as before.
    pub fn set_rng_seed(&self, seed: u64) {
        self.vm.fixture::<lina::vm::fixtures::Rng>().seed(seed)
    }

    /// The RNG stream's live position, snapshot into checkpoints so a
    /// resumed run continues the same sequence.
    pub fn rng_state(&self) -> Option<u64> {
        self.vm.fixture::<lina::vm::fixtures::Rng>().state()
    }

    /// Queue exact `[0,1)` values for the next program draws, hook a
    /// *specific* `random` call without disturbing the stream around it.
    pub fn script_rng(&self, values: impl IntoIterator<Item = f64>) {
        self.vm.fixture::<lina::vm::fixtures::Rng>().script(values)
    }

    /// Hook every `chan` read on this node, fires inside the op before
    /// the doc answers; the closure may record the site or
    /// `ChanIo::feed` frames so this exact read observes them. See
    /// [`crate::chan::add_read_hook`].
    pub(crate) fn on_chan_read(
        &self,
        hook: impl FnMut(&crate::chan::ChanIo, &crate::chan::ChanRead) -> Result<(), String> + 'static,
    ) {
        crate::chan::add_read_hook(&self.vm, hook)
    }

    /// A full-snapshot wire frame for `name`, every op the embedded
    /// doc holds, not a since-watermark delta. A sim harness uses this
    /// for a late joiner's hello or a post-drop resync. `None` when the
    /// channel isn't open.
    pub fn chan_snapshot(&self, name: &str) -> Option<Vec<u8>> {
        crate::chan::chan_snapshot(&self.vm, name)
    }

    /// A checkpoint frame covering `frames`: everything the wire list
    /// holds is fed to the inner doc first (idempotent merge), then the
    /// doc's full `Snapshot` is exported. The result provably spans
    /// every frame it replaces, so `Page::chan_compact` may drop them.
    /// `None` when the channel isn't open, nothing authoritative to
    /// checkpoint from, leave the list alone.
    pub fn chan_compact(&self, name: &str, frames: Vec<Vec<u8>>) -> Option<Vec<u8>> {
        crate::chan::chan_compact_frame(&self.vm, name, frames)
    }

    /// `name`'s merged state, the deep value of its root map, for
    /// sim-harness convergence checks. `None` if the channel isn't open.
    pub fn chan_state(&self, name: &str) -> Option<loro::LoroValue> {
        crate::chan::chan_state(&self.vm, name)
    }

    /// `name`'s inner-doc peer id — the `chan::id()` this node's program
    /// sees. `None` if the channel isn't open.
    pub fn chan_id(&self, name: &str) -> Option<i64> {
        crate::chan::chan_id(&self.vm, name)
    }

    /// `name`'s inner-doc version vector, what this copy has imported.
    /// Pair with [`chan_export_since`](Game::chan_export_since) for a
    /// vv-announce → delta-answer resync. `None` if the channel isn't
    /// open.
    pub fn chan_vv(&self, name: &str) -> Option<loro::VersionVector> {
        crate::chan::chan_vv(&self.vm, name)
    }

    /// `export(updates)` covering the ops `vv` doesn't name, what a
    /// resyncing peer that already holds `vv` still needs. `None` if
    /// the channel isn't open.
    pub fn chan_export_since(&self, name: &str, vv: &loro::VersionVector) -> Option<Vec<u8>> {
        crate::chan::chan_export_since(&self.vm, name, vv)
    }

    /// `print`/`warn` lines emitted since the last drain, with their call
    /// sites in the compiled source, the same shape [`crate::live_draws_full`]
    /// reports, so a host renders them identically (a warn marks the span
    /// rather than logging). Drained once per frame like [`take_out`].
    pub fn take_lines(&mut self) -> Vec<crate::PrintLine> {
        let mut tables = std::collections::HashMap::new();
        self.vm
            .fixture::<lina::vm::fixtures::Prints>()
            .take()
            .into_iter()
            .filter_map(|(loc, kind, text)| {
                if loc.is_synthetic() {
                    return None;
                }
                let src = self.vm.source_text(loc.file_id())?;
                // one line table per source, not a scan from byte 0 per print
                let table = tables
                    .entry(loc.file_id())
                    .or_insert_with(|| crate::LineTable::new(&src));
                let (line, col, len) = table.line_col16(&src, loc.span.start(), loc.span.len());
                Some(crate::PrintLine {
                    line,
                    col,
                    len,
                    text,
                    warn: kind == lina::vm::fixtures::PrintKind::Warn,
                })
            })
            .collect()
    }

    /// Named locals on the top frame, where the game's world lives, as
    /// gc-free captures for a debug view.
    pub fn resolve_name(&mut self, lexeme: &str) -> Option<lina::vm::Captured> {
        self.vm.resolve_name(lexeme)
    }

    /// Rich hover/inspect for a script-level `let`, same answer the
    /// step debugger's `resolve` gives. The entry frame stays live while
    /// the game loop runs and survives `finished`, so a run's bindings
    /// inspect mid-game *and* post-mortem.
    pub fn resolve_for_host(&mut self, name: &str) -> Option<(String, Vec<crate::LivePrim>)> {
        crate::resolve_for_host(&mut self.vm, name)
    }

    /// Call a 0-arg script fn returning `str`, a page's own accessor
    /// (transcript, checkpoint dump, score readout) queried between frames
    /// or after `finished`. `None` if the fn is absent or it faults.
    /// The call is host-injected bytecode, runs under
    /// [`crate::INSPECT_OP_BUDGET`] and unwinds its frame on fault, so
    /// a hostile accessor can't wedge the frame loop.
    pub fn call_str(&mut self, name: &str) -> Option<String> {
        crate::with_probe_budget(&mut self.vm, |vm| vm.call::<String>(name, ()).ok())
    }

    /// A number per dotted `path` (`w.py`, `enemies.0.x`) read out of the
    /// live frames' locals, innermost frame first — `None` where nothing
    /// by that name is live or it isn't numeric. One VM walk for all paths.
    ///
    /// Path extensions for search and bots: a `*` segment fans out over
    /// an array's elements, `name=lit` filters array elements by a
    /// numeric field (`w.units.side=Red.*.hp`), and an `agg:` prefix,
    /// `sum:`/`min:`/`max:`/`count:`, folds what the path reached
    /// (`count:w.units.side=Red.*` is the enemy headcount). Without a
    /// prefix the first value wins, as before.
    pub fn sample(&mut self, paths: &[String]) -> Vec<Option<f64>> {
        paths
            .iter()
            .map(|path| {
                let (agg, p) = match path.split_once(':') {
                    Some((a @ ("sum" | "min" | "max" | "count"), p)) => (a, p),
                    _ => ("", path.as_str()),
                };
                let mut segs = p.split('.');
                let head = segs.next()?;
                let rest: Vec<&str> = segs.collect();
                let mut out: Vec<Option<f64>> = Vec::new();
                let v = self.vm.local_inspect(head)?;
                sample_walk(&v, &rest, &mut out);
                let nums = out.iter().flatten().copied();
                Some(match agg {
                    // `count:w.got` where got is [str]/a dict counts
                    // ELEMENTS, walking it as a value yields one
                    // non-numeric leaf and would report 1 forever.
                    "count" => match Self::inspect_at(&v, &rest) {
                        Some(lina::vm::Inspect::Array(xs)) => xs.len() as f64,
                        Some(lina::vm::Inspect::Ints(xs)) => xs.len() as f64,
                        Some(lina::vm::Inspect::Floats(xs)) => xs.len() as f64,
                        Some(lina::vm::Inspect::Dict(fs)) => fs.len() as f64,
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

    /// The `Inspect` at a dotted path (`w.units`, `w.objs`); no
    /// `agg:`/`name=lit`/`*` syntax, this is the structural read
    /// [`observe`](Self::observe) needs, not a number extractor.
    fn inspect_at(v: &lina::vm::Inspect, segs: &[&str]) -> Option<lina::vm::Inspect> {
        let mut cur = v.clone();
        for seg in segs {
            cur = inspect_field(&cur, seg)?;
        }
        Some(cur)
    }

    /// The hand zone of one deck queue: first `play_hand` card ids.
    fn hand_of(v: &lina::vm::Inspect, play_hand: usize) -> Option<Vec<i64>> {
        use lina::vm::Inspect;
        if let Inspect::Ints(xs) = v {
            return Some(xs.iter().take(play_hand).copied().collect());
        }
        if let Inspect::Floats(xs) = v {
            return Some(xs.iter().take(play_hand).map(|x| *x as i64).collect());
        }
        let xs = match v {
            Inspect::Array(xs) => xs,
            Inspect::Dict(fs) => {
                let mut keyed: Vec<(i64, i64)> = fs
                    .iter()
                    .filter_map(|(k, e)| Some((k.parse::<i64>().ok()?, inspect_number(e)? as i64)))
                    .collect();
                keyed.sort_by_key(|(k, _)| *k);
                return Some(keyed.into_iter().map(|(_, c)| c).take(play_hand).collect());
            }
            _ => return None,
        };
        Some(
            xs.iter()
                .take(play_hand)
                .filter_map(|e| inspect_number(e).map(|c| c as i64))
                .collect(),
        )
    }

    /// Queue a `game::bot_take` play for `side` (`[h, x, y]`, the
    /// program consumes it at its next poll).
    pub fn queue_bot(&mut self, side: i64, play: [f64; 3]) {
        self.vm
            .fixture::<GameIo>()
            .bot_moves
            .borrow_mut()
            .entry(side)
            .or_default()
            .push_back(play);
    }

    /// Mark `side` host-driven: `bot_take` then answers queued moves
    /// or `[-1]` idle instead of `[-2]` "run your own AI".
    pub fn set_bot_puppet(&mut self, side: i64, on: bool) {
        let io = self.vm.fixture::<GameIo>();
        if on {
            io.bot_puppet.borrow_mut().insert(side);
        } else {
            io.bot_puppet.borrow_mut().remove(&side);
        }
    }

    /// `side`'s `bot_take` queue is drained, a self-play driver
    /// refills on this.
    pub fn bot_idle(&self, side: i64) -> bool {
        self.vm
            .fixture::<GameIo>()
            .bot_moves
            .borrow()
            .get(&side)
            .is_none_or(|q| q.is_empty())
    }

    /// Record card plays since the last call, the "what did they just
    /// play" feed belief features read. Each `deck_watch` path is a
    /// deck container whose element index is the side; a card leaving
    /// that side's first `play_hand` queue slots is a play, emitted in
    /// hand-position order. This is the first-class play event: units
    /// produced by other units never touch the deck, a multi-troop
    /// card logs exactly once (one card leaves the hand), and two real
    /// plays in one frame both register, only intra-frame order is
    /// ambiguous, a 1/60s granularity limit rather than a collapse.
    /// First call per side only baselines the hand.
    pub fn observe(&mut self) {
        if self.deck_watch.is_empty() || self.play_hand == 0 {
            return;
        }
        let mut heads: BTreeMap<String, Vec<Vec<String>>> = BTreeMap::new();
        for p in &self.deck_watch {
            let mut segs = p.split('.');
            if let Some(h) = segs.next() {
                heads
                    .entry(h.to_string())
                    .or_default()
                    .push(segs.map(str::to_string).collect());
            }
        }
        for (head, tails) in heads {
            let Some(v) = self.vm.local_inspect(&head) else {
                continue;
            };
            for tail in &tails {
                let segs: Vec<&str> = tail.iter().map(String::as_str).collect();
                let Some(node) = Self::inspect_at(&v, &segs) else {
                    continue;
                };
                use lina::vm::Inspect;
                let sides: Vec<(i64, &Inspect)> = match &node {
                    Inspect::Array(xs) => {
                        xs.iter().enumerate().map(|(i, e)| (i as i64, e)).collect()
                    }
                    Inspect::Dict(fs) => fs
                        .iter()
                        .filter_map(|(k, e)| Some((k.parse::<i64>().ok()?, e)))
                        .collect(),
                    _ => Vec::new(),
                };
                for (side, queue) in sides {
                    let Some(hand) = Self::hand_of(queue, self.play_hand) else {
                        continue;
                    };
                    let Some(prev) = self.hands.get(&side) else {
                        self.hands.insert(side, hand);
                        continue;
                    };
                    // Multiset diff preserving hand-slot order: cards
                    // still in hand consume a match, the rest played.
                    let mut held = hand.clone();
                    for &card in prev.iter() {
                        if let Some(i) = held.iter().position(|&h| h == card) {
                            held.swap_remove(i);
                        } else {
                            self.plays.push((side as f64, card as f64));
                        }
                    }
                    self.hands.insert(side, hand);
                }
            }
        }
    }

    /// Every live call frame as `(chunk, ip, register count)`, entry frame
    /// first. Two programs whose sites differ at the same point of a run
    /// don't share a code layout, so one's snapshot can't resume in the other.
    pub fn frame_sites(&mut self) -> Vec<(u32, usize, usize)> {
        self.vm
            .frames()
            .into_iter()
            .map(|f| (f.chunk.into(), f.ip, f.registers.len()))
            .collect()
    }

    /// Clone the session's full state out of the GC arena, registers, call
    /// frames, the decoder's `ip`, every reachable heap object, and the
    /// `GameIo` bits that persist across frames (`input`, the undrained
    /// `events` queue, `cpm`, `quit`). Meaningful only at a frame boundary,
    /// between [`feed_and_frame`](Self::feed_and_frame) calls. Fails if a
    /// live value can't leave the heap (a `DataFrame` mid-game, say), the
    /// host's fallback is replaying inputs from frame 0.
    pub fn snapshot(&mut self) -> Result<GameSnap, String> {
        let vm = self.vm.snapshot().map_err(|e| e.to_string())?;
        let io = self.vm.fixture::<GameIo>();
        let input = io.input.borrow().clone();
        let events = io.events.borrow().clone();
        let bot_moves = io.bot_moves.borrow().clone();
        let bot_puppet = io.bot_puppet.borrow().clone();
        Ok(GameSnap {
            vm,
            input,
            events,
            rng: self.rng_state(),
            cpm: io.cpm.get(),
            fps: io.fps.get(),
            quit: io.quit.get(),
            steps: self.steps,
            finished: self.finished,
            plays: self.plays.clone(),
            hands: self.hands.clone(),
            bot_moves,
            bot_puppet,
            chan: crate::chan::snap(&self.vm)?,
            #[cfg(feature = "squish")]
            squish: crate::squish::snap(&self.vm),
        })
    }

    /// Write a snapshot back into this session, the tape panel's backward
    /// scrub lands on the ring's nearest checkpoint instead of replaying
    /// the prefix. Per-frame scratch (`prims`/`out`) comes back empty: the
    /// host's next [`feed`](Self::feed) supplies input for the frame that
    /// resumes the run. Must be a snapshot *of this session*, its `BodyId`s
    /// index this program's chunks.
    pub fn restore(&mut self, snap: &GameSnap) -> Result<(), String> {
        self.vm.restore(&snap.vm).map_err(|e| e.to_string())?;
        let io = self.vm.fixture::<GameIo>();
        *io.input.borrow_mut() = snap.input.clone();
        *io.events.borrow_mut() = snap.events.clone();
        io.scene.borrow_mut().clear();
        io.out.borrow_mut().clear();
        io.tf_stack.borrow_mut().clear();
        io.cpm.set(snap.cpm);
        io.fps.set(snap.fps);
        io.quit.set(snap.quit);
        io.yielded.set(false);
        if let Some(r) = snap.rng {
            self.set_rng_seed(r);
        }
        self.plays = snap.plays.clone();
        self.hands = snap.hands.clone();
        *io.bot_moves.borrow_mut() = snap.bot_moves.clone();
        *io.bot_puppet.borrow_mut() = snap.bot_puppet.clone();
        crate::chan::unsnap(&self.vm, &snap.chan)?;
        #[cfg(feature = "squish")]
        if let Some(bytes) = &snap.squish {
            crate::squish::unsnap(&self.vm, bytes)?;
        }
        self.steps = snap.steps;
        self.finished = snap.finished;
        Ok(())
    }
}

impl Game {
    /// Resume `snap` — taken on `old`'s program — in this session's *edited*
    /// program, matching state by name ([`lina::vm::Vm::rebind`]) instead of
    /// by instruction and register position. Runs this session to its first
    /// yield for the new layout, then carries every named local and heap
    /// value across; fields and locals the edit added keep their first-frame
    /// values. On error the session is left at that first frame and the
    /// caller should replay instead.
    pub fn rebind(&mut self, old: &mut Game, snap: &GameSnap) -> Result<Rebind, String> {
        self.feed_and_frame(snap.input.clone(), vec![])?;
        if self.finished {
            return Err("the edited program ends before its first frame".into());
        }
        let report = self.vm.rebind(&mut old.vm, &snap.vm)?;
        let io = self.vm.fixture::<GameIo>();
        *io.input.borrow_mut() = snap.input.clone();
        *io.events.borrow_mut() = snap.events.clone();
        io.scene.borrow_mut().clear();
        io.out.borrow_mut().clear();
        io.tf_stack.borrow_mut().clear();
        io.cpm.set(snap.cpm);
        io.fps.set(snap.fps);
        io.quit.set(snap.quit);
        io.yielded.set(false);
        if let Some(r) = snap.rng {
            self.set_rng_seed(r);
        }
        self.plays = snap.plays.clone();
        self.hands = snap.hands.clone();
        *io.bot_moves.borrow_mut() = snap.bot_moves.clone();
        *io.bot_puppet.borrow_mut() = snap.bot_puppet.clone();
        crate::chan::unsnap(&self.vm, &snap.chan)?;
        #[cfg(feature = "squish")]
        if let Some(bytes) = &snap.squish {
            crate::squish::unsnap(&self.vm, bytes)?;
        }
        self.steps = snap.steps;
        self.finished = snap.finished;
        Ok(report)
    }
}

impl GameSnap {
    /// Hash of the program state (registers + heap), equal states from
    /// different input paths collapse to one search node.
    pub fn sig(&self) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        format!("{:?}{:?}{:?}", self.vm.regs, self.vm.nodes, self.vm.frames).hash(&mut h);
        self.finished.hash(&mut h);
        self.rng.hash(&mut h);
        h.finish()
    }

    /// Every number in the program state (registers, then heap slots in
    /// discovery order, bools as 0/1) as one flat vector: the raw
    /// material for Go-Explore's downscaled cards.
    pub fn features(&self) -> Vec<f64> {
        let mut out = Vec::new();
        let mut push = |v: &SnapVal| match v {
            SnapVal::Bool(b) => out.push(*b as u8 as f64),
            SnapVal::Int(i) => out.push(*i as f64),
            SnapVal::Float(f) => out.push(*f),
            _ => {}
        };
        self.vm.regs.iter().for_each(&mut push);
        for n in &self.vm.nodes {
            match n {
                SnapNode::Array(vs) => vs.iter().for_each(&mut push),
                SnapNode::IntArray(vs) => vs.iter().for_each(|i| push(&SnapVal::Int(*i))),
                SnapNode::FloatArray(vs) => vs.iter().for_each(|f| push(&SnapVal::Float(*f))),
                SnapNode::Dict(kv) => kv.iter().for_each(|(k, v)| {
                    push(k);
                    push(v)
                }),
                SnapNode::Instance { fields, .. } => fields.iter().for_each(&mut push),
                SnapNode::Closure { captures, .. } => captures.iter().for_each(&mut push),
                // a data frame or query expr holds no search features
                #[allow(unreachable_patterns)]
                _ => {}
            }
        }
        out
    }
}

/// A paused [`Game`]'s complete state as plain data, `lina::vm::Snapshot`
/// for the heap and thread, plus the `GameIo` fixture fields that survive a
/// frame boundary. Snapshots are per-session: taken on one `Game`, restored
/// only into it (the wasm bridge keys them per slot).
pub struct GameSnap {
    vm: lina::vm::Snapshot,
    input: Input,
    events: VecDeque<Ev>,
    /// The `random` stream's position, sibling branches must draw the same values.
    rng: Option<u64>,
    /// `music::setcpm`'s tempo, persists across frames, so it rides the snap.
    cpm: f64,
    /// `game::set_fps`'s declared cadence, same story: it persists
    /// across frames and a restore should put back what was set then.
    fps: f64,
    quit: bool,
    steps: u64,
    finished: bool,
    /// The play log and its hand-diff state, restored with the snap
    /// so a search branch's `observe` feed matches its state.
    plays: Vec<(f64, f64)>,
    hands: BTreeMap<i64, Vec<i64>>,
    /// The `bot_take` feed, queued moves and puppet flags a sim
    /// consumes in its own timeline, restored with it.
    bot_moves: BTreeMap<i64, VecDeque<[f64; 3]>>,
    bot_puppet: BTreeSet<i64>,
    /// Every open channel's doc + watermarks, chan state lives in the
    /// `ChanIo` fixture, outside `vm.snapshot()`; without it a restore
    /// rewinds the heap but leaves delivered messages in place.
    chan: crate::chan::ChanSnap,
    /// `use squish`'s physics world, bincode-serialized, soft bodies
    /// ride the same checkpoint as the rest of the session.
    #[cfg(feature = "squish")]
    squish: Option<Vec<u8>>,
}

#[cfg(test)]
mod budget_tests {
    use super::*;

    #[test]
    fn a_game_that_grows_memory_without_end_stops_with_a_clear_error() {
        let src = "use game;
let s = \"xxxxxxxx\";
while !game::quitting() { s = s + s; game::yield_frame(); }
";
        let mut g = Game::compile(src).unwrap();
        g.vm.set_mem_budget(16 << 20);
        let mut err = None;
        for _ in 0..40 {
            if let Err(e) = g.feed_and_frame(Input::default(), vec![]) {
                err = Some(e);
                break;
            }
        }
        let err = err.expect("the budget stops the doubling");
        assert!(err.contains("MB"), "{err}");
    }

    #[test]
    fn fire_reads_the_pattern_in_place() {
        let src = "use game;
use music;
let p = music::pat(\"a b c\");
let hs = p.fire(0.0, 2.0);
print(hs.len());
print(hs[0].tok);
print(hs[5].t);
game::quit();
";
        let mut g = Game::compile(src).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let lines: Vec<String> = g.take_lines().into_iter().map(|l| l.text).collect();
        assert_eq!(lines, ["6", "\"b\"", "2.0"], "{lines:?}");
    }

    /// A restore after frames left must not write those op ids again
    /// with other content: a copy that saw them either keeps the old ops
    /// under those ids (silently diverged) or, when one change spans old
    /// and new counters, refuses it ("every op id should be unique").
    #[test]
    fn chan_writes_after_a_restore_merge_with_what_already_left() {
        let src = "use game;
use chan;
let c = chan::open(\"p\");
let n = 0;
while !game::quitting() { n = n + 1; c.set(\"n\", n * 10 + game::input().held.len()); game::yield_frame(); }
";
        let mut g = Game::compile(src).unwrap();
        let mut wire = Vec::new();
        // Each run sees other input, so a rewound frame writes other ops.
        let step = |g: &mut Game, k: usize, x: usize, wire: &mut Vec<Vec<u8>>| {
            for _ in 0..k {
                let input = Input {
                    held: vec![Key::A; x],
                    ..Input::default()
                };
                g.feed_and_frame(input, vec![]).unwrap();
                wire.extend(g.chan_take().unwrap().into_iter().map(|(_, f)| f));
            }
        };
        step(&mut g, 2, 1, &mut wire);
        let snap = g.snapshot().unwrap();
        step(&mut g, 3, 2, &mut wire);
        let first = wire.len();
        g.restore(&snap).unwrap();
        step(&mut g, 5, 3, &mut wire);
        // Twice from the same snap: the second rewind can't reuse the
        // first one's ids either.
        g.restore(&snap).unwrap();
        step(&mut g, 7, 4, &mut wire);
        let n = |g: &Game| {
            crate::chan::chan_snapshot(&g.vm, "p").map(|b| {
                let d = loro::LoroDoc::new();
                d.import(&b).unwrap();
                d.get_map("root").get_deep_value()
            })
        };
        // Frame by frame, as the wire delivers them: same doc as g's.
        let mut h = Game::compile(src).unwrap();
        for f in wire.clone() {
            h.chan_feed("p", vec![f]).unwrap();
        }
        let mut h = Game::compile(src).unwrap();
        for f in wire.clone() {
            h.chan_feed("p", vec![f]).unwrap();
        }
        assert_eq!(n(&h), n(&g));
        // A copy that saw only the first branch, then a compaction's
        // whole-doc frame.
        let mut k = Game::compile(src).unwrap();
        k.chan_feed("p", wire[..first].to_vec()).unwrap();
        k.chan_feed("p", vec![crate::chan::chan_snapshot(&g.vm, "p").unwrap()]).unwrap();
    }

    #[test]
    fn qr_draws_from_the_cache() {
        let a = qr_runs("https://nina.family").unwrap();
        let b = qr_runs("https://nina.family").unwrap();
        assert!(std::rc::Rc::ptr_eq(&a, &b));
        assert!(!a.runs.is_empty());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `take_out` minus the `HapDue` glow events, these tests assert on
    /// sounds and effects, not on which token is lit.
    fn fx_out(g: &mut Game) -> Vec<GameOut> {
        g.take_out()
            .into_iter()
            .filter(|o| !matches!(o, GameOut::HapDue { .. }))
            .collect()
    }

    const SRC: &str = r##"
use game;

let n = 0;
let mx = 0.0px;
while !game::quitting() {
    let inp = game::input();
    mx = inp.mouse_x;
    for ev in game::events() {
        match ev {
            Ev::KeyDown { key } => { n += 1; },
            _ => {}
        }
    }
    game::rect(mx, 10.0px, 20.0px, 30.0px, "#ff0000", "", 0.0px);
    game::text(0.0px, 0.0px, f"hits {n}", 12.0px, "#000000");
    game::yield_frame();
}
"##;

    #[test]
    fn frames_run_until_yield_and_persist_state() {
        let mut g = Game::compile(SRC).unwrap();
        let input = |x| Input {
            mouse_x: x,
            ..Input::default()
        };
        let prims = g
            .feed_and_frame(
                input(5.0),
                vec![Ev::KeyDown {
                    key: Key::A,
                    player: 0,
                }],
            )
            .unwrap();
        assert!(
            matches!(&prims[0], DrawPrim::Rect { x, .. } if *x == 5.0),
            "{prims:?}"
        );
        assert!(
            matches!(&prims[1], DrawPrim::Text { text, .. } if text == "hits 1"),
            "{prims:?}"
        );

        // second frame: input changes, events drained (n stays 1 → 2 only
        // on a fresh KeyDown), world regs persist between frames.
        let prims = g
            .feed_and_frame(
                input(7.5),
                vec![
                    Ev::KeyDown {
                        key: Key::B,
                        player: 0,
                    },
                    Ev::KeyUp {
                        key: Key::B,
                        player: 0,
                    },
                ],
            )
            .unwrap();
        assert!(matches!(&prims[0], DrawPrim::Rect { x, .. } if *x == 7.5));
        assert!(matches!(&prims[1], DrawPrim::Text { text, .. } if text == "hits 2"));
        assert!(!g.finished);
    }

    /// `push_tf`/`pop_tf` bracket a run of prims: `pop` patches the
    /// head's covered count, extra pops are no-ops, and a bracket left
    /// open covers the rest of the frame — then the stack resets for
    /// the next frame.
    /// The scene merge, step 1: `SceneBuf` lowers brackets to heads whose
    /// `n` counts the prims up to the close (or the frame's end), crossed
    /// brackets included, and keeps its storage across frames.
    // r[verify page.scene.buffer]
    #[test]
    fn scene_buf_lowers_brackets_and_keeps_its_storage() {
        let r = |x: f64| DrawPrim::Rect { x, y: 0.0, w: 1.0, h: 1.0, fill: None, stroke: None, hatch: None };
        let mut b = SceneBuf::default();
        let t = b.open(Open::Tf([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]));
        b.push(r(1.0));
        let l = b.open(Open::Layer(0.5));
        b.push(r(2.0));
        b.close(t); // crossed: the tf closes inside the layer
        b.push(r(3.0));
        b.close(l);
        b.open(Open::Tf([1.0, 0.0, 0.0, 1.0, 5.0, 5.0])); // never closed
        b.push(r(4.0));
        let cap = b.nodes.capacity();
        let out = b.drain();
        let ns: Vec<(&str, usize)> = out
            .iter()
            .map(|p| match p {
                DrawPrim::Tf { n, .. } => ("tf", *n),
                DrawPrim::Layer { n, .. } => ("layer", *n),
                _ => ("rect", 0),
            })
            .collect();
        assert_eq!(ns, vec![("tf", 3), ("rect", 0), ("layer", 2), ("rect", 0), ("rect", 0), ("tf", 1), ("rect", 0)]);
        assert!(b.nodes.is_empty());
        assert_eq!(b.nodes.capacity(), cap, "the drain keeps the buffer's storage");
    }

    #[test]
    // r[verify game.scene.tf.bracket]
    fn push_tf_brackets_patch_and_close() {
        let src = r##"
use game;
while !game::quitting() {
    game::push_tf(10.0px, 20.0px, 0.0, 2.0);
    game::rect(0.0px, 0.0px, 4.0px, 4.0px, "#f00", "", 0.0px);
    game::push_tf(1.0px, 0.0px, 0.5, 1.0);
    game::rect(0.0px, 0.0px, 2.0px, 2.0px, "#0f0", "", 0.0px);
    game::pop_tf();
    game::pop_tf();
    game::pop_tf();
    game::rect(0.0px, 0.0px, 1.0px, 1.0px, "#00f", "", 0.0px);
    game::push_tf(5.0px, 5.0px, 0.0, 1.0);
    game::rect(0.0px, 0.0px, 1.0px, 1.0px, "#123", "", 0.0px);
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        // two pops close inner then outer, the third is a no-op; the
        // last bracket stays open and the frame drain patches it over
        // the tail. [Tf n=3, R, Tf n=1, R, R, Tf n=1, R]
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert_eq!(prims.len(), 7, "{prims:?}");
        match &prims[0] {
            DrawPrim::Tf { m, n } => {
                assert_eq!(*n, 3, "{prims:?}");
                assert_eq!(m[4], 10.0);
                assert_eq!(m[5], 20.0);
                assert!((m[0] - 2.0).abs() < 1e-9, "zoom in the linear half: {m:?}");
            }
            p => panic!("expected Tf head, got {p:?}"),
        }
        match &prims[2] {
            DrawPrim::Tf { n, .. } => assert_eq!(*n, 1, "{prims:?}"),
            p => panic!("expected nested Tf head, got {p:?}"),
        }
        match &prims[5] {
            DrawPrim::Tf { n, .. } => assert_eq!(*n, 1, "unclosed covers the frame tail: {prims:?}"),
            p => panic!("expected trailing Tf head, got {p:?}"),
        }
        // frame 2: the leaked bracket must not bleed — same shape again
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert_eq!(prims.len(), 7, "{prims:?}");
        assert!(matches!(&prims[0], DrawPrim::Tf { n, .. } if *n == 3), "{prims:?}");
    }

    /// `game::qr` lays dark modules as rects inside the box, quiet zone
    /// included; a payload too big to encode draws nothing rather than
    /// faulting the frame.
    #[test]
    fn qr_emits_rects_inside_box() {
        let src = r##"
use game;
while !game::quitting() {
    game::qr("https://nina.family/#/jack", 10.0px, 20.0px, 200.0px, "#1a1a2e");
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(!prims.is_empty());
        for p in &prims {
            let DrawPrim::Rect {
                x, y, w, h, fill, ..
            } = p
            else {
                panic!("qr emitted a non-rect: {p:?}")
            };
            assert!(
                *x >= 10.0 && *y >= 20.0 && *x + *w <= 210.01 && *y + *h <= 220.01,
                "{p:?}"
            );
            assert_eq!(*fill, Some([0x1a, 0x1a, 0x2e, 255]));
        }
        // run-merged rows → far fewer rects than dark modules, but more
        // than a trivial stripe
        assert!(prims.len() > 40 && prims.len() < 400, "{}", prims.len());
    }

    #[test]
    fn qr_oversize_payload_draws_nothing() {
        let src = r##"
use game;
let huge = "";
while huge.len() < 4000 { huge += "x"; }
while !game::quitting() {
    game::qr(huge, 0.0px, 0.0px, 100.0px, "#000000");
    game::rect(0.0px, 0.0px, 1.0px, 1.0px, "#ff0000", "", 0.0px);
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert_eq!(prims.len(), 1, "{prims:?}"); // just the sentinel rect
    }

    /// `game::cam`/`cam_reset` emit frame-scoped camera prims; the host
    /// centres `x,y` at `zoom` for every prim after, `zoom <= 0` resets.
    #[test]
    fn cam_emits_mid_frame_switch() {
        let src = r##"
use game;
while !game::quitting() {
    game::cam(120.0px, 300.0px, 2.0);
    game::rect(0.0px, 0.0px, 10.0px, 10.0px, "#000", "", 0.0px);
    game::cam_reset();
    game::rect(0.0px, 0.0px, 5.0px, 5.0px, "#fff", "", 0.0px);
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(
            matches!(prims[0], DrawPrim::Cam { x, y, zoom }
                if x == 120.0 && y == 300.0 && zoom == 2.0),
            "{prims:?}"
        );
        assert!(matches!(prims[1], DrawPrim::Rect { .. }));
        assert!(matches!(prims[2], DrawPrim::Cam { zoom, .. } if zoom == 0.0));
        assert!(matches!(prims[3], DrawPrim::Rect { .. }));
    }

    /// A running game answers `resolve_for_host`, and a finished one
    /// still does: the entry frame is kept, so a script's top-level
    /// `let`s inspect post-mortem.
    #[test]
    fn resolve_for_host_reads_live_and_dead_lets() {
        let mut g = Game::compile(SRC).unwrap();
        g.feed_and_frame(
            Input::default(),
            vec![Ev::KeyDown {
                key: Key::A,
                player: 0,
            }],
        )
        .unwrap();
        // mid-loop: n already counted the key event
        assert_eq!(g.resolve_for_host("n").unwrap().0, "1");
        let mut done = Game::compile("let x = 41 + 1;").unwrap();
        done.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(done.finished);
        assert_eq!(done.resolve_for_host("x").unwrap().0, "42");
        assert!(done.resolve_for_host("nope").is_none());
    }

    /// Scene text metrics are host input: an exact measured entry wins
    /// over the first-frame/headless estimate, and the input JSON codec
    /// round-trips it for tape replay.
    #[test]
    fn text_width_uses_measured_input_and_roundtrips() {
        let src = r##"
use game;
while !game::quitting() {
    let w = game::text_width("mmmm", 10.0px, "Inter", 400, 100.0);
    game::rect(0.0px, 0.0px, w, 10.0px, "#fff", "", 0.0px);
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap_or_else(|e| panic!("compile: {e}"));
        let mut input = Input::default();
        input.host.text_metrics.push(TextMetric {
            text: "mmmm".into(),
            size: 10.0,
            family: "Inter".into(),
            weight: 400,
            stretch: 100.0,
            width: 31.25,
        });
        let prims = g.feed_and_frame(input.clone(), vec![]).unwrap();
        assert!(matches!(prims[0], DrawPrim::Rect { w, .. } if (w - 31.25).abs() < 0.001), "{prims:?}");
        let wire = input_to_json(&input, &[]);
        let (back, _) = input_from_json(&wire);
        assert_eq!(back.host.text_metrics, input.host.text_metrics);
    }

    /// Materia's core kit compiles against the measurement native and its
    /// catalog-backed family metadata; this catches kit syntax/type drift
    /// without needing a browser.
    #[test]
    fn materia_core_kit_compiles_with_text_metrics() {
        let src = crate::splice_includes(include_str!("../../web/games/materia/core-kit.lina"), |inc| {
            (inc == "img").then(|| include_str!("../../web/games/img.lina").to_string())
        }).unwrap();
        Game::compile(&src).unwrap_or_else(|e| panic!("materia core compile: {e}"));
    }

    /// `pads` flows through `input()`, a game reads stick axes and
    /// pressed-button names off `pads[i]`.
    #[test]
    fn gamepad_input_flows() {
        let mut g = Game::compile(
            r##"
use game;
while !game::quitting() {
    let i = game::input();
    if i.pads.len() > 0 && i.pads[0].buttons.contains("a") {
        game::burst(i.pads[0].ly.to("snorm") * 100.0px, 0.0px, 1.0, 1.0px/s, 1.0px, 1.0s, 0.0px/s^2, ["#fff"]);
    }
    game::yield_frame();
}
"##,
        )
        .unwrap();
        g.feed_and_frame(
            Input {
                pads: vec![Pad {
                    ly: 0.5,
                    buttons: vec!["a".into()],
                    ..Pad::default()
                }],
                ..Input::default()
            },
            vec![],
        )
        .unwrap();
        assert!(
            matches!(&g.take_out()[..], [GameOut::Burst(b)] if b.x == 50.0),
            "pad state didn't reach the game"
        );
    }

    /// `touches` flows through `input()`, each contact is `{id, x, y}`
    /// in field coords, so a game can tell two fingers apart.
    #[test]
    fn touch_input_flows() {
        let mut g = Game::compile(
            r##"
use game;
while !game::quitting() {
    let i = game::input();
    if i.touches.len() >= 2 {
        game::burst(i.touches[1].y.to("spx") * 1.0px, 0.0px, 1.0, 1.0px/s, 1.0px, 1.0s, 0.0px/s^2, ["#fff"]);
    }
    game::yield_frame();
}
"##,
        )
        .unwrap();
        let (input, evs) = input_from_json(&serde_json::json!({
            "touches": [{"id": 2, "x": 10.0, "y": 60.0}, {"id": 7, "x": 800.0, "y": 420.0}],
        }));
        assert!(evs.is_empty());
        g.feed_and_frame(input, evs).unwrap();
        assert!(
            matches!(&g.take_out()[..], [GameOut::Burst(b)] if b.x == 420.0),
            "touch list didn't reach the game"
        );
    }

    /// Snapshot mid-loop, run on, restore: the world rewinds to the snap,
    /// later frames re-derive identically, and even aliased state (one
    /// instance in two regs) survives the round trip.
    #[test]
    fn snapshot_restore_rewinds_the_world() {
        let mut g = Game::compile(
            r##"
use game;
struct W { hits: int }
let n = 0;
let shared = W { hits = 0 };
let alias = shared;
while !game::quitting() {
    for ev in game::events() {
        match ev {
            Ev::KeyDown { key } => { n += 1; shared.hits += 1; },
            _ => {}
        }
    }
    game::text(0.0px, 0.0px, f"{n} {alias.hits}", 12.0px, "#000000");
    game::yield_frame();
}
"##,
        )
        .unwrap();
        let tap = |g: &mut Game| {
            g.feed_and_frame(
                Input::default(),
                vec![Ev::KeyDown {
                    key: Key::X,
                    player: 0,
                }],
            )
            .unwrap()
        };
        tap(&mut g);
        tap(&mut g);
        let snap = g.snapshot().unwrap();
        // run ahead so the restore has something to rewind
        tap(&mut g);
        let ahead = tap(&mut g);
        assert!(
            matches!(&ahead[0], DrawPrim::Text { text, .. } if text == "4 4"),
            "{ahead:?}"
        );
        g.restore(&snap).unwrap();
        // the rewound frame replays exactly what it drew the first time
        let again = tap(&mut g);
        assert!(
            matches!(&again[0], DrawPrim::Text { text, .. } if text == "3 3"),
            "{again:?}"
        );
        // and the alias still points at the same dict, `hits` moved too
        let more = tap(&mut g);
        assert!(
            matches!(&more[0], DrawPrim::Text { text, .. } if text == "4 4"),
            "{more:?}"
        );
    }

    #[test]
    fn quit_ends_the_program() {
        let mut g = Game::compile(SRC).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        g.request_quit();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(g.finished);
    }

    #[test]
    fn missing_yield_errors_instead_of_hanging() {
        let mut g = Game::compile("while true { let a = 1; }").unwrap();
        let e = g.frame().unwrap_err();
        assert!(e.contains("yield_frame"), "{e}");
        assert!(g.finished);
    }

    #[test]
    fn link_emits_a_host_fx_with_optional_ctx() {
        let src = r##"
while !game::quitting() {
    game::link_ctx("mel-1", "{\"score\":3}");
    game::link("mel-2");
    game::back();
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let out = fx_out(&mut g);
        assert!(
            matches!(&out[0], GameOut::Link { page, ctx } if page == "mel-1" && ctx.as_deref() == Some("{\"score\":3}")),
            "{out:?}"
        );
        assert!(
            matches!(&out[1], GameOut::Link { page, ctx: None } if page == "mel-2"),
            "{out:?}"
        );
        assert!(matches!(&out[2], GameOut::Back), "{out:?}");
    }

    #[test]
    fn host_commands_emit_and_queries_read_the_snapshot() {
        let src = r##"
while !game::quitting() {
    host::say("welcome");
    host::press("g");
    host::go("keys");
    host::focus(2);
    host::spot(2);
    host::spot(3, ".kindsel");
    host::insert("x = 1");
    host::choices(["basics", "games", "deep end"]);
    let label = f"{host::page()}/{host::mode()}:{host::cards()}";
    host::say(label);
    if host::game_on() { host::say("running"); }
    host::focused();
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        let input = Input {
            host: HostState {
                page: "tour".into(),
                mode: "edit".into(),
                cards: 3,
                focused: 1,
                game_on: false,
                ..HostState::default()
            },
            ..Input::default()
        };
        g.feed_and_frame(input, vec![]).unwrap();
        let out = fx_out(&mut g);
        assert!(
            matches!(&out[0], GameOut::Say { text } if text == "welcome"),
            "{out:?}"
        );
        assert!(
            matches!(&out[1], GameOut::Press { key } if key == "g"),
            "{out:?}"
        );
        assert!(
            matches!(&out[2], GameOut::Go { page } if page == "keys"),
            "{out:?}"
        );
        assert!(matches!(&out[3], GameOut::Focus { index: 2 }), "{out:?}");
        assert!(matches!(&out[4], GameOut::Spot { card: 2, .. }), "{out:?}");
        assert!(
            matches!(&out[5], GameOut::Spot { card: 3, sel } if sel.as_deref() == Some(".kindsel")),
            "{out:?}"
        );
        assert!(
            matches!(&out[6], GameOut::Insert { text } if text == "x = 1"),
            "{out:?}"
        );
        assert!(
            matches!(&out[7], GameOut::Choices { labels } if labels == &["basics", "games", "deep end"]),
            "{out:?}"
        );
        assert!(
            matches!(&out[8], GameOut::Say { text } if text == "tour/edit:3"),
            "{out:?}"
        );
        // no game running, the conditional say stays unemitted
        assert_eq!(out.len(), 9, "{out:?}");
        // and a running game flips the query
        let input = Input {
            host: HostState {
                game_on: true,
                ..HostState::default()
            },
            ..Input::default()
        };
        g.feed_and_frame(input, vec![]).unwrap();
        let out = fx_out(&mut g);
        assert!(out
            .iter()
            .any(|o| matches!(o, GameOut::Say { text } if text == "running")));
    }

    // r[verify game.io]
    /// `io::*` asks emit their request fx while unanswered and answer
    /// from `input.host.ios` once the host posts a reply — the
    /// declare/complete loop end to end, `reap` listing deliveries and
    /// `clear` retiring a key.
    #[test]
    fn io_asks_emit_then_answer_from_ios() {
        let src = r##"
while !game::quitting() {
    let f = io::fetch("prices", "https://x/t.json");
    let w = io::wait("beat", 0.25);
    if f != null {
        host::say(f!.body);
        io::clear("prices");
    }
    for r in io::reap() { host::say(r.key); }
    if w != null { host::say(w!.kind); }
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let out = fx_out(&mut g);
        // Unanswered asks emit their fx, keyed.
        assert!(
            out.iter().any(|o| matches!(o, GameOut::IoFetch { key, url } if key == "prices" && url == "https://x/t.json")),
            "{out:?}"
        );
        assert!(
            out.iter().any(|o| matches!(o, GameOut::IoWait { key, secs } if key == "beat" && *secs == 0.25)),
            "{out:?}"
        );

        // Delivered replies answer the asks instead of re-emitting,
        // `reap` lists them, `clear` retires the fetch key.
        let input = Input {
            host: HostState {
                ios: vec![
                    IoReply {
                        key: "prices".into(),
                        kind: "fetch".into(),
                        ok: true,
                        status: 200,
                        body: "{\"a\":1}".into(),
                        error: "".into(),
                    },
                    IoReply {
                        key: "beat".into(),
                        kind: "wait".into(),
                        ok: true,
                        status: 0,
                        body: "".into(),
                        error: "".into(),
                    },
                ],
                ..HostState::default()
            },
            ..Input::default()
        };
        g.feed_and_frame(input, vec![]).unwrap();
        let out = fx_out(&mut g);
        assert!(
            !out.iter().any(|o| matches!(o, GameOut::IoFetch { .. })),
            "{out:?}"
        );
        assert!(
            !out.iter().any(|o| matches!(o, GameOut::IoWait { .. })),
            "{out:?}"
        );
        assert!(
            out.iter().any(|o| matches!(o, GameOut::Say { text } if text == "{\"a\":1}")),
            "{out:?}"
        );
        assert!(
            out.iter().any(|o| matches!(o, GameOut::Say { text } if text == "wait")),
            "{out:?}"
        );
        assert!(
            out.iter().any(|o| matches!(o, GameOut::IoClear { key: Some(k) } if k == "prices")),
            "{out:?}"
        );
    }

    /// `js::call` emits a keyed `JsCall` ask until a `"call"`-kinded
    /// reply lands on `ios`, then answers it; a reply under the right
    /// key but another kind does not satisfy the ask.
    // r[verify game.js.call]
    #[test]
    fn js_call_asks_then_answers_from_ios() {
        let src = r##"
while !game::quitting() {
    let r = js::call("nm", "midi-util", "noteName", "60");
    if r != null {
        host::say(r!.body);
        io::clear("nm");
    }
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let out = fx_out(&mut g);
        assert!(
            out.iter().any(|o| matches!(o, GameOut::JsCall { key, card, func, arg } if key == "nm" && card == "midi-util" && func == "noteName" && arg == "60")),
            "{out:?}"
        );

        // A wrong-kind reply under the key does not answer the ask.
        let input = Input {
            host: HostState {
                ios: vec![IoReply {
                    key: "nm".into(),
                    kind: "fetch".into(),
                    ok: true,
                    status: 0,
                    body: "nope".into(),
                    error: "".into(),
                }],
                ..HostState::default()
            },
            ..Input::default()
        };
        g.feed_and_frame(input, vec![]).unwrap();
        let out = fx_out(&mut g);
        assert!(
            out.iter().any(|o| matches!(o, GameOut::JsCall { .. })),
            "{out:?}"
        );

        // The "call" reply answers it; io::clear retires the key.
        let input = Input {
            host: HostState {
                ios: vec![IoReply {
                    key: "nm".into(),
                    kind: "call".into(),
                    ok: true,
                    status: 0,
                    body: "\"c4\"".into(),
                    error: "".into(),
                }],
                ..HostState::default()
            },
            ..Input::default()
        };
        g.feed_and_frame(input, vec![]).unwrap();
        let out = fx_out(&mut g);
        assert!(
            out.iter().any(|o| matches!(o, GameOut::Say { text } if text == "\"c4\"")),
            "{out:?}"
        );
        assert!(
            out.iter().any(|o| matches!(o, GameOut::IoClear { key: Some(k) } if k == "nm")),
            "{out:?}"
        );
    }

    /// `Ev::JsNote` survives the wire both ways: `evs_from_json` reads
    /// the `js_note` kind a `js` card's `ctx.emit` queues, `ev_to_json`
    /// writes the same shape back out.
    // r[verify game.js.note]
    #[test]
    fn js_note_round_trips() {
        let j = serde_json::json!({"events": [{"kind": "js_note", "card": "gestures", "name": "circle", "text": "{\"r\":30}", "player": 1}]});
        let evs = evs_from_json(&j);
        assert_eq!(
            evs,
            vec![Ev::JsNote {
                card: "gestures".into(),
                name: "circle".into(),
                text: "{\"r\":30}".into(),
                player: 1,
            }]
        );
        assert_eq!(
            ev_to_json(&evs[0]),
            serde_json::json!({"kind": "js_note", "card": "gestures", "name": "circle", "text": "{\"r\":30}", "player": 1})
        );
    }

    /// `Ev::Midi` survives the tape/peer JSON wire as exact plain data.
    /// The live browser feed is binary; this shape is for replay and
    /// rollback transport, where events are already inside the host.
    // r[verify device.midi.input-event]
    #[test]
    fn midi_round_trips() {
        let j = serde_json::json!({"events": [{"kind": "midi", "port": "in:x", "bytes": [144, 60, 100], "at": 12.5, "player": 1}]});
        let evs = evs_from_json(&j);
        assert_eq!(
            evs,
            vec![Ev::Midi {
                port: "in:x".into(),
                bytes: vec![144, 60, 100],
                at: 12.5,
                player: 1,
            }]
        );
        assert_eq!(
            ev_to_json(&evs[0]),
            serde_json::json!({"kind": "midi", "port": "in:x", "bytes": [144, 60, 100], "at": 12.5, "player": 1})
        );
    }

    /// `Ev::Wheel` survives the wire both ways: `evs_from_json` reads
    /// the `wheel` kind the display's wheel handler queues,
    /// `ev_to_json` writes the same shape back out (a tape or a peer
    /// that refeeds it sees the same event).
    // r[verify game.mouse.wheel]
    #[test]
    fn wheel_round_trips() {
        let j = serde_json::json!({"events": [{"kind": "wheel", "x": 500.0, "y": 350.0, "dx": 0.0, "dy": -240.0, "player": 1}]});
        let evs = evs_from_json(&j);
        assert_eq!(
            evs,
            vec![Ev::Wheel {
                x: 500.0,
                y: 350.0,
                dx: 0.0,
                dy: -240.0,
                player: 1,
            }]
        );
        assert_eq!(
            ev_to_json(&evs[0]),
            serde_json::json!({"kind": "wheel", "x": 500.0, "y": 350.0, "dx": 0.0, "dy": -240.0, "player": 1})
        );
    }

    /// `host::portal_screen`/`portal_canvas`/`unportal` emit the placement fx the web
    /// host consumes, enums stay strings across the wire, and
    /// `view_w`/`view_h` read the viewport the host fed in.
    // r[verify eval.portal.space]
    #[test]
    fn host_portal_places_retracts_and_reports_the_view() {
        // a bare number is no screen position
        let bare = Game::compile("host::portal_screen(\"m\", 1.0, 2.0spx, 3.0spx, 4.0spx, \"readonly\");\n");
        let err = bare.err().expect("a bare x compiles");
        assert!(err.contains("spx") || err.contains("screen pixels"), "{err}");
        let src = r##"
while !game::quitting() {
    let cx = (host::view_w() - 640.0spx) / 2.0;
    host::portal_screen("tour-menu", cx, 60.0spx, 640.0spx, 320.0spx, "interactive");
    host::portal_canvas("help", 40.0spx, 2400.0spx, 500.0spx, 700.0spx, "readonly");
    host::unportal("help");
    host::say(f"vw:{host::view_w().to(1spx).to_int()}");
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        let input = Input {
            host: HostState {
                view_w: 1600.0,
                view_h: 900.0,
                ..HostState::default()
            },
            ..Input::default()
        };
        g.feed_and_frame(input, vec![]).unwrap();
        let out = fx_out(&mut g);
        assert!(
            matches!(&out[0], GameOut::Portal { name, x, y, w, h, anchor, mode }
                if name == "tour-menu" && *x == 480.0 && *y == 60.0 && *w == 640.0 && *h == 320.0
                    && *anchor == crate::PortalAnchor::Screen && *mode == crate::PortalMode::Interactive),
            "{out:?}"
        );
        assert!(
            matches!(&out[1], GameOut::Portal { name, anchor, mode, .. }
                if name == "help" && *anchor == crate::PortalAnchor::Canvas && *mode == crate::PortalMode::Readonly),
            "{out:?}"
        );
        assert!(
            matches!(&out[2], GameOut::Unportal { name } if name == "help"),
            "{out:?}"
        );
        assert!(
            matches!(&out[3], GameOut::Say { text } if text == "vw:1600"),
            "{out:?}"
        );
        assert_eq!(out.len(), 4, "{out:?}");
        // and the wire JSON the host parses spells the enums as strings
        let j = crate::game::out_json(&out[0]);
        assert_eq!(j["anchor"], "screen");
        assert_eq!(j["mode"], "interactive");
        assert_eq!(j["kind"], "portal");
    }

    #[test]
    fn env_reads_back_through_game_natives() {
        let src = r##"
while !game::quitting() {
    let c = game::context() ?? "none";
    game::text(10.0px, 10.0px, game::page() + ":" + c, 20.0px, "#fff");
    game::text(10.0px, 40.0px, game::book().join(","), 20.0px, "#fff");
    for l in game::links() {
        game::text(10.0px, 70.0px, l.name + "/" + l.label, 20.0px, "#fff");
    }
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        g.set_env(GameEnv {
            context: Some("handoff".into()),
            links: vec![GameLink {
                name: "adv-room".into(),
                label: "enter".into(),
                x: 1.0,
                y: 2.0,
            }],
            book: vec!["adv".into(), "adv-room".into()],
            page: "adv".into(),
            ..Default::default()
        });
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        let texts: Vec<&str> = prims
            .iter()
            .filter_map(|p| match p {
                DrawPrim::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts,
            ["adv:handoff", "adv,adv-room", "adv-room/enter"],
            "{texts:?}"
        );
    }

    #[test]
    fn host_eval_reflects_a_function_in_a_fresh_vm() {
        let src = r##"
while !game::quitting() {
    let src2 = "fn h(x: int) -> int { x }\nfn g(a: int, b: int) -> int { h(h(a)) }";
    let r = host::eval(src2, "graph!(g)");
    game::text(10.0px, 10.0px, r, 20.0px, "#fff");
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        let texts: Vec<&str> = prims
            .iter()
            .filter_map(|p| match p {
                DrawPrim::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts.len(), 1, "{texts:?}");
        let v: serde_json::Value = serde_json::from_str(texts[0]).unwrap();
        assert_eq!(v["value"]["name"], "g", "{v}");
        assert_eq!(v["value"]["ins"], serde_json::json!(["a", "b"]), "{v}");
        assert_eq!(v["value"]["opaque"], false, "{v}");
        let nodes = v["value"]["nodes"].as_array().unwrap();
        assert!(
            nodes.iter().any(|n| n["op"] == "call" && n["name"] == "h"),
            "{v}"
        );
        // A bad expression reports as {error}, not a fault.
        let mut g2 = Game::compile(src.replace("graph!(g)", "nope(1)").as_str()).unwrap();
        let prims = g2.feed_and_frame(Input::default(), vec![]).unwrap();
        let texts: Vec<&str> = prims
            .iter()
            .filter_map(|p| match p {
                DrawPrim::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        let v: serde_json::Value = serde_json::from_str(texts[0]).unwrap();
        assert!(v["error"].is_string(), "{v}");
    }

    #[test]
    fn draw_walks_a_scene_value_and_bounds_covers_it() {
        let src = r##"
enum Img {
    Rect { x: float, y: float, w: float, h: float, fill: str, stroke: str, stroke_w: float },
    Group { at: [float], children: [Img] },
    Text { x: float, y: float, text: str, size: float, fill: str },
}
let sc = [
    Img::Rect { x = 10.0, y = 20.0, w = 30.0, h = 40.0, fill = "#ff0000", stroke = "", stroke_w = 0.0 },
    Img::Group { at = [5.0, 5.0], children = [
        Img::Text { x = 1.0, y = 2.0, text = "hi", size = 12.0, fill = "#ffffff" },
    ] },
];
while !game::quitting() {
    game::draw(sc);
    game::text(0.0px, 100.0px, f"{game::bounds(sc)}", 10.0px, "#fff");
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(
            matches!(&prims[0], DrawPrim::Rect { x, y, w, h, .. }
                if *x == 10.0 && *y == 20.0 && *w == 30.0 && *h == 40.0),
            "{prims:?}"
        );
        // the group's `at` shifted the child text
        assert!(
            matches!(&prims[1], DrawPrim::Text { x, y, text, .. }
                if *x == 6.0 && *y == 7.0 && text == "hi"),
            "{prims:?}"
        );
        // [6.0, -5.0, 34.0, 65.0], union of the rect and the at-shifted
        // text. The text's `y` (7) is its lower edge, so its 12px glyphs
        // reach up to -5 (scene bounds read text by its lower edge since
        // d588f9f89).
        assert!(
            matches!(&prims[2], DrawPrim::Text { text, .. } if text == "[6.0, -5.0, 34.0, 65.0]"),
            "bounds report {prims:?}"
        );
    }

    /// The host appends `web/src/present_shim.mimas` to a non-`use game`
    /// page on `g`, keep it compiling with and without a `live_scene`,
    /// and stepping a frame.
    #[test]
    fn present_shim_compiles_both_ways() {
        const SHIM: &str = include_str!("../../web/src/present_shim.lina");
        let mut g = Game::compile(SHIM).unwrap();
        g.set_env(GameEnv {
            page: "mel".into(),
            links: vec![GameLink {
                name: "mel-0".into(),
                label: "0 · the cold open".into(),
                x: 100.0,
                y: 200.0,
            }],
            ..Default::default()
        });
        g.feed_and_frame(Input::default(), vec![]).unwrap();

        let src = format!(
            "fn live_scene() -> [float] {{ [1.0] }}\n{}",
            SHIM.replace("let __sc = [];", "let __sc = live_scene();")
        );
        let mut g = Game::compile(&src).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
    }

    /// The screen/world seam is typed: `spx` host input can't meet a
    /// `wpx` value directly — `game::to_world` is the crossing
    /// (`to_screen` the way back), and the failure names the dimension
    /// so a missed conversion is loud. A bare-`px` slot (a draw native)
    /// takes either space (mimas.unit.pixels).
    #[test]
    fn spx_input_needs_to_world_before_world_math() {
        let err = Game::compile(
            "use game;\nwhile !game::quitting() {\n    let inp = game::input();\n    let (wx, _wy) = game::to_world(inp.mouse_x, inp.mouse_y);\n    let off = wx + inp.mouse_x;\n    game::yield_frame();\n}\n",
        )
        .map(|_| ())
        .unwrap_err();
        assert!(err.contains("screen pixels"), "{err}");

        let src = r##"
use game;
let hit = "";
while !game::quitting() {
    let inp = game::input();
    let (wx, wy) = game::to_world(inp.mouse_x, inp.mouse_y);
    game::rect(wx, wy, 10.0px, 10.0px, "#fff", "", 0.0px);
    let (sx, sy) = game::to_screen(wx, wy);
    hit = f"{sx} {sy}";
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        g.feed_and_frame(
            Input {
                mouse_x: 30.0,
                mouse_y: 40.0,
                ..Default::default()
            },
            vec![],
        )
        .unwrap();
    }

    /// The shim over a real `live_scene` page (adv-room + its kit) must
    /// actually emit the scene's prims through `draw_in`, not just the
    /// shim's own chrome.
    #[test]
    fn present_shim_draws_a_real_scene() {
        const SHIM: &str = include_str!("../../web/src/present_shim.lina");
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
        let page = std::fs::read_to_string(root.join("story/adv-room.lina")).unwrap();
        // `use "adv-kit";` (and adv-kit's own `use "img";`) splice like the
        // host's compileSourceFor, across every seeded dir.
        let page = crate::splice_includes(&page, crate::shipped::resolver()).unwrap();
        let src = format!(
            "{page}\n\n{}",
            SHIM.replace("let __sc = [];", "let __sc = live_scene();")
        );
        let mut g = Game::compile(&src).unwrap();
        g.set_env(GameEnv {
            page: "adv-room".into(),
            ..Default::default()
        });
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(
            prims.iter().any(|p| matches!(p, DrawPrim::Rect { .. })),
            "scene rects missing: {prims:?}"
        );
    }

    #[test]
    fn draw_in_fits_source_into_a_field_rect() {
        // src 100×100 → dst (0,0,200,100): k = 1, centred x +50, y
        // unchanged, both spaces are y-down.
        let src = r##"
struct Node { kind: str, x: float, y: float, w: float, h: float, fill: str }
let sc = [Node { kind = "rect", x = 0.0, y = 0.0, w = 100.0, h = 100.0, fill = "#fff" }];
while !game::quitting() {
    game::draw_in(sc, [0.0, 0.0, 100.0, 100.0], [0.0, 0.0, 200.0, 100.0]);
    let p = game::map_pt([0.0, 0.0, 100.0, 100.0], [0.0, 0.0, 200.0, 100.0], 10.0px, 10.0px);
    game::text(0.0px, 0.0px, f"{p}", 10.0px, "#fff");
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(
            matches!(&prims[0], DrawPrim::Rect { x, y, w, h, .. }
                if *x == 50.0 && *y == 0.0 && *w == 100.0 && *h == 100.0),
            "{prims:?}"
        );
        assert!(
            matches!(&prims[1], DrawPrim::Text { text, .. } if text.contains("60")),
            "map_pt report {prims:?}"
        );
    }

    /// `Vec2`/`Vec3` infix + method arithmetic, the mimas side reports its
    /// results as a `text` prim so a wrong component or operand order shows
    /// the actuals in the assert diff. They are std's types, ambient with
    /// no `use` (item 4).
    #[test]
    fn vec_arithmetic() {
        let mut g = Game::compile(
            r##"
use game;
let a = Vec2 { x = 1.0, y = 2.0 };
let b = Vec2::new(3.0, 4.0);
let s = a + b;
let d = a - b * 2.0;
let e = 10.0 - s;
let n = -a;
let m = a * b;
let q = s / 2.0;
let c = Vec3 { x = 1.0, y = 0.0, z = 0.0 }.cross(Vec3::new(0.0, 1.0, 0.0));
let l = Vec3::new(3.0, 4.0, 0.0).len() + (Vec3::new(2.0, 0.0, 0.0) * 3.0).x;
let eq = a == Vec2::new(1.0, 2.0);
while !game::quitting() {
    game::text(0.0px, 0.0px,
        f"{s.x},{s.y} {d.x},{d.y} {e.x},{e.y} {n.x},{n.y} {m.x},{m.y} {q.x},{q.y} {a.dot(b)} {b.len()} {c.z} {l} {eq}",
        12.0px, "#000000");
    game::yield_frame();
}
"##,
        )
        .unwrap();
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        let DrawPrim::Text { text, .. } = &prims[0] else {
            panic!("{prims:?}")
        };
        assert_eq!(
            text,
            "4.0,6.0 -5.0,-6.0 6.0,4.0 -1.0,-2.0 3.0,8.0 2.0,3.0 11.0 5.0 1.0 11.0 true"
        );
    }

    /// One `Vec2` (item 4): a game session's ambient `Vec2` is std's, so a
    /// page that also writes `use std::math::Vec2` compiles, a spline takes
    /// it, and std's extras (`cmul`, `from_angle`) are there.
    #[test]
    fn game_vec2_is_std_vec2() {
        let mut g = Game::compile(
            r##"
use game;
use std::math::Vec2;
let a = Vec2::new(0.0, 1.0).cmul(Vec2::new(0.0, 1.0));
let r = Vec2::from_angle(0.0rad);
let s = Spline::new([Vec2::new(0.0, 0.0), Vec2::new(10.0, 0.0)], false)!;
let mid = s.at(0.5);
while !game::quitting() {
    game::text(0.0px, 0.0px, f"{a.x},{a.y} {r.x} {mid.x}", 12.0px, "#000000");
    game::yield_frame();
}
"##,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        let DrawPrim::Text { text, .. } = &prims[0] else { panic!("{prims:?}") };
        assert_eq!(text, "-1.0,0.0 1.0 5.0");
    }

    /// A game frame carries a raster: `game::draw` walks `Img::Raster`
    /// like any node, each frame's pixels are that frame's, and the frame
    /// JSON holds them as an `image` spec.
    // r[verify page.scene.raster.live]
    #[test]
    fn game_draw_carries_a_raster() {
        let mut g = Game::compile(
            r##"
let t = 0
while !game::quitting() {
    game::draw([Img::Raster { x = 10.0px, y = 20.0px, w = 64.0px, h = 32.0px, cols = 2, pixels = [t, 0x00ff00] }]);
    t += 1
    game::yield_frame();
}
"##,
        )
        .unwrap_or_else(|e| panic!("{e}"));
        let first = g.feed_and_frame(Input::default(), vec![]).unwrap();
        let DrawPrim::Raster { x, y, w, h, px_w, px_h, rgba, .. } = &first[0] else {
            panic!("{first:?}")
        };
        assert_eq!((*x, *y, *w, *h, *px_w, *px_h), (10.0, 20.0, 64.0, 32.0, 2, 1));
        assert_eq!(&rgba[..], &[0, 0, 0, 255, 0, 255, 0, 255]);
        let second = g.feed_and_frame(Input::default(), vec![]).unwrap();
        let DrawPrim::Raster { rgba: next, .. } = &second[0] else { panic!("{second:?}") };
        assert_eq!(&next[..4], &[0, 0, 1, 255], "the second frame has its own pixels");
        assert_eq!(&rgba[..4], &[0, 0, 0, 255], "and the first frame's prim kept its own");
        let j = frame_json(&second, &[], 0).unwrap();
        assert!(j.contains(r#""kind":"image""#) && j.contains(r#""px_w":2"#), "{j}");
    }

    /// `game::sprite`/`game::tile` emit asset-named prims; the host turns
    /// the named page's draws + ink into a bitmap.
    #[test]
    fn sprite_and_tile_emit_asset_prims() {
        let mut g = Game::compile(
            r##"
while !game::quitting() {
    game::sprite("ship", 10.0px, 20.0px, 44.0px, 44.0px, 1.5rad);
    game::tile("star", 0.0px, 0.0px, 960.0px, 720.0px, 140.0px);
    game::sprite("coin", 5.0px, 6.0px);
    game::yield_frame();
}
"##,
        )
        .unwrap();
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(
            matches!(&prims[0], DrawPrim::Sprite { name, angle, .. }
                if name == "ship" && *angle == 1.5),
            "{prims:?}"
        );
        // Size and angle left out: natural size, upright.
        assert!(
            matches!(&prims[2], DrawPrim::Sprite { name, x, w, h, angle, .. }
                if name == "coin" && *x == 5.0 && *w == 0.0 && *h == 0.0 && *angle == 0.0),
            "{prims:?}"
        );
        assert!(
            matches!(&prims[1], DrawPrim::Tile { name, tile, .. }
                if name == "star" && *tile == 140.0),
            "{prims:?}"
        );
    }

    /// `game::sprite`/`tile`/`sample` take the `page.*` handles: a
    /// `Sprite`/`Sample` instance hands its `name` through; a
    /// wrong-kind handle or a non-name is a call-time type error, not
    /// a silent drop.
    // r[verify page.cards]
    #[test]
    fn card_handles_flow_through_name_params() {
        let mut g = Game::compile(
            r##"
struct Page { ship: Sprite, tune: Sample }
let page = Page { ship = Sprite { name = "ship" }, tune = Sample { name = "bd" } }
while !game::quitting() {
    game::sprite(page.ship, 10.0px, 20.0px);
    game::sprite(page.ship.frame(3), 0.0px, 0.0px);
    game::tile(f"{page.ship.name}#1", 0.0px, 0.0px, 100.0px, 100.0px, 24.0px);
    game::sample(page.tune);
    game::yield_frame();
}
"##,
        )
        .unwrap();
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        let names: Vec<&str> = prims
            .iter()
            .filter_map(|p| match p {
                DrawPrim::Sprite { name, .. } | DrawPrim::Tile { name, .. } => Some(name.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(names, ["ship", "ship#3", "ship#1"], "{prims:?}");
        let outs = g.take_out();
        assert!(
            outs.iter().any(|o| matches!(o, GameOut::Sample { name, .. } if name == "bd")),
            "{outs:?}"
        );
    }

    /// The same handles reject the wrong kind at the call:
    /// `game::sprite` handed a `Sample` (or a plain int) raises a type
    /// error that says what arrived, instead of drawing nothing.
    // r[verify page.cards]
    #[test]
    fn card_handles_reject_wrong_kind() {
        let mut g = Game::compile(
            r##"
struct Page { tune: Sample }
let page = Page { tune = Sample { name = "bd" } }
while !game::quitting() {
    game::sprite(page.tune, 0.0px, 0.0px);
    game::yield_frame();
}
"##,
        )
        .unwrap();
        let err = g
            .feed_and_frame(Input::default(), vec![])
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("Sprite card handle") && err.contains("Sample"),
            "{err}"
        );
        let mut g = Game::compile(
            r##"
while !game::quitting() {
    game::sprite(42, 0.0px, 0.0px);
    game::yield_frame();
}
"##,
        )
        .unwrap();
        let err = g
            .feed_and_frame(Input::default(), vec![])
            .unwrap_err()
            .to_string();
        assert!(err.contains("Sprite card handle"), "{err}");
    }

    /// `sfx`/`sample`/`burst` ride the one-shot `out` channel, drained
    /// once per frame, never re-rendered. `burst` resolves its opts
    /// dict to defaults + explicit keys.
    #[test]
    fn sfx_sample_and_burst_emit_out_events() {
        let mut g = Game::compile(
            r##"
use game;
while !game::quitting() {
    game::sfx([0.5, 0.5, 220.0]);
    game::sample("thud");
    game::sample_at("bd", 0.8, 0.6);
    game::sample_note("piano", "E5", 0.7);
    game::burst(48.0px, 64.0px, 40.0, 200.0px/s, 5.0px, 0.9s, 260.0px/s^2, ["#f00", "#0f0"]);
    game::yield_frame();
}
"##,
        )
        .unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let out = fx_out(&mut g);
        assert!(
            matches!(&out[0], GameOut::Sfx { params, .. } if params == &[0.5, 0.5, 220.0]),
            "{out:?}"
        );
        assert!(
            matches!(&out[1], GameOut::Sample { name, rate, amp, .. }
                if name == "thud" && *rate == 1.0 && *amp == 1.0),
            "{out:?}"
        );
        assert!(
            matches!(&out[2], GameOut::Sample { name, rate, amp, .. }
                if name == "bd" && *rate == 0.8 && *amp == 0.6),
            "{out:?}"
        );
        assert!(
            matches!(&out[3], GameOut::SampleNote { page, midi, amp, .. }
                if page == "piano" && *midi == 76 && *amp == 0.7),
            "{out:?}"
        );
        let GameOut::Burst(b) = &out[4] else {
            panic!("{out:?}")
        };
        assert_eq!(b.count, 40.0);
        assert_eq!(b.speed, 200.0);
        assert_eq!(b.colors, [[255, 0, 0, 255], [0, 255, 0, 255]]);
        assert_eq!(b.life, 0.9);
        // Drained, a second take is empty, and the next frame's feed
        // clears anything left behind.
        assert!(fx_out(&mut g).is_empty());
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert_eq!(fx_out(&mut g).len(), 5);
    }

    /// `game::sponsor` rides the one-shot `out` channel: the host
    /// shows the break and picks the creative, the game just asks.
    #[test]
    fn sponsor_emits_out_event() {
        let mut g = Game::compile(
            r##"
use game;
while !game::quitting() {
    game::sponsor(8.0, "podium");
    game::sponsor();
    game::yield_frame();
}
"##,
        )
        .unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let out = fx_out(&mut g);
        assert!(
            matches!(&out[0], GameOut::Sponsor { secs, slot } if *secs == 8.0 && slot.as_deref() == Some("podium")),
            "{out:?}"
        );
        assert!(
            matches!(&out[1], GameOut::Sponsor { secs, slot } if *secs == 6.0 && slot.is_none()),
            "{out:?}"
        );
        let j = out_json(&out[0]);
        assert_eq!(j["kind"], "sponsor");
        assert_eq!(j["secs"], 8.0);
        assert_eq!(j["slot"], "podium");
    }

    /// `achieve`/`score` ride the one-shot `out` channel like `sfx`;
    /// a blank name is dropped at the source.
    #[test]
    fn achieve_and_score_emit_out_events() {
        let mut g = Game::compile(
            r##"
use game;
while !game::quitting() {
    game::achieve("first blood");
    game::achieve("  ");
    game::score("high", 42.0);
    game::yield_frame();
}
"##,
        )
        .unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let out = fx_out(&mut g);
        assert_eq!(
            out,
            vec![
                GameOut::Achieve {
                    name: "first blood".into()
                },
                GameOut::Score {
                    board: "high".into(),
                    value: 42.0
                },
            ]
        );
        assert_eq!(out_json(&out[0])["kind"], "achieve");
        assert_eq!(out_json(&out[1])["value"], 42.0);
    }

    /// A trophy claim's proof: the tape replays to the same unlock on the
    /// same frame, a seeded draw included, and a doctored tape doesn't.
    #[test]
    fn replay_finds_claims_on_their_frame() {
        let src = r##"
use game;
let presses = 0;
let lucky = float::random(1000.0);
while !game::quitting() {
    let inp = game::input();
    if inp.held.contains(Key::X) { presses += 1; }
    if presses == 3 && inp.held.contains(Key::X) { game::achieve("triple"); }
    if presses == 1 && inp.held.contains(Key::X) { game::score("lucky", lucky); }
    game::yield_frame();
}
"##;
        let frame = |held: &[&str], seed: Option<u64>| {
            let mut v = serde_json::json!({"held": held, "dt": 1.0 / 60.0, "events": []});
            if let Some(s) = seed {
                v["seed"] = s.into();
            }
            v
        };
        let tape = vec![
            frame(&[], Some(7)),
            frame(&["x"], None),
            frame(&[], None),
            frame(&["x"], None),
            frame(&["x"], None),
            frame(&[], None),
        ];
        let a = replay_claims(src, None, &tape).unwrap();
        assert_eq!(a.achieved, vec![("triple".to_string(), 4)]);
        assert_eq!(a.frames, 6);
        assert!(a.error.is_none());
        // Deterministic: the seeded draw is the same value every replay.
        let b = replay_claims(src, None, &tape).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.scores.len(), 1);
        // Another seed draws another value.
        let mut reseeded = tape.clone();
        reseeded[0]["seed"] = 8.into();
        let c = replay_claims(src, None, &reseeded).unwrap();
        assert_ne!(a.scores[0].1, c.scores[0].1);
        // A tape that never pressed three times proves nothing.
        let mut doctored = tape.clone();
        doctored[4] = frame(&[], None);
        assert!(
            replay_claims(src, None, &doctored)
                .unwrap()
                .achieved
                .is_empty()
        );
        // Code that doesn't compile is an error, not an empty verdict.
        assert!(replay_claims("use game; let = ;", None, &tape).is_err());
    }

    /// Every shipped seed compiles and steps a frame, catches broken
    /// game sources without a browser. `use "page";` includes resolve
    /// against every seeded dir, like the host's global page list.
    #[test]
    fn seeded_games_compile_and_step() {
        // `crate::shipped` owns the page walk, the feature gate, and the
        // include-graph, this test decides only what to do with each
        // game page.
        let (pages, paths) = crate::shipped::pages();
        // Games are independent, splice+compile+step fans out across
        // par_map's workers (this test is one process under nextest, so
        // intra-test fan-out is the only lever). Per file: `None` isn't
        // a game, `Some((compiled, err))`, the flag keeps `saw`
        // meaning "files that compiled" like the serial loop had it.
        let consumed = crate::shipped::consumed_stems(&paths, &pages);
        let shipped_data = shipped_data();
        let outcomes = crate::par_map(&paths, |path| {
            let src = std::fs::read_to_string(path).unwrap();
            // Scenes (`live_*`) aren't games, live_draws covers them.
            // An include-only page whose header comment spells the
            // consumer's `use game;` (racerviz-kit documents just that)
            // trips the contains-check, so consumed pages drop out too.
            let stem = path.file_stem().unwrap().to_string_lossy().to_lowercase();
            // The parsed `use` items, not the text: racerghosts says
            // `use game` in a comment and is a `use world` program.
            if !crate::runtime::module_uses(&src).iter().any(|m| m == "game")
                || consumed.contains(&stem)
                || !crate::shipped::builds_here(path, &src)
            {
                return None;
            }
            let src = crate::splice_includes(&src, |inc| {
                pages
                    .get(&inc.to_lowercase())
                    .and_then(|p| std::fs::read_to_string(p).ok())
            })
            .unwrap_or_else(|missing| panic!("{}: missing includes {missing:?}", path.display()));
            // The host appends a generated `data()`/`card_data()`
            // accessor per data card; a bare `use game` source that
            // calls it needs a stand-in. A raising stub is not
            // enough (data-driven games like mimo read their level
            // every frame) so the stub serves a canned two-platform
            // mini-level (spawn standing on ground, a coin, a flag).
            let calls_data = src.match_indices("data(").any(|(i, _)| {
                i == 0
                    || (!src.as_bytes()[i - 1].is_ascii_alphanumeric()
                        && src.as_bytes()[i - 1] != b'_')
            });
            // A name the page reads that has shipped data gets that data
            // first, the way the app's generated arms serve it (a typed
            // page like sightword-camera reads its rows into a struct, so
            // the canned level cannot stand in for them).
            let src = if calls_data && !src.contains("fn data(") {
                const CANNED: &str = "id,kind,x,y,w,h\\ns0,spawn,60,64,24,36\\ng0,ground,40,100,400,20\\nc0,coin,120,60,20,20\\nflag,goal,300,36,12,64\\n";
                let arms: String = data_names(&src)
                    .into_iter()
                    .filter_map(|n| {
                        shipped_data.get(&n).map(|csv| {
                            format!(
                                "    if name == \"{n}\" {{\n        return std::polars::from_csv(\"{}\")!\n    }}\n",
                                lina_str(csv)
                            )
                        })
                    })
                    .collect();
                format!(
                    "use std::polars::*;\nfn data(name: str) -> DataFrame! {{\n{arms}    std::polars::from_csv(\"{CANNED}\")!\n}}\n{src}"
                )
            } else {
                src
            };
            let mut g = match Game::compile(&src) {
                Ok(g) => g,
                Err(e) => return Some((false, format!("{}: {e}\n\n", path.display()))),
            };
            for _ in 0..3 {
                if g.finished {
                    break;
                }
                if let Err(e) = g.feed_and_frame(Input::default(), vec![]) {
                    return Some((true, format!("{}: {e}\n\n", path.display())));
                }
            }
            Some((true, String::new()))
        });
        let mut saw = 0;
        let mut errs = String::new();
        for outcome in outcomes.into_iter().flatten() {
            if outcome.0 {
                saw += 1;
            }
            errs += &outcome.1;
        }
        assert!(errs.is_empty(), "{errs}");
        assert!(saw >= 5, "expected the seeded games, saw {saw}");
    }

    /// The data shipped beside the seeded pages, by the name a page's
    /// `data("name")` asks for: a `name.csv` file, else a memex `data`
    /// card whose first line is `name`. The browser wires these into a
    /// page's generated `data()` arms (`datakit.lina`); this test has no
    /// browser, so it reads them here. A header with a `:` (a typed or
    /// unit column) is left out: the app rewrites such a header first.
    fn shipped_data() -> std::collections::HashMap<String, String> {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return;
            };
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else {
                    out.push(p);
                }
            }
        }
        let mut files = Vec::new();
        for dir in crate::shipped::DIRS {
            walk(&crate::shipped::root().join(dir), &mut files);
        }
        files.sort();
        let ext = |p: &std::path::Path, want: &str| p.extension().is_some_and(|e| e == want);
        let plain = |csv: &str| !csv.lines().next().unwrap_or(":").contains(':');
        let mut data = std::collections::HashMap::new();
        for p in files.iter().filter(|p| ext(p, "csv")) {
            let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            if let Ok(csv) = std::fs::read_to_string(p) {
                if plain(&csv) {
                    data.entry(stem.to_string()).or_insert(csv);
                }
            }
        }
        for p in files.iter().filter(|p| ext(p, "memex")) {
            let Ok(text) = std::fs::read_to_string(p) else {
                continue;
            };
            let mut lines = text.lines();
            while let Some(line) = lines.next() {
                if line.trim_end() != "```data" {
                    continue;
                }
                let Some(name) = lines.next() else {
                    break;
                };
                let body: Vec<&str> = lines
                    .by_ref()
                    .take_while(|l| !l.starts_with("```"))
                    .collect();
                let csv = body.join("\n") + "\n";
                if plain(&csv) {
                    data.entry(name.trim().to_string()).or_insert(csv);
                }
            }
        }
        data
    }

    /// The string literals `src` hands to `data(…)`, in order, each once.
    fn data_names(src: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (i, _) in src.match_indices("data(\"") {
            let rest = &src[i + "data(\"".len()..];
            if let Some(end) = rest.find('"') {
                let name = &rest[..end];
                if !name.contains('\\') && !out.iter().any(|n| n == name) {
                    out.push(name.to_string());
                }
            }
        }
        out
    }

    /// `text` as the body of a plain Lina string literal: the escapes the
    /// app's `MIM_STR` writes.
    fn lina_str(text: &str) -> String {
        text.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\r', "")
            .replace('\n', "\\n")
    }

    /// The `data` arm mimo's `data` card generates on the real page —
    /// one CSV the game's `data("level")` call lands on. Mirrors the
    /// canned frame `tests/it/mimo_carry.rs` feeds the same source.
    const MIMO_DATA_FIXTURE: &str = "use std::polars::*;\n\
        fn data(name: str) -> DataFrame! {\n    \
            std::polars::from_csv(\"id,kind,x,y,w,h\\ns0,spawn,60,64,24,36\\ng0,ground,40,100,400,20\\nc0,coin,120,60,20,20\\nflag,goal,300,36,12,64\\n\")!\n}\n";

    /// Compile one seeded file, chosen by `MIMAS_FILE` (a basename like
    /// `pong` or a path). For iterating on per-file issues.
    #[test]
    fn game_check_one() {
        let Ok(want) = std::env::var("LINA_FILE").or_else(|_| std::env::var("MIMAS_FILE")) else {
            return;
        };
        let (pages, _all) = crate::shipped::pages();
        let want = std::path::Path::new(&want)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap()
            .to_lowercase();
        let path = pages[&want].clone();
        let src = std::fs::read_to_string(&path).unwrap();
        let src = crate::splice_includes(&src, |inc| {
            pages
                .get(&inc.to_lowercase())
                .and_then(|p| std::fs::read_to_string(p).ok())
        })
        .unwrap();
        // Games that ride page-generated arms (`level`/`data` cards
        // compile to fns appended after the own source) can't compile
        // bare: inject the same fixtures their dedicated tests use.
        let src = match want.as_str() {
            "brawl" => {
                format!("{src}\n\n{}", include_str!("../tests/it/brawl_levels.lina"))
            }
            "mimo" => format!("{MIMO_DATA_FIXTURE}{src}"),
            _ => src,
        };
        Game::compile(&src).unwrap_or_else(|e| panic!("{e}"));
    }

    /// keys.mimas regression: a held qwerty key must light only its own
    /// midi (one piano key + one hex), the recent-flash loop once lit
    /// every key because it never matched `r.1` against the queried midi.
    #[test]
    fn keys_only_pressed_note_lights() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/games");
        let src = std::fs::read_to_string(dir.join("keys.lina")).unwrap();
        let src = crate::splice_includes(&src, crate::shipped::resolver()).unwrap();
        let mut g = Game::compile(&src).unwrap();
        let prims = g
            .feed_and_frame(
                Input {
                    held: vec![Key::S],
                    dt: 1.0 / 60.0,
                    ..Default::default()
                },
                vec![Ev::KeyDown {
                    key: Key::S,
                    player: 0,
                }],
            )
            .unwrap();
        // lit fills: white keys and hexes share #f0a03c, blacks #fbbf24,
        // alpha 255 only, since lit hexes also emit a fading halo at #f0a03c2e
        let is_lit = |p: &DrawPrim| -> bool {
            matches!(
                p,
                DrawPrim::Rect {
                    fill: Some([240, 160, 60, 255]),
                    ..
                } | DrawPrim::Rect {
                    fill: Some([251, 191, 36, 255]),
                    ..
                } | DrawPrim::Path {
                    fill: Some([240, 160, 60, 255]),
                    ..
                }
            )
        };
        let lit: Vec<_> = prims.iter().filter(|p| is_lit(p)).collect();
        // midi 62 (D4): one white piano key + the (col 5, row 2) hex
        assert_eq!(lit.len(), 2, "expected only midi-62 lit, got {lit:?}");
        // the flash must also survive key-up (recent list, ~1s decay)
        let prims = g
            .feed_and_frame(
                Input {
                    dt: 1.0 / 60.0,
                    ..Default::default()
                },
                vec![],
            )
            .unwrap();
        let lit: Vec<_> = prims.iter().filter(|p| is_lit(p)).collect();
        assert_eq!(lit.len(), 2, "recent flash dropped: {lit:?}");
    }

    /// dsa-sort-magic regression: `emit` must stamp each recorded step with
    /// its own call site's source line via `std::debug::caller_line`, the
    /// debugger pane indexes the source text by it, so a stale or missing
    /// ip would highlight the wrong line. Also asserts the (name, value)
    /// vars arrive intact.
    #[test]
    fn sort_magic_events_carry_call_sites() {
        use lina::vm::Captured;
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/lessons");
        let src = std::fs::read_to_string(dir.join("dsa-sort-magic.lina")).unwrap();
        let src = crate::splice_includes(&src, crate::shipped::resolver()).unwrap();
        let mut g = Game::compile(&src).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        // w = { t, nav, steps, algo, src }; steps[i] = { line, note, vars, a, x, y, sw }
        let Captured::Instance(w) = g.resolve_name("w").expect("w resolves") else {
            panic!("w is not an instance");
        };
        let Captured::Array(steps) = &w[2] else {
            panic!("steps: {:?}", w[2])
        };
        assert!(steps.len() > 2, "trace emitted {steps:?}");
        let Captured::Instance(e) = &steps[0] else {
            panic!("step: {:?}", steps[0])
        };
        let Captured::Int(line) = e[0] else {
            panic!("line: {:?}", e[0])
        };
        // the first emit site is the `stamp(tl, f"{algo_name(algo)} sort", ...)`
        // line (the page names its algorithm by an enum since fb05c40cc)
        let want = src
            .lines()
            .position(|l| l.contains("{algo_name(algo)} sort"))
            .map(|l| l as i64 + 1)
            .unwrap();
        assert_eq!(line, want, "event's captured line vs the emit call site");
        let Captured::Array(vars) = &e[2] else {
            panic!("vars: {:?}", e[2])
        };
        let Captured::Array(pair) = &vars[0] else {
            panic!("var pair: {:?}", vars[0])
        };
        assert_eq!(pair[0], Captured::Str("a".into()));
        assert_eq!(pair[1], Captured::Str("[5, 2, 8, 1, 9, 3, 7, 4, 6]".into()));
        // and `src` caught the concatenated body, a line the pane can slice
        let Captured::Array(src_lines) = &w[4] else {
            panic!("src: {:?}", w[4])
        };
        assert!(src_lines.len() as i64 >= line);
    }

    /// Every shipped game page must compile. `#[consumes]`/`#[must_use]`
    /// make whole-binding rules a compile gate, so a page that drifts out
    /// of step with a native signature should fail here, not on app load.
    /// `use world` pages go through the world host; pages that read data
    /// cards get the same injected `data` accessor the app prepends.
    /// (`brawl` needs its generated levels chunk, `tests/brawl.rs` owns it.)
    #[test]
    fn shipped_games_compile() {
        let root = crate::shipped::root();
        let (pages, all) = crate::shipped::pages();
        let consumed = crate::shipped::consumed_stems(&all, &pages);
        let mut failed = Vec::new();
        for entry in std::fs::read_dir(root.join("games")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) != Some("lina") {
                continue;
            }
            let src = std::fs::read_to_string(&path).unwrap();
            if !crate::shipped::builds_here(&path, &src) {
                continue;
            }
            let name = path.file_stem().unwrap().to_string_lossy().to_string();
            let Ok(src) = crate::splice_includes(&src, |inc| {
                pages
                    .get(&inc.to_lowercase())
                    .and_then(|p| std::fs::read_to_string(p).ok())
            }) else {
                // a `use "…"` this sweep can't see — the app's pages
                // resolve it; not this test's job to gate on that
                continue;
            };
            // the app mounts `use world` pages on the world host
            let res = if src.contains("use world") {
                crate::world::World::compile(&src).map(|_| ()).map_err(|e| e.to_string())
            } else {
                let src = if src.contains("data(") {
                    // the data-card preamble the app prepends
                    format!(
                        "use std::polars::*;\nfn data(name: str) -> DataFrame! {{\n    std::polars::from_csv(\"k\\n1\\n\")!\n}}\n{src}"
                    )
                } else {
                    src
                };
                Game::compile(&src).map(|_| ()).map_err(|e| e.to_string())
            };
            if let Err(e) = res {
                // include-only page: its consumers' compiles cover it
                if !consumed.contains(&name.to_lowercase()) {
                    failed.push(format!("=== {name}\n{e}"));
                }
            }
        }
        assert!(failed.is_empty(), "{}", failed.join("\n\n"));
    }

    /// ui-kit regression: Enter and Space on a focused Btn must emit
    /// UiEv::Press just like a mouse release inside it. Compiles the real
    /// ui-demo page (spliced with game-kit + ui-kit) and drives it with
    /// synthetic events, click to arm/focus, then keys.
    #[test]
    fn ui_kit_enter_presses_button() {
        let root = crate::shipped::root();
        let (pages, _all) = crate::shipped::pages();
        let src = std::fs::read_to_string(root.join("games/ui-demo.lina")).unwrap();
        // instrument: count every submitted order without touching the file
        let src = format!(
            "let hits = 0;\nlet seen: [str] = [];\n{}",
            src.replace(
                "w.log.push(",
                "hits += 1; seen.push(f\"focus={w.ui.focus}\"); w.log.push("
            )
        );
        let src = crate::splice_includes(&src, |inc| {
            pages
                .get(&inc.to_lowercase())
                .and_then(|p| std::fs::read_to_string(p).ok())
        })
        .unwrap();
        let mut g = Game::compile(&src).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();

        let hits = |g: &mut Game| -> i64 {
            match g.resolve_name("hits").unwrap() {
                lina::vm::Captured::Int(n) => n,
                other => panic!("hits: {other:?}"),
            }
        };
        let seen = |g: &mut Game| -> String {
            let lina::vm::Captured::Array(seen) = g.resolve_name("seen").unwrap() else {
                panic!("seen not array")
            };
            format!("{seen:?}")
        };

        // Click down the panel center until the submit button presses.
        let mut clicked = false;
        let mut y = 60.0f64;
        while y < 680.0 && hits(&mut g) == 0 {
            g.feed_and_frame(
                Input::default(),
                vec![
                    Ev::MouseDown {
                        x: 328.0,
                        y,
                        button: "left".into(),
                        player: 0,
                    },
                    Ev::MouseUp {
                        x: 328.0,
                        y,
                        button: "left".into(),
                        player: 0,
                    },
                ],
            )
            .unwrap();
            if hits(&mut g) > 0 {
                clicked = true;
            }
            y += 8.0;
        }
        assert!(clicked, "no click produced a Press: {}", seen(&mut g));

        // Enter on the focused button → press #2.
        g.feed_and_frame(
            Input::default(),
            vec![Ev::KeyDown {
                key: Key::Enter,
                player: 0,
            }],
        )
        .unwrap();
        assert_eq!(hits(&mut g), 2, "enter did not press: {}", seen(&mut g));

        // Space → press #3.
        g.feed_and_frame(
            Input::default(),
            vec![Ev::KeyDown {
                key: Key::Space,
                player: 0,
            }],
        )
        .unwrap();
        assert_eq!(hits(&mut g), 3, "space did not press: {}", seen(&mut g));
    }

    /// n2t-lib is the nand2tetris chip set the n2t lessons share,
    /// this drives its truth tables end to end: scalar gates, buses,
    /// the ripple adder and ALU, the clocked chips, the assembler and
    /// a cpu_step round-trip (assemble, run, check D and a write).
    #[test]
    fn n2t_lib_truth_tables_and_machine() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/lessons");
        let lib = std::fs::read_to_string(dir.join("n2t-lib.lina")).unwrap();
        let src = format!(
            "{lib}\n{}",
            r##"
fn eq(got: int, want: int) -> int { if got != want { 1 } else { 0 } }
let bad = 0;
bad += eq(nand(1, 1), 0); bad += eq(nand(0, 1), 1); bad += eq(nand(1, 0), 1);
bad += eq(xor(1, 0), 1); bad += eq(xor(1, 1), 0);
bad += eq(mux(0, 1, 0), 0); bad += eq(mux(0, 1, 1), 1);
let (d0, d1) = dmux(1, 1); bad += eq(d0, 0) + eq(d1, 1);
bad += eq(not16(0), 65535);
bad += eq(and16(0xF0F0, 0xFF00), 0xF000);
bad += eq(or16(0xF0F0, 0x00FF), 0xF0FF);
bad += eq(mux16(5, 9, 1), 9); bad += eq(mux16(5, 9, 0), 5);
bad += eq(or8way(0x40), 1); bad += eq(or8way(0), 0);
bad += eq(mux4way16(10, 20, 30, 40, 2), 30);
bad += eq(mux8way16(1, 2, 3, 4, 5, 6, 7, 8, 6), 7);
let (q0, q1, q2, q3) = dmux4way(1, 2); bad += eq(q2, 1) + eq(q0, 0);
bad += eq(add16(65535, 1), 0); bad += eq(add16(1234, 4321), 5555);
bad += eq(inc16(7), 8);
// ALU: x+y is ctl 2, const-0 is 42, const-1 is 58, x&y is 0
let (o1, z1, n1) = alu(3, 4, 2);   bad += eq(o1, 7) + eq(z1, 0) + eq(n1, 0);
let (o2, z2, _n2) = alu(9, 9, 42); bad += eq(o2, 0) + eq(z2, 1);
let (o3, _z3, n3) = alu(0, 0, 58); bad += eq(o3, 65535) + eq(n3, 1);
let (o4, _z4, _n4) = alu(0xF0F0, 0xFF00, 0); bad += eq(o4, 0xF000);
// clocked: register holds without load, RAM addresses, PC priorities
let r = Reg16 { w = 0 };
reg_tick(r, 42, 1); bad += eq(r.w, 42);
reg_tick(r, 99, 0); bad += eq(r.w, 42);
let ram = ram_new(8);
ram_tick(ram, 77, 1, 3); bad += eq(ram_tick(ram, 0, 0, 3), 77);
bad += eq(ram_tick(ram, 0, 0, 4), 0);
let p = Pc { w = 0 };
pc_tick(p, 0, 0, 0, 1); pc_tick(p, 0, 0, 0, 1); bad += eq(p.w, 2);
pc_tick(p, 100, 0, 1, 0); bad += eq(p.w, 100);
pc_tick(p, 0, 1, 0, 1);  bad += eq(p.w, 0);
// the assembler: labels, variables, every dest/jump clause
let rom = hack_asm("@2\nD=A\n@3\nD=D+A\n@0\nM=D\n(LOOP)\n@LOOP\n0;JMP\n@x\nM=1\n@x\nD=M\n");
bad += eq(rom.len(), 12);
bad += eq(rom[0], 2);
bad += eq(rom[1], 57344 + 48 * 64 + 2 * 8);        // D=A
bad += eq(rom[3], 57344 + 2 * 64 + 2 * 8);         // D=D+A
bad += eq(rom[5], 57344 + 12 * 64 + 1 * 8);        // M=D
bad += eq(rom[6], 6);                              // @LOOP → 6
bad += eq(rom[7], 57344 + 42 * 64 + 7);            // 0;JMP
bad += eq(rom[8], 16);                             // @x → fresh var
bad += eq(rom[9], 57344 + 63 * 64 + 1 * 8);        // M=1
bad += eq(rom[10], 16);                            // @x again, same var
// cpu_step: run the 2+3 program, check D, the M write and the jump
let mem: [int] = [];
while mem.len() < 24577 { mem.push(0); }
let cpu = Cpu { a = 0, d = 0, pc = 0 };
let i = 0;
while i < 6 {
    let (c2, wa, wv) = cpu_step(cpu, rom, mem);
    cpu = c2;
    if wa >= 0 { mem[wa] = wv; }
    i += 1;
}
bad += eq(cpu.d, 5); bad += eq(mem[0], 5);
let (c3, _wa, _wv) = cpu_step(cpu, rom, mem);      // @LOOP → a=6
let (c4, _wb, _wv2) = cpu_step(c3, rom, mem);      // 0;JMP → pc=6
bad += eq(c4.pc, 6);
// the jump condition must read out signed: D=-1;JLT jumps
let rom2 = hack_asm("@5\nD=-1\n@NEG\nD;JLT\n@9\nD=A\n(NEG)\n@7\nD=A\n");
let cpu2 = Cpu { a = 0, d = 0, pc = 0 };
let j = 0;
while j < 6 {
    let (c5, wa2, wv2) = cpu_step(cpu2, rom2, mem);
    cpu2 = c5;
    if wa2 >= 0 { mem[wa2] = wv2; }
    j += 1;
}
bad += eq(cpu2.d, 7);
game::quit();
"##
        );
        let mut g = Game::compile(&src).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        match g.resolve_name("bad") {
            Some(lina::vm::Captured::Int(0)) => {}
            other => panic!("n2t-lib checks failed: {other:?}"),
        }
    }

    /// `adsr` + `play_for`: the hold time is the note's length minus
    /// attack and decay; a note shorter than that is cut in its decay.
    #[test]
    fn music_play_for_holds_for_the_note_length() {
        let src = r##"
use game;
use music;
let B = music::adsr(2.0, 1.4, 0.001s, 0.2s, 1.0, 0.01s, 500Hz);
music::play_for(B, "C2", 0.5, 500Hz, 1.0s);
music::play_for(B, "C2", 0.5, 500Hz, 0.1s);
game::quit();
"##;
        let mut g = Game::compile(src).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let out = fx_out(&mut g);
        let GameOut::Sfx { params: long, .. } = &out[0] else {
            panic!("{out:?}")
        };
        let GameOut::Sfx { params: short, .. } = &out[1] else {
            panic!("{out:?}")
        };
        // slots: 3 attack, 4 hold, 5 release, 17 level, 18 decay
        assert!((long[4] - (1.0 - 0.001 - 0.2)).abs() < 1e-9 && (long[18] - 0.2).abs() < 1e-9);
        assert_eq!(long[17], 1.0);
        assert!(short[4] == 0.0 && (short[18] - 0.099).abs() < 1e-9);
    }

    /// `.room` → `h.room` → `play_for`'s optional last arg → the emitted
    /// `Sfx`'s `room` field. Omitted it's 0 — dry only.
    #[test]
    fn music_room_rides_the_sfx_event() {
        let src = r##"
use game;
use music;
use music::{note};
let B = music::adsr(2.0, 1.4, 0.001s, 0.2s, 1.0, 0.01s, 500Hz);
let p = note("c2").room(0.5);
let h = p.fire(-0.001, 0.5)[0];
music::play_for(B, h.tok, 0.5, 500Hz, 1.0s, h.room);
music::play_for(B, "C2", 0.5, 500Hz, 1.0s);
game::sfx([0.5, 0.1, 440.0], 0.75);
game::sfx([0.5, 0.1, 440.0]);
game::quit();
"##;
        let mut g = Game::compile(src).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let out = fx_out(&mut g);
        assert_eq!(out.len(), 4);
        let GameOut::Sfx { room: r1, .. } = &out[0] else {
            panic!("{out:?}")
        };
        let GameOut::Sfx { room: r2, .. } = &out[1] else {
            panic!("{out:?}")
        };
        let GameOut::Sfx { room: r3, .. } = &out[2] else {
            panic!("{out:?}")
        };
        let GameOut::Sfx { room: r4, .. } = &out[3] else {
            panic!("{out:?}")
        };
        assert_eq!(*r1, 0.5);
        assert_eq!(*r2, 0.0);
        assert_eq!(*r3, 0.75);
        assert_eq!(*r4, 0.0);
    }

    /// The `music` module: note names, pattern strings, synth
    /// templates, per-hit overrides and ramps all land in `out`.
    #[test]
    fn music_module_notes_patterns_and_play() {
        let src = r##"
use game;
use music;
let BASS = music::synth(2.0, 1.6, 0.005s, 0.25s, 0.2, 0.08s, 350Hz);
music::play(BASS, "D1");
music::play(BASS, 40);
music::play_with(BASS, "A1", 0.9, 1200Hz);
music::play(BASS, -1);
let a = music::midi("Bb0") == 22 && music::midi(36) == 36;
let b = music::hz(69) > 439.9Hz && music::hz(69) < 440.1Hz;
let c = music::pattern("D1 .5 D1 .5 | F1 .25").haps.len() == 3;
let d = music::notes("E3 G3 B3").len() == 3;
let e = music::ramp(350.0, 1200.0, 24.0, 4.0, 26.0) == 775.0;
let f = music::pattern("R .25 D1 .5").haps[0].midi == -1;
let ok = a && b && c && d && e && f;
if ok { game::sfx([0.5, 0.1, 440.0]); } else { game::sfx([1.0, 0.1, 55.0]); }
game::quit();
"##;
        let mut g = Game::compile(src).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let out = fx_out(&mut g);
        // the rest emits nothing. 3 plays + the check
        assert_eq!(out.len(), 4);
        let GameOut::Sfx { params: p1, .. } = &out[0] else {
            panic!("play emitted {out:?}")
        };
        let GameOut::Sfx { params: p2, .. } = &out[1] else {
            panic!("play emitted {out:?}")
        };
        let GameOut::Sfx { params: p3, .. } = &out[2] else {
            panic!("play emitted {out:?}")
        };
        let GameOut::Sfx { params: p4, .. } = &out[3] else {
            panic!("check emitted {out:?}")
        };
        let hz = |m: i64| 440.0 * 2f64.powf((m - 69) as f64 / 12.0);
        assert!((p1[2] - hz(26)).abs() < 0.01 && (p1[0] - 0.4).abs() < 1e-9 && p1[20] == -350.0);
        assert!((p2[2] - hz(40)).abs() < 0.01);
        assert!((p3[0] - 0.9).abs() < 1e-9 && p3[20] == -1200.0 && (p3[2] - hz(33)).abs() < 0.01);
        assert!((p4[2] - 440.0).abs() < 0.01, "check failed: {p4:?}");
    }

    /// Bad tokens warn (a `warn`-kinded line at the call site) and the
    /// run continues, a rest for the bad note, silence for a broken
    /// spec, pass-through for a bad transform arg.
    #[test]
    fn music_bad_input_warns_and_plays_silence() {
        let src = r##"
use game;
use music;
// the bad specs ride in bindings: a bad *literal* is a compile error
// now (see `bad_pattern_literals_are_compile_errors`), so the runtime
// path is what a computed string gets
let bad_score = "D1 .5 X9 .5";
let bad_pat = "[bd";
let bad_mask = "[x";
// "X9" isn't a note, it warns and rests; the D1s still schedule
let p = music::pattern(bad_score);
let a = p.haps.len() == 2 && p.haps[1].midi == -1 && p.haps[0].midi == 26;
// a structurally broken mini-notation warns and gives a silent cycle
let q = music::pat(bad_pat);
let b = q.period == 1.0 && q.haps.len() == 0;
// a bad spec on a transform warns and passes the pattern through
let c = music::pat("bd sd").mask(bad_mask).haps.len() == 2;
// `music::midi` of a bad name warns, gives the rest sentinel
let d = music::midi("h2") == -1;
// the builtin, a warn line out of userland
warn("top of the run");
// and the loop still reaches the end
if a && b && c && d { game::sfx([0.5, 0.1, 440.0]); }
game::quit();
"##;
        let mut g = Game::compile(src).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let out = fx_out(&mut g);
        let [GameOut::Sfx { params, .. }] = &out[..] else {
            panic!("the run must continue past the warns: {out:?}")
        };
        assert!(
            (params[2] - 440.0).abs() < 0.01,
            "a check failed: {params:?}"
        );
        let lines = g.take_lines();
        let warns = lines.iter().filter(|l| l.warn).count();
        assert!(
            warns >= 5,
            "pattern, pat, mask, midi, warn() must each warn once: {lines:?}"
        );
    }

    /// `Secs`/`Hz`/`St` slots are checked at the native boundary, a swapped
    /// or plain argument is a compile error, not a quiet mis-play.
    #[test]
    fn music_unit_args_are_checked() {
        let swapped = r##"
use music;
let B = music::adsr(2.0, 1.4, 0.001s, 0.2s, 1.0, 0.01s, 500Hz);
music::play_for(B, "C2", 0.5, 0.5s, 1200Hz);
"##;
        assert!(Game::compile(swapped).is_err(), "secs into the Hz slot");
        let plain = r##"
use music;
music::play_with(music::synth(2.0, 1.6, 0.005s, 0.25s, 0.2, 0.08s, 350Hz), "A1", 0.9, 1200.0);
"##;
        assert!(Game::compile(plain).is_err(), "a plain cutoff into Hz");
        let transpose = r##"
use music;
music::pat("c4").transpose(4.0);
"##;
        assert!(Game::compile(transpose).is_err(), "a plain shift into st");
        let ok = r##"
use game;
use music;
let B = music::adsr(2.0, 1.4, 0.001s, 0.2s, 1.0, 0.01s, 500Hz);
music::play_for(B, "C2", 0.5, 1200Hz, 0.5s);
music::pat("c4").transpose(12st);
music::play_for(B, "C2", 0.5, music::hz(69), 0.5s);
game::quit();
"##;
        Game::compile(ok)
            .unwrap()
            .feed_and_frame(Input::default(), vec![])
            .unwrap();
    }

    /// `Voice` is the table boundary: `sfx` emits it verbatim (the
    /// baked-in freq isn't rewritten), and the emitters refuse a raw
    /// float list, named slots or nothing.
    #[test]
    fn music_voice_is_the_table_boundary() {
        let src = r##"
use game;
use music;
let v = music::synth(1.0, 0.0, 0s, 0.08s, 1.0, 0.25s, 0Hz)
    .vol(0.5).jitter(0.1).freq(440Hz).slide(0.25);
music::sfx(v, 0.5);
game::quit();
"##;
        let mut g = Game::compile(src).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let out = fx_out(&mut g);
        let [GameOut::Sfx { params, room }] = &out[..] else {
            panic!("music::sfx must emit one Sfx: {out:?}")
        };
        assert_eq!(params.len(), 21);
        assert!((params[0] - 0.5).abs() < 1e-9 && (params[1] - 0.1).abs() < 1e-9);
        assert!((params[2] - 440.0).abs() < 1e-9 && (params[8] - 0.25).abs() < 1e-9);
        assert!((params[4] - 0.08).abs() < 1e-9 && (params[5] - 0.25).abs() < 1e-9);
        assert!(*room == 0.5);
        // a raw list is not a voice, rejected at compile, not coerced
        let list = r##"
use music;
music::sfx([0.5, 0.1, 440.0]);
"##;
        assert!(Game::compile(list).is_err(), "[float] is not a Voice");
        let list_play = r##"
use music;
music::play([0.5, 0.1, 440.0], 60);
"##;
        assert!(Game::compile(list_play).is_err(), "play takes a Voice");
        let bad_freq = r##"
use music;
music::synth(1.0, 0.0, 0s, 0.08s, 1.0, 0.25s, 0Hz).freq(440.0);
"##;
        assert!(Game::compile(bad_freq).is_err(), "freq takes Hz");
    }

    /// `music::pat` + the transform helpers, the strudel-shaped API a
    /// page's scheduler builds on.
    // r[verify music.nina-source]
    #[test]
    fn music_pattern_layer() {
        let src = r##"
use game;
use music;
let q = music::pat("<0 2 [4 6](3,4,2) 3*2>");
// 4-cycle period; 1 + 1 + 3 euclid + 2 fast = 7 haps
let a = q.period == 4.0 && q.haps.len() == 7 && q.haps[3].tok == "6" && q.haps[4].tok == "4";
// fire over a window crossing a period boundary, one bd due at 4.0
let k = music::pat("bd*2");
let due = k.fire(3.9, 4.1);
let b = due.len() == 1 && due[0].tok == "bd" && due[0].t == 4.0;
// mask `<x@3 ~>`: on for 3 cycles, off the 4th. 2 onsets × 3 on = 6
let m = k.mask("<x@3 ~>");
let c = m.period == 4.0 && m.haps.len() == 6;
// off: e4 plus a copy a quarter-cycle later up four semitones → gs4
let o = music::pat("e4").off(0.25, |p| p.transpose(4st));
let d = o.haps.len() == 2 && o.haps[1].tok == "gs4" && o.haps[1].t == 0.25;
// struct: `<a b>` values through `[~ x]*2`, onsets .25/.75/.125/.175…
let s = music::pat("<a b>").structure("[~ x]*2");
let e = s.period == 2.0 && s.haps.len() == 4 && s.haps[0].tok == "a" && s.haps[2].tok == "b";
let f = music::euclid(3, 8, 0).len() == 8;
let g2 = music::pat("2").transpose(4st).haps[0].tok == "6";
// every(2, f): x*4 over period 2, cycle-0 haps come from f(p) =
// p.late(-0.125) (its first onset wraps inside the cycle to 0.875),
// cycle-1 haps play p untouched
let ev = music::pat("x*4").every(2, |p| p.late(-0.125));
let h = ev.period == 2.0 && ev.haps.len() == 8 && ev.haps[0].t == 0.125 && ev.haps[3].t == 0.875 && ev.haps[4].t == 1.0 && ev.haps[7].t == 1.75;
// layer: [amt, offset] pairs, identity + a diatonic +2 a beat early
let ly = music::pat("eb4").layer([(0.0, 0.0), (2.0, -0.25)], "c:minor");
let i = ly.haps.len() == 2 && ly.haps[0].tok == "eb4" && ly.haps[1].tok == "g4";
// voicing: cm7 through the lefthand dictionary → 3 5 7 9 shape
let vc = music::pat("cm7").voicing("lefthand");
let cn = music::chord_notes("cm7", "lefthand");
let j = vc.haps[0].tok == "ds4 g4 as4 d5" && cn.len() == 4 && cn[0] == 63 && cn[3] == 74;
// delay: two echo taps at d and 2d
let dl = music::pat("hh").delay(0.25, 2);
let l = dl.len() == 2 && dl[0].haps[0].t == 0.25 && dl[1].haps[0].t == 0.5;
// scale: degree tokens → note names through the covering spec
let sc = music::pat("0 2").scale("c:minor");
let n2 = sc.haps[0].tok == "c4" && sc.haps[1].tok == "ds4";
// tag: merged-stream dispatch label, tok stays the payload verbatim
let tg = music::pat("bd").tag("s");
let o2 = tg.haps[0].tok == "bd" && tg.haps[0].tag == "s";
// when: the mask's first half-cycle takes f(p), c4→c5, e4 stays
let wn = music::pat("c4 e4").when(music::pat("x ~"), |p| p.transpose(12st));
let w2 = wn.haps.len() == 2 && wn.haps[0].tok == "c5" && wn.haps[0].midi == 72 && wn.haps[1].tok == "e4";
// sometimes_by: prob 0 keeps p, prob 1 is all f(p), deterministic
let s3 = music::pat("c4").sometimes_by(0.0, |p| p.transpose(12st)).haps[0].tok == "c4" &&
    music::pat("c4").sometimes_by(1.0, |p| p.transpose(12st)).haps[0].tok == "c5";
// jux = stack(p, f(p)); rev mirrors each onset inside the period
let rv = music::pat("c4 e4").rev();
let jx = music::pat("c4 e4").jux(|p| p.rev());
let r2 = rv.haps[0].tok == "e4" && rv.haps[1].tok == "c4" &&
    jx.haps.len() == 4 && jx.haps[0].tok == "c4" && jx.haps[1].tok == "e4" && jx.haps[2].t == 0.5;
// pattern() is a Pat in beats: rest steps fire as midi -1 haps and
// the combinators apply
let sc3 = music::pattern("E5 .25b R .25b D5 .5b");
let fd = sc3.fire(-0.001, 0.3);
let p3a = sc3.period == 1.0 && sc3.haps.len() == 3 && sc3.haps[0].midi == 76;
let p3b = fd.len() == 2 && fd[0].midi == 76 && fd[1].midi == -1;
let p3c = sc3.every(1, |p| p.transpose(-12st)).haps[0].midi == 64;
let p3 = p3a && p3b && p3c;
let ok = a && b && c && d && e && f && g2 && h && i && j && l && n2 && o2 && w2 && s3 && r2 && p3;
if ok { game::sfx([0.5, 0.1, 440.0]); }
if !a { game::sfx([1.0, 0.1, 110.0]); }
if !b { game::sfx([1.0, 0.1, 220.0]); }
if !c { game::sfx([1.0, 0.1, 330.0]); }
if !d { game::sfx([1.0, 0.1, 445.0]); }
if !e { game::sfx([1.0, 0.1, 550.0]); }
if !f { game::sfx([1.0, 0.1, 660.0]); }
if !g2 { game::sfx([1.0, 0.1, 770.0]); }
if !h { game::sfx([1.0, 0.1, ev.haps[0].t * 1000.0]); }
if !i { game::sfx([1.0, 0.1, 990.0]); }
if !j { game::sfx([1.0, 0.1, 1100.0]); }
if !l { game::sfx([1.0, 0.1, 1210.0]); }
if !n2 { game::sfx([1.0, 0.1, 1320.0]); }
if !o2 { game::sfx([1.0, 0.1, 1430.0]); }
if !w2 { game::sfx([1.0, 0.1, 1540.0]); }
if !s3 { game::sfx([1.0, 0.1, 1650.0]); }
if !r2 { game::sfx([1.0, 0.1, 1760.0]); }
if !p3a { game::sfx([1.0, 0.1, 1980.0]); }
else if !p3b { game::sfx([1.0, 0.1, 2090.0]); }
else if !p3c { game::sfx([1.0, 0.1, 2200.0]); }
else if !p3 { game::sfx([1.0, 0.1, 1870.0]); }
game::quit();
"##;
        let mut g = Game::compile(src).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let out = fx_out(&mut g);
        let [GameOut::Sfx { params, .. }] = &out[..] else {
            panic!("expected one check sfx, got {out:?}")
        };
        assert!(
            (params[2] - 440.0).abs() < 0.01,
            "a check failed: {params:?}"
        );
    }

    /// Native-side bounds: loops inside `#[native]` calls are invisible
    /// to the VM's op budget, so every merge/expand/fire carries its
    /// own ceiling. Past the cap the call warns and keeps the
    /// receiver, the page keeps playing, the tab doesn't wedge.
    #[test]
    fn music_pattern_bounds() {
        let src = r##"
use game;
use music;
// a hostile parse: nested * compounds past MAX_HAPS, `pat` warns and
// returns the 1-cycle silence
let huge = "x*1024*1024";
let bad = music::pat(huge);
let a = bad.period == 1.0 && bad.haps.len() == 0;
// fire over an absurd window: derived k range, not a condition loop,
// truncated at the push cap rather than scanning 2e6 empty cycles
let k = music::pat("bd*8");
let due = k.fire(-1000000.0, 1000000.0);
let b = due.len() == 16384 && due[0].t > -1000000.0;
// degenerate fire windows are silence, not hangs
let c = k.fire(5.0, 5.0).len() == 0 && music::pat("x").stretch(999999999.0).fire(0.0, 1.0).len() == 0;
// stretch clamps its factor, an inf period can't poison merges
let st = music::pat("bd").stretch(999999999.0);
let d = st.period <= 4096.0;
// delay taps clamp to 64
let dl = music::pat("hh").delay(0.25, 999999);
let e2 = dl.len() == 64;
// every: the merged 4096-cycle tile would emit >65536 haps, the
// merge errors and keeps the receiver, which still has 32 haps
let ev = music::pat("x*32").every(4096, |p| p);
let f2 = ev.haps.len() == 32;
// pattern() scores can't exceed the period/hap ceilings either
let long = "e5 99999b";
let sc = music::pattern(long);
let g2 = sc.period <= 4096.0;
// a sane pattern still fires normally, the bounds don't bite music
let ok_due = k.fire(0.0, 1.0);
let h2 = ok_due.len() == 8;
let ok = a && b && c && d && e2 && f2 && g2 && h2;
if ok { game::sfx([0.5, 0.1, 440.0]); }
if !a { game::sfx([1.0, 0.1, 110.0]); }
if !b { game::sfx([1.0, 0.1, 220.0]); }
if !c { game::sfx([1.0, 0.1, 330.0]); }
if !d { game::sfx([1.0, 0.1, 445.0]); }
if !e2 { game::sfx([1.0, 0.1, 550.0]); }
if !f2 { game::sfx([1.0, 0.1, 660.0]); }
if !g2 { game::sfx([1.0, 0.1, 770.0]); }
if !h2 { game::sfx([1.0, 0.1, 880.0]); }
game::quit();
"##;
        let mut g = Game::compile(src).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let out = fx_out(&mut g);
        let [GameOut::Sfx { params, .. }] = &out[..] else {
            panic!("expected one check sfx, got {out:?}")
        };
        assert!(
            (params[2] - 440.0).abs() < 0.01,
            "a bounds check failed: {params:?}"
        );
    }

    /// The strudel spelling: `note("c2, eb3 g3 [bb3 c4]").sound("piano")
    /// .slow("0.5,1,1.5")` — `note`/`s` are `Pat` constructors, `sound`
    /// tags the instrument, and a comma list of factors is a tempo canon.
    #[test]
    fn music_strudel_surface() {
        let src = r##"
use game;
use music;
use music::{note, s};
// the bare strudel line, `use music::{note, s}` lifts the constructors
let p = note("c2, eb3 g3 [bb3 c4]").sound("piano").slow("0.5,1,1.5");
// 5 source haps × (6 + 3 + 2) copies of the 0.5×/1×/1.5× lanes, over 3 cycles
let a = p.period == 3.0 && p.haps.len() == 55 && p.haps[0].tok == "c2";
let last = p.haps[p.haps.len() - 1];
let b = last.tok == "c4" && last.t > 2.9 && last.tag == "piano";
// s() is the same expansion named for samples; a sound spec that is a
// pattern cycles the instrument per onset
let q = s("bd sd").sound("<x y>");
let c = q.haps.len() == 4 && q.haps[0].tag == "x" && q.haps[2].tag == "y";
// "<…>" factors tile cycles, a×2 copy owns cycle 0, the ×1 copy owns 1
let w = music::pat("a").slow("<2 1>");
let d = w.period == 2.0 && w.haps.len() == 2 && w.haps[0].t == 0.0 && w.haps[1].t == 1.0;
// fast is slow with inverted factors. "2,4" stacks 2× and 4× copies
let f = music::pat("bd").fast("2,4");
let e = f.period == 1.0 && f.haps.len() == 6;
// slow(2) on a number is the same stretch as /2
let g = music::pat("a b").slow(2).period == 2.0;
let ok = a && b && c && d && e && g;
if ok { game::sfx([0.5, 0.1, 440.0]); }
if !a { game::sfx([1.0, 0.1, 110.0]); }
if !b { game::sfx([1.0, 0.1, 220.0]); }
if !c { game::sfx([1.0, 0.1, 330.0]); }
if !d { game::sfx([1.0, 0.1, 440.0]); }
if !e { game::sfx([1.0, 0.1, 550.0]); }
if !g { game::sfx([1.0, 0.1, 660.0]); }
game::quit();
"##;
        let mut g = Game::compile(src).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let out = fx_out(&mut g);
        let [GameOut::Sfx { params, .. }] = &out[..] else {
            panic!("expected one check sfx, got {out:?}")
        };
        assert!(
            (params[2] - 440.0).abs() < 0.01 && (params[0] - 0.5).abs() < 1e-9,
            "a check failed: {params:?}"
        );
    }

    /// The strudel workshop song:
    /// `setcpm(60)` then `note("c2 [eb3,g3]").add("<0 <1 -1>>").add("0,7")
    /// .color("<cyan <magenta yellow>>").adsr("[.1 0]:.2:[1 0]")
    /// .sound("gm_acoustic_bass").room(.5)`, add is an inner join
    /// (intersection), color/adsr/room land on hap fields, sound on tag.
    #[test]
    fn music_strudel_song() {
        let src = r##"
use game;
use music;
use music::{note};
let a = music::setcpm(60) == 1.0 && music::cpm() == 60.0;
let bass = note("c2 [eb3,g3]")
    .add("<0 <1 -1>>")
    .add("0,7")
    .color("<cyan <magenta yellow>>")
    .adsr("[.1 0]:.2:[1 0]")
    .sound("gm_acoustic_bass")
    .room(0.5);
// 3 note haps × 4 alt cycles × the 0/7 fifths stack = 24 over 4 cycles
let b = bass.period == 4.0 && bass.haps.len() == 24;
// cycle 0 onsets: c2 and its fifth; cycle 1 transposes +1; cycle 3 is -1
let c = bass.haps[0].tok == "c2" && bass.haps[1].tok == "g2";
let d = bass.haps[6].t == 1.0 && bass.haps[6].tok == "cs2" && bass.haps[7].tok == "gs2";
let e = bass.haps[18].t == 3.0 && bass.haps[18].tok == "b1" && bass.haps[19].tok == "fs2";
// adsr slots resolved per onset: the [.1 0] attack and [1 0] sustain
// alternate inside the cycle, the pickup chord decays away
let f = bass.haps[0].attack == 0.1s && bass.haps[0].sustain == 1.0 && bass.haps[2].attack == 0.0s && bass.haps[2].sustain == 0.0 && bass.haps[0].decay == 0.2s && bass.haps[0].release == 0.0s;
// color alternates 0,1,0,-1-style per cycle: cyan magenta cyan yellow
let g = bass.haps[0].col == "cyan" && bass.haps[6].col == "magenta" && bass.haps[18].col == "yellow";
// sound and room land on every hap
let h = bass.haps[0].tag == "gm_acoustic_bass" && bass.haps[0].room == 0.5;
// all 24 onsets fire inside the 4-cycle period (the t=4 wrap copy
// belongs to the next window, fire's bound is inclusive)
let i = bass.fire(-0.001, 3.999).len() == 24 && bass.fire(-0.001, 4.0).len() == 26;
// a numeric-token hap resolves through midi for the dispatcher
let j = music::midi(bass.haps[0].tok) == 36;
let ok = a && b && c && d && e && f && g && h && i && j;
if ok { game::sfx([0.5, 0.1, 440.0]); }
if !a { game::sfx([1.0, 0.1, 110.0]); }
if !b { game::sfx([1.0, 0.1, 220.0]); }
if !c { game::sfx([1.0, 0.1, 330.0]); }
if !d { game::sfx([1.0, 0.1, 445.0]); }
if !e { game::sfx([1.0, 0.1, 550.0]); }
if !f { game::sfx([1.0, 0.1, 660.0]); }
if !g { game::sfx([1.0, 0.1, 770.0]); }
if !h { game::sfx([1.0, 0.1, 880.0]); }
if !i { game::sfx([1.0, 0.1, 990.0]); }
if !j { game::sfx([1.0, 0.1, 1100.0]); }
game::quit();
"##;
        let mut g = Game::compile(src).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let out = fx_out(&mut g);
        let [GameOut::Sfx { params, .. }] = &out[..] else {
            panic!("expected one check sfx, got {out:?}")
        };
        assert!(
            (params[2] - 440.0).abs() < 0.01 && (params[0] - 0.5).abs() < 1e-9,
            "a check failed: {params:?}"
        );
    }

    /// The music pages are step sequencers. ~2s of input must emit a
    /// stream of `sfx`/`burst` events through `out`, not just prims.
    #[test]
    fn seeded_music_pages_schedule_fx() {
        let dir = crate::shipped::root();
        let (pages, _all) = crate::shipped::pages();
        for name in [
            "games/theme.lina",
            "games/techno.lina",
            "games/bassline.lina",
            "games/fur-elise.lina",
            "games/fur-elise-piano.lina",
            "games/caverave.lina",
            "games/echopiano.lina",
            "games/strudel-bass.lina",
            "story/adv-theme.lina",
        ] {
            let src = std::fs::read_to_string(dir.join(name)).unwrap();
            let src = crate::splice_includes(&src, |inc| {
                pages
                    .get(&inc.to_lowercase())
                    .and_then(|p| std::fs::read_to_string(p).ok())
            })
            .unwrap_or_else(|missing| panic!("{name}: missing includes {missing:?}"));
            let mut g = Game::compile(&src).unwrap();
            let mut outs = 0;
            for _ in 0..120 {
                g.feed_and_frame(
                    Input {
                        dt: 1.0 / 60.0,
                        ..Default::default()
                    },
                    vec![],
                )
                .unwrap_or_else(|e| panic!("{name}: {e}"));
                for o in g.take_out() {
                    outs += 1;
                    // a sustain slot with sustainVolume 0 is a click, not
                    // a note, zzfx defaults it to 1 only when the table
                    // is shorter than 18 slots
                    if let GameOut::Sfx { params, .. } = &o {
                        if params.len() > 17 {
                            assert!(
                                params[17] != 0.0,
                                "{name}: sfx {params:?} has sustainVolume 0"
                            );
                        }
                    }
                }
            }
            // the sparsest seeded page (adv-theme, an ambient page at a
            // beat per ~2s) emits ~3, the point is a live stream, not
            // density
            let min = if name.contains("adv-theme") { 0 } else { 5 };
            assert!(outs > min, "{name}: only {outs} fx in 2s");
        }
    }

    /// Scratch: dump every Sfx table a music page emits over ~19s, for
    /// offline rendering analysis. `DUMP_PAGE=fur-elise cargo test
    /// dump_sfx -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn dump_sfx() {
        let page = std::env::var("DUMP_PAGE").unwrap_or_else(|_| "theme".into());
        let dir = std::path::Path::new("../web/games");
        let src = std::fs::read_to_string(dir.join(format!("{page}.lina"))).unwrap();
        let src = crate::splice_includes(&src, crate::shipped::resolver()).unwrap();
        let mut g = Game::compile(&src).unwrap();
        let frames: u32 = std::env::var("DUMP_FRAMES")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(1140);
        for f in 0..frames {
            g.feed_and_frame(
                Input {
                    dt: 1.0 / 60.0,
                    ..Default::default()
                },
                vec![],
            )
            .unwrap();
            for o in g.take_out() {
                match o {
                    GameOut::Sfx { params, .. } => {
                        let row: Vec<String> = params.iter().map(|v| format!("{v:.4}")).collect();
                        println!("SFX {:.3} [{}]", f as f64 / 60.0, row.join(","));
                    }
                    GameOut::Sample {
                        name, rate, amp, ..
                    } => {
                        println!(
                            "SAMPLE {:.3} {name} rate={rate:.3} amp={amp:.2}",
                            f as f64 / 60.0
                        );
                    }
                    GameOut::SampleNote {
                        page, midi, amp, ..
                    } => {
                        println!(
                            "SAMPNOTE {:.3} {page} midi={midi} amp={amp:.2}",
                            f as f64 / 60.0
                        );
                    }
                    GameOut::Burst(_) => {}
                    GameOut::Link { page, .. } => println!("LINK {:.3} {page}", f as f64 / 60.0),
                    GameOut::Back => println!("BACK {:.3}", f as f64 / 60.0),
                    GameOut::RawKeys { on } => println!("RAWKEYS {:.3} {on}", f as f64 / 60.0),
                    GameOut::Achieve { name } => println!("ACHIEVE {:.3} {name}", f as f64 / 60.0),
                    GameOut::HapDue { .. } => {}
                    GameOut::Score { board, value } => {
                        println!("SCORE {:.3} {board} {value}", f as f64 / 60.0)
                    }
                    GameOut::Sponsor { secs, slot } => {
                        println!("SPONSOR {:.3} {secs}s {}", f as f64 / 60.0, slot.as_deref().unwrap_or(""))
                    }
                    GameOut::Say { text } => println!("SAY {:.3} {text}", f as f64 / 60.0),
                    GameOut::Command { id } => println!("COMMAND {:.3} {id}", f as f64 / 60.0),
                    GameOut::Press { key } => println!("PRESS {:.3} {key}", f as f64 / 60.0),
                    GameOut::Go { page } => println!("GO {:.3} {page}", f as f64 / 60.0),
                    GameOut::Focus { index } => println!("FOCUS {:.3} {index}", f as f64 / 60.0),
                    GameOut::Spot { card, sel } => {
                        println!(
                            "SPOT {:.3} {card} {}",
                            f as f64 / 60.0,
                            sel.as_deref().unwrap_or("")
                        )
                    }
                    GameOut::Insert { text } => println!("INSERT {:.3} {text}", f as f64 / 60.0),
                    GameOut::SetCard { index, text } => {
                        println!("SETCELL {:.3} {index} {text:?}", f as f64 / 60.0)
                    }
                    GameOut::Save { slot, text } => {
                        println!("SAVE {:.3} {slot} {text:?}", f as f64 / 60.0)
                    }
                    GameOut::SetConst { page, name, value } => {
                        println!("SETCONST {:.3} {page} {name} = {value}", f as f64 / 60.0)
                    }
                    GameOut::Portal {
                        name,
                        x,
                        y,
                        w,
                        h,
                        anchor,
                        mode,
                    } => println!(
                        "PORTAL {:.3} {name} @ {x},{y} {w}×{h} {anchor:?}/{mode:?}",
                        f as f64 / 60.0
                    ),
                    GameOut::Unportal { name } => {
                        println!("UNPORTAL {:.3} {name}", f as f64 / 60.0)
                    }
                    GameOut::Choices { labels } => {
                        println!("CHOICES {:.3} {}", f as f64 / 60.0, labels.join(", "))
                    }
                    GameOut::WantPages => println!("WANTPAGES {:.3}", f as f64 / 60.0),
                    GameOut::WantInk => println!("WANTINK {:.3}", f as f64 / 60.0),
                    GameOut::WantMic => println!("WANTMIC {:.3}", f as f64 / 60.0),
                    GameOut::WantMedia => println!("WANTMEDIA {:.3}", f as f64 / 60.0),
                    GameOut::WantPose => println!("WANTPOSE {:.3}", f as f64 / 60.0),
                    GameOut::WantTags => println!("WANTTAGS {:.3}", f as f64 / 60.0),
                    GameOut::WantMarkers => println!("WANTMARKERS {:.3}", f as f64 / 60.0),
                    GameOut::WantMidi => println!("WANTMIDI {:.3}", f as f64 / 60.0),
                    GameOut::MidiSend { port, bytes } => {
                        println!("MIDISEND {:.3} {port} {}b", f as f64 / 60.0, bytes.len())
                    }
                    GameOut::ReadPage { name } => {
                        println!("READPAGE {:.3} {name}", f as f64 / 60.0)
                    }
                    GameOut::ClearReads => println!("CLEARREADS {:.3}", f as f64 / 60.0),
                    GameOut::RequestRead { patterns } => {
                        println!("REQUESTREAD {:.3} {}", f as f64 / 60.0, patterns.join(", "))
                    }
                    GameOut::IoFetch { key, url } => {
                        println!("IOFETCH {:.3} {key} {url}", f as f64 / 60.0)
                    }
                    GameOut::IoWait { key, secs } => {
                        println!("IOWAIT {:.3} {key} {secs}", f as f64 / 60.0)
                    }
                    GameOut::IoClear { key } => {
                        println!("IOCLEAR {:.3} {key:?}", f as f64 / 60.0)
                    }
                    GameOut::JsCall {
                        key, card, func, ..
                    } => {
                        println!("JSCALL {:.3} {key} {card}.{func}", f as f64 / 60.0)
                    }
                    _ => {}
                }
            }
        }
    }

    /// `input().players[i]` is player i's surface and every `Ev` names
    /// which entry produced it; `player_count()` is the array's len.
    #[test]
    fn player_indexed_input_and_events() {
        let src = r##"
use game;
while !game::quitting() {
    let inp = game::input();
    let who = -1;
    for ev in game::events() {
        match ev {
            Ev::KeyDown { player } => { who = player; },
            _ => {}
        }
    }
    game::text(
        0.0px, 0.0px,
        f"{game::player_count()} {who} {inp.players[1].mouse_down}",
        10.0px, "#fff",
    );
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        let mut inp = Input::default();
        inp.players = vec![
            PlayerIn::default(),
            PlayerIn {
                mouse_down: true,
                ..Default::default()
            },
        ];
        let prims = g
            .feed_and_frame(
                inp,
                vec![Ev::KeyDown {
                    key: Key::A,
                    player: 1,
                }],
            )
            .unwrap();
        assert!(
            matches!(&prims[0], DrawPrim::Text { text, .. } if text == "2 1 true"),
            "{prims:?}"
        );
    }

    /// A `players`-less feed still reports one player, `players[0]` is
    /// synthesized from the top-level single-player fields.
    #[test]
    fn players_zero_synthesizes_from_top_level() {
        let src = r##"
use game;
while !game::quitting() {
    let inp = game::input();
    game::text(
        0.0px, 0.0px,
        f"{game::player_count()} {inp.players[0].mouse_down} {inp.players[0].local}",
        10.0px, "#fff",
    );
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        let (input, _) = input_from_json(&serde_json::json!({
            "mouseDown": true, "events": []
        }));
        let prims = g.feed_and_frame(input, vec![]).unwrap();
        assert!(
            matches!(&prims[0], DrawPrim::Text { text, .. } if text == "1 true true"),
            "{prims:?}"
        );
    }

    /// Env `fps` is the declared cadence `declared_fps` reports and
    /// `game::fps()` reads; `set_fps` overrides it at runtime and a
    /// nonpositive set falls back to the env's.
    #[test]
    fn declared_fps_env_and_override() {
        let src = r##"
use game;
while !game::quitting() {
    if game::input().held.contains(Key::A) { game::set_fps(30.0); }
    if game::input().held.contains(Key::B) { game::set_fps(0.0); }
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        assert_eq!(g.declared_fps(), 0.0);
        g.set_env(GameEnv {
            fps: Some(24.0),
            ..Default::default()
        });
        assert_eq!(g.declared_fps(), 24.0);
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        g.feed_and_frame(
            Input {
                held: vec![Key::A],
                ..Default::default()
            },
            vec![],
        )
        .unwrap();
        assert_eq!(g.declared_fps(), 30.0);
        g.feed_and_frame(
            Input {
                held: vec![Key::B],
                ..Default::default()
            },
            vec![],
        )
        .unwrap();
        assert_eq!(g.declared_fps(), 24.0);
    }

    /// A `set_fps` override rides the snap, a restore puts back the
    /// cadence in effect when the snapshot was taken.
    #[test]
    fn fps_survives_snapshot_restore() {
        let src = r##"
use game;
let once = false;
while !game::quitting() {
    if !once { game::set_fps(30.0); once = true; }
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert_eq!(g.declared_fps(), 30.0);
        let snap = g.snapshot().unwrap();
        g.vm.fixture::<GameIo>().fps.set(7.0);
        g.restore(&snap).unwrap();
        assert_eq!(g.declared_fps(), 30.0);
    }

    /// `game::pack()` reads the env's datapack back as scene values,
    /// dicts, arrays, ints, and is `null` with no pack attached.
    #[test]
    fn pack_reads_back_as_scene_values() {
        let src = r##"
use game;
while !game::quitting() {
    let p = game::pack();
    game::text(
        0.0px, 0.0px,
        f"{p["name"]!} {p["levels"]![1]["spawn"]!}",
        10.0px, "#fff",
    );
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src).unwrap();
        g.set_env(GameEnv {
            pack: Some(serde_json::json!({
                "name": "maze",
                "levels": [{"spawn": 0}, {"spawn": 3}],
            })),
            ..Default::default()
        });
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(
            matches!(&prims[0], DrawPrim::Text { text, .. } if text == "maze 3"),
            "{prims:?}"
        );

        let src2 = r##"
use game;
while !game::quitting() {
    game::text(0.0px, 0.0px, f"{game::pack() == null}", 10.0px, "#fff");
    game::yield_frame();
}
"##;
        let mut g = Game::compile(src2).unwrap();
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(
            matches!(&prims[0], DrawPrim::Text { text, .. } if text == "true"),
            "{prims:?}"
        );
    }

    /// No explicit loop, `init`/`tick`/`draw` fns get the canonical
    /// one synthesized: the world threads init → tick → draw per frame.
    #[test]
    fn entry_points_drive_the_frame() {
        let src = r##"
use game;
fn init() -> int { 0 }
fn tick(w, inp) -> int { w + 1 }
fn draw(w) { game::text(0.0px, 0.0px, f"frame {w}", 10.0px, "#fff"); }
"##;
        let mut g = Game::compile(src).unwrap();
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(
            matches!(&prims[0], DrawPrim::Text { text, .. } if text == "frame 1"),
            "{prims:?}"
        );
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(
            matches!(&prims[0], DrawPrim::Text { text, .. } if text == "frame 2"),
            "{prims:?}"
        );
        assert!(!g.finished);
    }

    /// A comment or a string that names `yield_frame` is not a loop: the
    /// driver decision reads the inferred effects, not the text. Before
    /// the manifest a text search skipped the driver and the page drew
    /// nothing.
    // r[verify page.manifest.yields]
    #[test]
    fn entry_points_ignore_a_comment_naming_yield_frame() {
        let src = r##"
use game;
// no need to call game::yield_frame() here, the host loops for us
let note = "yield_frame";
fn init() -> int { 0 }
fn tick(w, inp) -> int { w + 1 }
fn draw(w) { game::text(0.0px, 0.0px, f"frame {w}", 10.0px, "#fff"); }
"##;
        let mut g = Game::compile(src).unwrap();
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(
            matches!(prims.first(), Some(DrawPrim::Text { text, .. }) if text == "frame 1"),
            "{prims:?}"
        );
    }

    /// With no `draw` fn the built-in `game::draw` scene walk paints
    /// the world, a data-only program still renders.
    #[test]
    fn entry_points_implicit_draw() {
        let src = r##"
use game;
enum Img {
    Rect { x: float, y: float, w: float, h: float, fill: str, stroke: str, stroke_w: float },
}
fn init() -> [Img] {
    [Img::Rect { x = 5.0, y = 6.0, w = 10.0, h = 11.0,
                 fill = "#123456", stroke = "", stroke_w = 0.0 }]
}
"##;
        let mut g = Game::compile(src).unwrap();
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(
            matches!(&prims[0], DrawPrim::Rect { x, y, .. } if *x == 5.0 && *y == 6.0),
            "{prims:?}"
        );
    }

    /// `update` is `tick`'s alias; a splice that can't compile (typed
    /// `tick(w: W)` but no `init` to seed a `W`) falls back to the plain
    /// program rather than failing the compile.
    #[test]
    fn entry_points_update_alias_and_splice_fallback() {
        let src = r##"
use game;
fn init() -> int { 0 }
fn update(w) -> int { w + 2 }
fn draw(w) { game::text(0.0px, 0.0px, f"{w}", 10.0px, "#fff"); }
"##;
        let mut g = Game::compile(src).unwrap();
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(
            matches!(&prims[0], DrawPrim::Text { text, .. } if text == "2"),
            "{prims:?}"
        );

        let typed = r##"
use game;
struct W { n: int }
fn tick(w: W) -> int { w.n }
"##;
        let mut g = Game::compile(typed).unwrap();
        // `__w` unifies to `W` through `tick(__w)`, but the `int` return
        // can't flow back into it, splice fails, plain program runs out
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(g.finished);
    }

    /// The checked spelling: a world `impl Game for W` gets the loop on
    /// its pact members — `init` seeds, `tick` steps, `update`/`paint`
    /// answer from the pact's defaults. `use "img"` is spliced the way
    /// the app splices it.
    #[test]
    fn game_pact_drives_the_frame() {
        let own = r##"
use game;
use "img";
struct W { n: int }
impl Draw for W {
    fn draw(self) -> [Img] {
        [Img::Text { x = 0.0px, y = 0.0px, text = f"frame {self.n}", size = 10.0px, fill = "#fff" }]
    }
}
impl Game for W {
    fn tick(self, _inp: Input, _evs: [Ev]) -> Self { W { n = self.n + 1 } }
}
fn init() -> W { W { n = 0 } }
"##;
        let src = crate::splice_includes(own, crate::shipped::resolver()).unwrap();
        let mut g = Game::compile(&src).unwrap();
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(
            matches!(&prims[0], DrawPrim::Text { text, .. } if text == "frame 1"),
            "{prims:?}"
        );
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(
            matches!(&prims[0], DrawPrim::Text { text, .. } if text == "frame 2"),
            "{prims:?}"
        );
        assert!(!g.finished);
    }

    /// The frame loop calls through the `Game` pact: a type's own `tick`
    /// beside its impl (any signature) never stands in for the pact's.
    // r[verify page.host-pacts.dispatch]
    #[test]
    fn game_loop_calls_through_the_pact() {
        let own = r##"
use game;
use "img";
struct W { n: int }
impl W {
    fn tick(self) -> int { 99 }
}
impl Draw for W {
    fn draw(self) -> [Img] {
        [Img::Text { x = 0.0px, y = 0.0px, text = f"frame {self.n}", size = 10.0px, fill = "#fff" }]
    }
}
impl Game for W {
    fn tick(self, _inp: Input, _evs: [Ev]) -> Self { W { n = self.n + 1 } }
}
fn init() -> W { W { n = 0 } }
"##;
        let src = crate::splice_includes(own, crate::shipped::resolver()).unwrap();
        let mut g = Game::compile(&src).unwrap_or_else(|e| panic!("{e}"));
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        assert!(matches!(&prims[0], DrawPrim::Text { text, .. } if text == "frame 1"), "{prims:?}");
    }

    /// A `Game` impl's `paint`/`update` win over their defaults, and
    /// `impl Game` wins over same-named free fns: pact membership is
    /// the opt-in, the magic names stay untouched.
    #[test]
    fn game_pact_overrides_and_beats_free_fns() {
        let own = r##"
use game;
use "img";
struct W { n: int }
impl Draw for W {
    fn draw(self) -> [Img] {
        [Img::Text { x = 0.0px, y = 0.0px, text = f"drawn {self.n}", size = 10.0px, fill = "#fff" }]
    }
}
impl Game for W {
    fn tick(self, _inp: Input, _evs: [Ev]) -> Self { W { n = self.n + 1 } }
    fn update(self, _dt: s) -> Self { W { n = self.n + 10 } }
    fn paint(self) { game::text(0.0px, 0.0px, f"painted {self.n}", 10.0px, "#fff"); }
}
fn init() -> W { W { n = 0 } }
// Same-named free fns a `use "img"` page may still carry — the pact
// is the checked opt-in, these must not be driven.
fn tick(w: W, inp: Input, evs: [Ev]) -> W { W { n = w.n + 100 } }
fn draw(w: W) { game::text(0.0px, 0.0px, "free draw", 10.0px, "#fff"); }
"##;
        let src = crate::splice_includes(own, crate::shipped::resolver()).unwrap();
        let mut g = Game::compile(&src).unwrap();
        let prims = g.feed_and_frame(Input::default(), vec![]).unwrap();
        // pact `tick` (+1) then `update` (+10) ran, `paint` rendered,
        // not the free `tick` (+100) or free `draw`.
        assert!(
            matches!(&prims[0], DrawPrim::Text { text, .. } if text == "painted 11"),
            "{prims:?}"
        );
    }

    /// The point of the checked spelling: a member that doesn't answer
    /// the pact's signature is a compile error, not a silently-wrong
    /// frame. A world that skips the required `Draw` impl errors too.
    #[test]
    fn game_pact_wrong_signature_fails() {
        let own = r##"
use game;
use "img";
struct W { n: int }
impl Draw for W {
    fn draw(self) -> [Img] { [] }
}
impl Game for W {
    fn tick(self) -> Self { self }
}
fn init() -> W { W { n = 0 } }
"##;
        let src = crate::splice_includes(own, crate::shipped::resolver()).unwrap();
        assert!(Game::compile(&src).is_err());

        let no_draw = r##"
use game;
use "img";
struct W { n: int }
impl Game for W {
    fn tick(self, _inp: Input, _evs: [Ev]) -> Self { self }
}
fn init() -> W { W { n = 0 } }
"##;
        let src = crate::splice_includes(no_draw, crate::shipped::resolver()).unwrap();
        assert!(Game::compile(&src).is_err());
    }
}

// ---------------------------------------------------------------------------
// host JSON, the `gameFrameAt` wire shape, shared by `literate-wasm` (the
// VM session) and `meridian-wasm` (the transpiled page) so both answer the
// same contract.
// ---------------------------------------------------------------------------

/// `{"held", "mouseX", "mouseY", "mouseDown", "dt", "host", "pads",
/// "touches", "players", "events"}` → `(Input, Ev[])`. `dt` is a
/// duration: a number is seconds, `"<n><unit>"` (`"16.7ms"`, `"0.5s"`,
/// `"1min"`) parses through [`dur_secs`]. Unknown event kinds drop
/// silently, the frame loop forwards whatever the browser gave it.
/// What re-running a recorded session emitted: each `achieve` and
/// `score` with the 0-based frame it fired on. The verifier side of a
/// trophy claim, the code, the env and every fed frame's input (frame
/// 0 carries the seed) replayed the way `gameFrameAt` feeds them.
#[derive(Debug, Default, Clone, PartialEq, serde::Serialize)]
pub struct Replayed {
    pub achieved: Vec<(String, u64)>,
    pub scores: Vec<(String, f64, u64)>,
    /// Frames actually run (a fault or the program's end stops early).
    pub frames: u64,
    pub finished: bool,
    pub error: Option<String>,
}

/// Replay `frames` (each a `gameFrameAt` input object) against `source`
/// from a fresh session. Deterministic: the VM's only entropy is the
/// seeded stream, and frame 0's `seed` pins it. A `chan` program reads
/// the page's wire too, which a tape doesn't carry, it won't replay.
pub fn replay_claims(
    source: &str,
    env: Option<GameEnv>,
    frames: &[serde_json::Value],
) -> Result<Replayed, String> {
    let mut game = Game::compile(source)?;
    if let Some(env) = env {
        game.set_env(env);
    }
    let mut r = Replayed::default();
    for (i, v) in frames.iter().enumerate() {
        if game.finished {
            break;
        }
        if let Some(s) = v["seed"].as_u64() {
            game.set_rng_seed(s);
        }
        let (input, events) = input_from_json(v);
        let res = game.feed_and_frame(input, events);
        for o in game.take_out() {
            match o {
                GameOut::Achieve { name } => r.achieved.push((name, i as u64)),
                GameOut::Score { board, value } => r.scores.push((board, value, i as u64)),
                _ => {}
            }
        }
        game.take_lines();
        r.frames = i as u64 + 1;
        if let Err(e) = res {
            r.error = Some(e);
            break;
        }
    }
    r.finished = game.finished;
    Ok(r)
}

/// A `dt`-style duration on the JSON wire → [`Secs`]. A number is
/// **seconds** (the shape `input_to_json` emitted before the field
/// carried a unit, still what a tape's f64 column stores); a string
/// is a Mimas-style duration literal `"<num><unit>"` — `ns`, `us`,
/// `ms`, `s`, `min` — or a bare numeric string read as seconds, so a
/// hand-authored frame can write `"16.7ms"` instead of guessing the
/// unit of `0.0167`.
pub fn dur_secs(v: &serde_json::Value) -> Option<Secs> {
    if let Some(n) = v.as_f64() {
        return Some(Secs(n));
    }
    let s = v.as_str()?.trim();
    if let Ok(n) = s.parse::<f64>() {
        return Some(Secs(n));
    }
    // Suffixes that end in "s" before the bare "s", "min" first.
    for (suffix, scale) in [
        ("min", 60.0),
        ("ns", 1e-9),
        ("us", 1e-6),
        ("ms", 1e-3),
        ("s", 1.0),
    ] {
        if let Some(num) = s.strip_suffix(suffix) {
            return num.trim().parse::<f64>().ok().map(|n| Secs(n * scale));
        }
    }
    None
}

/// Serde form of [`dur_secs`] for spec fields
/// (`#[serde(deserialize_with)]`): `0.0167` or `"16.7ms"` both land
/// as [`Secs`].
pub fn de_dur<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Secs, D::Error> {
    let v = <serde_json::Value as serde::Deserialize>::deserialize(d)?;
    dur_secs(&v).ok_or_else(|| {
        serde::de::Error::custom("expected a duration: seconds, or \"<n><unit>\" (ns/us/ms/s/min)")
    })
}

/// Serialize partner of [`de_dur`]: a [`Secs`] field echoes as
/// `"<x>s"`, so a spec read back stays unit-described.
pub fn se_dur<S: serde::Serializer>(v: &Secs, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&format!("{}s", v.0))
}

pub fn input_from_json(v: &serde_json::Value) -> (Input, Vec<Ev>) {
    let input = Input {
        held: v["held"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|k| k.as_str().map(Key::from_dom))
                    .collect()
            })
            .unwrap_or_default(),
        mouse_x: v["mouseX"].as_f64().unwrap_or(0.0),
        mouse_y: v["mouseY"].as_f64().unwrap_or(0.0),
        mouse_down: v["mouseDown"].as_bool().unwrap_or(false),
        // r[impl game.input.pointer-lock]
        dx: v["mouseDX"].as_f64().unwrap_or(0.0),
        dy: v["mouseDY"].as_f64().unwrap_or(0.0),
        locked: v["pointerLocked"].as_bool().unwrap_or(false),
        dt: dur_secs(&v["dt"]).map_or(0.0, |s| s.0),
        // Live chrome snapshot for `host::*` queries, absent for
        // sessions the host doesn't narrate to.
        host: HostState {
            page: v["host"]["page"].as_str().unwrap_or("").to_string(),
            mode: v["host"]["mode"].as_str().unwrap_or("").to_string(),
            cards: v["host"]["cards"].as_i64().unwrap_or(0),
            focused: v["host"]["focused"].as_i64().unwrap_or(-1),
            game_on: v["host"]["gameOn"].as_bool().unwrap_or(false),
            view_w: v["host"]["viewW"].as_f64().unwrap_or(0.0),
            view_h: v["host"]["viewH"].as_f64().unwrap_or(0.0),
            plane_cx: v["host"]["planeCx"].as_f64().unwrap_or(0.0),
            plane_cy: v["host"]["planeCy"].as_f64().unwrap_or(0.0),
            bot_x: v["host"]["botX"].as_f64().unwrap_or(0.0),
            bot_y: v["host"]["botY"].as_f64().unwrap_or(0.0),
            pages: v["host"]["pages"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|p| p.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default(),
            text_metrics: v["host"]["textMetrics"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|m| TextMetric {
                            text: m["text"].as_str().unwrap_or("").to_string(),
                            size: m["size"].as_f64().unwrap_or(0.0),
                            family: m["family"].as_str().unwrap_or("").to_string(),
                            weight: m["weight"].as_i64().unwrap_or(400),
                            stretch: m["stretch"].as_f64().unwrap_or(100.0),
                            width: m["width"].as_f64().unwrap_or(0.0),
                        })
                        .filter(|m| m.width.is_finite() && m.width >= 0.0)
                        .collect()
                })
                .unwrap_or_default(),
            reads: v["host"]["reads"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|r| ReadReply {
                            name: r["name"].as_str().unwrap_or("").to_string(),
                            src: r["src"].as_str().unwrap_or("").to_string(),
                            found: r["found"].as_bool().unwrap_or(false),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            // r[impl game.io]
            ios: v["host"]["ios"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|r| IoReply {
                            key: r["key"].as_str().unwrap_or("").to_string(),
                            kind: r["kind"].as_str().unwrap_or("").to_string(),
                            ok: r["ok"].as_bool().unwrap_or(false),
                            status: r["status"].as_i64().unwrap_or(0),
                            body: r["body"].as_str().unwrap_or("").to_string(),
                            error: r["error"].as_str().unwrap_or("").to_string(),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            ink: v["host"]["ink"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|s| InkStroke {
                            id: s["id"].as_str().unwrap_or("").to_string(),
                            xs: s["xs"]
                                .as_array()
                                .map(|xs| xs.iter().filter_map(|x| x.as_f64()).collect())
                                .unwrap_or_default(),
                            ys: s["ys"]
                                .as_array()
                                .map(|ys| ys.iter().filter_map(|y| y.as_f64()).collect())
                                .unwrap_or_default(),
                            color: s["color"].as_str().unwrap_or("").to_string(),
                            size: s["size"].as_f64().unwrap_or(0.0),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            // r[impl game.mic.frame]
            mic: Mic {
                hz: v["host"]["mic"]["hz"].as_f64().unwrap_or(0.0),
                level: v["host"]["mic"]["level"].as_f64().unwrap_or(0.0),
                on: v["host"]["mic"]["on"].as_bool().unwrap_or(false),
                // r[impl game.mic.peak]
                peak: v["host"]["mic"]["peak"].as_f64().unwrap_or(0.0),
                click: v["host"]["mic"]["click"].as_f64().unwrap_or(0.0),
            },
            // r[impl game.tags.frame]
            tags: Tags::from_json(&v["host"]["tags"]),
            // r[impl game.pose.frame]
            pose: Skeleton::from_json(&v["host"]["pose"]),
            markers: serde_json::from_value(v["host"]["markers"].clone()).unwrap_or_default(),
            // r[impl device.midi.state]
            midi: MidiState {
                supported: v["host"]["midi"]["supported"].as_bool().unwrap_or(false),
                access: v["host"]["midi"]["access"].as_str().unwrap_or("off").to_string(),
                error: v["host"]["midi"]["error"].as_str().unwrap_or("").to_string(),
                ports: v["host"]["midi"]["ports"]
                    .as_array()
                    .map(|a| a.iter().map(|p| MidiPort {
                        key: p["key"].as_str().unwrap_or("").to_string(),
                        id: p["id"].as_str().unwrap_or("").to_string(),
                        name: p["name"].as_str().unwrap_or("").to_string(),
                        manufacturer: p["manufacturer"].as_str().unwrap_or("").to_string(),
                        direction: p["direction"].as_str().unwrap_or("").to_string(),
                        state: p["state"].as_str().unwrap_or("").to_string(),
                        connected: p["connected"].as_bool().unwrap_or(false),
                        granted: p["granted"].as_bool().unwrap_or(false),
                        health: p["health"].as_str().unwrap_or("").to_string(),
                    }).collect())
                    .unwrap_or_default(),
            },
            // r[impl device.paperbot.state]
            paperbot: PaperbotState {
                supported: v["host"]["paperbot"]["supported"].as_bool().unwrap_or(false),
                access: v["host"]["paperbot"]["access"].as_str().unwrap_or("off").to_string(),
                error: v["host"]["paperbot"]["error"].as_str().unwrap_or("").to_string(),
                url: v["host"]["paperbot"]["url"].as_str().unwrap_or("").to_string(),
                granted: v["host"]["paperbot"]["granted"].as_bool().unwrap_or(false),
                connected: v["host"]["paperbot"]["connected"].as_bool().unwrap_or(false),
                writer: v["host"]["paperbot"]["writer"].as_str().unwrap_or("").to_string(),
                owner: v["host"]["paperbot"]["owner"].as_str().unwrap_or("").to_string(),
                lease: v["host"]["paperbot"]["lease"].as_i64().unwrap_or(0),
                lease_ttl: v["host"]["paperbot"]["lease_ttl"].as_f64().unwrap_or(1000.0),
                lease_age: v["host"]["paperbot"]["lease_age"].as_f64().unwrap_or(-1.0),
                heartbeat_age: v["host"]["paperbot"]["heartbeat_age"].as_f64().unwrap_or(-1.0),
                estop: v["host"]["paperbot"]["estop"].as_bool().unwrap_or(false),
                actuator: v["host"]["paperbot"]["actuator"].as_str().unwrap_or("x").to_string(),
                x: v["host"]["paperbot"]["x"].as_f64().unwrap_or(0.5),
                v: v["host"]["paperbot"]["v"].as_f64().unwrap_or(0.0),
                state_age: v["host"]["paperbot"]["state_age"].as_f64().unwrap_or(-1.0),
                obs_seq: v["host"]["paperbot"]["obs_seq"].as_i64().unwrap_or(0),
                obs_id: v["host"]["paperbot"]["obs_id"].as_str().unwrap_or("").to_string(),
                obs_captured: v["host"]["paperbot"]["obs_captured"].as_f64().unwrap_or(0.0),
                obs_value: v["host"]["paperbot"]["obs_value"].as_f64().unwrap_or(0.5),
                obs_confidence: v["host"]["paperbot"]["obs_confidence"].as_f64().unwrap_or(0.0),
                obs_age: v["host"]["paperbot"]["obs_age"].as_f64().unwrap_or(-1.0),
                ack_seq: v["host"]["paperbot"]["ack_seq"].as_i64().unwrap_or(0),
                ack_accepted: v["host"]["paperbot"]["ack_accepted"].as_bool().unwrap_or(false),
                ack_reason: v["host"]["paperbot"]["ack_reason"].as_str().unwrap_or("").to_string(),
                ack_rtt: v["host"]["paperbot"]["ack_rtt"].as_f64().unwrap_or(-1.0),
                ack_age: v["host"]["paperbot"]["ack_age"].as_f64().unwrap_or(-1.0),
                journal: v["host"]["paperbot"]["journal"].as_str().unwrap_or("").to_string(),
            },
            // r[impl game.media.frame]
            media: v["host"]["media"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|m| Media {
                            card: m["card"].as_str().unwrap_or("").to_string(),
                            t: m["t"].as_f64().unwrap_or(0.0),
                            dur: m["dur"].as_f64().unwrap_or(0.0),
                            playing: m["playing"].as_bool().unwrap_or(false),
                        })
                        .collect()
                })
                .unwrap_or_default(),
        },
        pads: v["pads"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|p| Pad {
                        lx: p["lx"].as_f64().unwrap_or(0.0),
                        ly: p["ly"].as_f64().unwrap_or(0.0),
                        rx: p["rx"].as_f64().unwrap_or(0.0),
                        ry: p["ry"].as_f64().unwrap_or(0.0),
                        lt: p["lt"].as_f64().unwrap_or(0.0),
                        rt: p["rt"].as_f64().unwrap_or(0.0),
                        buttons: p["buttons"]
                            .as_array()
                            .map(|b| {
                                b.iter()
                                    .filter_map(|k| k.as_str().map(String::from))
                                    .collect()
                            })
                            .unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        touches: v["touches"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|t| Touch {
                        id: t["id"].as_i64().unwrap_or(0),
                        x: t["x"].as_f64().unwrap_or(0.0),
                        y: t["y"].as_f64().unwrap_or(0.0),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        players: player_ins(v),
    };
    let events = evs_from_json(v);
    (input, events)
}

/// The `"events"` array — `[{"kind": "key_down"|"key_up"|"mouse_move"|
/// "mouse_down"|"mouse_up"|"wheel"|"js_note", "player", …}]`. Unknown
/// kinds drop silently. Shared by `input_from_json` and the rollback
/// wire.
pub fn evs_from_json(v: &serde_json::Value) -> Vec<Ev> {
    v["events"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    let f = |k: &str| e[k].as_str().unwrap_or("").to_string();
                    let (x, y) = (
                        e["x"].as_f64().unwrap_or(0.0),
                        e["y"].as_f64().unwrap_or(0.0),
                    );
                    let player = e["player"].as_i64().unwrap_or(0);
                    match e["kind"].as_str()? {
                        "key_down" => Some(Ev::KeyDown {
                            key: Key::from_dom(&f("key")),
                            player,
                        }),
                        "key_up" => Some(Ev::KeyUp {
                            key: Key::from_dom(&f("key")),
                            player,
                        }),
                        "mouse_move" => Some(Ev::MouseMove { x, y, player }),
                        "mouse_down" => Some(Ev::MouseDown {
                            x,
                            y,
                            button: f("button"),
                            player,
                        }),
                        "mouse_up" => Some(Ev::MouseUp {
                            x,
                            y,
                            button: f("button"),
                            player,
                        }),
                        "wheel" => Some(Ev::Wheel {
                            x,
                            y,
                            dx: e["dx"].as_f64().unwrap_or(0.0),
                            dy: e["dy"].as_f64().unwrap_or(0.0),
                            player,
                        }),
                        "js_note" => Some(Ev::JsNote {
                            card: f("card"),
                            name: f("name"),
                            text: f("text"),
                            player,
                        }),
                        "midi" => Some(Ev::Midi {
                            port: f("port"),
                            bytes: e["bytes"].as_array().map(|a| a.iter().filter_map(|b| b.as_i64()).collect()).unwrap_or_default(),
                            at: e["at"].as_f64().unwrap_or(0.0),
                            player,
                        }),
                        _ => None,
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// One `{"held","mouseX","mouseY","mouseDown","touches","local"}`
/// player surface, `players[i]`'s element shape. `i` only supplies
/// the `local` default (index 0 when the flag's absent).
pub fn player_in_from_json(p: &serde_json::Value, i: usize) -> PlayerIn {
    PlayerIn {
        held: p["held"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|k| k.as_str().map(Key::from_dom))
                    .collect()
            })
            .unwrap_or_default(),
        mouse_x: p["mouseX"].as_f64().unwrap_or(0.0),
        mouse_y: p["mouseY"].as_f64().unwrap_or(0.0),
        mouse_down: p["mouseDown"].as_bool().unwrap_or(false),
        touches: p["touches"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|t| Touch {
                        id: t["id"].as_i64().unwrap_or(0),
                        x: t["x"].as_f64().unwrap_or(0.0),
                        y: t["y"].as_f64().unwrap_or(0.0),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        local: p["local"].as_bool().unwrap_or(i == 0),
    }
}

/// The `"players"` array, each entry a `{held, mouseX, mouseY,
/// mouseDown, touches, local}` player surface. When absent, player 0 is
/// synthesized from the frame's top-level device fields, so
/// `input().players[0]` always exists on a fed frame and old
/// `players`-less tapes keep working.
fn player_ins(v: &serde_json::Value) -> Vec<PlayerIn> {
    match v["players"].as_array() {
        Some(a) => a
            .iter()
            .enumerate()
            .map(|(i, p)| player_in_from_json(p, i))
            .collect(),
        None => vec![player_in_from_json(v, 0)],
    }
}

/// One `Ev` on the wire, the `events[]` element shape
/// `evs_from_json` reads.
pub fn ev_to_json(e: &Ev) -> serde_json::Value {
    use serde_json::json;
    match e {
        Ev::KeyDown { key, player } => {
            json!({"kind": "key_down", "key": key, "player": player})
        }
        Ev::KeyUp { key, player } => {
            json!({"kind": "key_up", "key": key, "player": player})
        }
        Ev::MouseMove { x, y, player } => {
            json!({"kind": "mouse_move", "x": x, "y": y, "player": player})
        }
        Ev::MouseDown {
            x,
            y,
            button,
            player,
        } => {
            json!({"kind": "mouse_down", "x": x, "y": y, "button": button, "player": player})
        }
        Ev::MouseUp {
            x,
            y,
            button,
            player,
        } => {
            json!({"kind": "mouse_up", "x": x, "y": y, "button": button, "player": player})
        }
        Ev::Wheel {
            x,
            y,
            dx,
            dy,
            player,
        } => {
            json!({"kind": "wheel", "x": x, "y": y, "dx": dx, "dy": dy, "player": player})
        }
        Ev::JsNote {
            card,
            name,
            text,
            player,
        } => {
            json!({"kind": "js_note", "card": card, "name": name, "text": text, "player": player})
        }
        Ev::Midi {
            port,
            bytes,
            at,
            player,
        } => {
            json!({"kind": "midi", "port": port, "bytes": bytes, "at": at, "player": player})
        }
    }
}

/// One `players[i]` element on the wire, `player_in_from_json`'s
/// inverse.
pub fn player_in_to_json(p: &PlayerIn) -> serde_json::Value {
    use serde_json::json;
    json!({
        "held": p.held,
        "mouseX": p.mouse_x, "mouseY": p.mouse_y,
        "mouseDown": p.mouse_down, "local": p.local,
        "touches": p.touches.iter().map(|t| json!({
            "id": t.id, "x": t.x, "y": t.y,
        })).collect::<Vec<_>>(),
    })
}

/// Inverse of [`input_from_json`], the `gameFrame` `input_json` shape
/// (`held`/`mouseX`/`events[].kind`) a tape card or a fuzz driver
/// records. Round-trips through `input_from_json` exactly.
pub fn input_to_json(input: &Input, events: &[Ev]) -> serde_json::Value {
    use serde_json::json;
    json!({
        "held": input.held,
        "mouseX": input.mouse_x,
        "mouseY": input.mouse_y,
        "mouseDown": input.mouse_down,
        // Emitted with its unit so a reader doesn't have to guess the
        // scale of a bare `0.0167`; `dur_secs` round-trips it exactly.
        "dt": format!("{}s", input.dt),
        "pads": input.pads.iter().map(|p| json!({
            "lx": p.lx, "ly": p.ly, "rx": p.rx, "ry": p.ry,
            "lt": p.lt, "rt": p.rt, "buttons": p.buttons,
        })).collect::<Vec<_>>(),
        "touches": input.touches.iter().map(|t| json!({
            "id": t.id, "x": t.x, "y": t.y,
        })).collect::<Vec<_>>(),
        "players": input.players.iter().map(player_in_to_json).collect::<Vec<_>>(),
        "host": {
            "page": input.host.page, "mode": input.host.mode,
            "cards": input.host.cards, "focused": input.host.focused,
            "gameOn": input.host.game_on,
            "viewW": input.host.view_w, "viewH": input.host.view_h,
            "pages": input.host.pages,
            "textMetrics": input.host.text_metrics.iter().map(|m| json!({
                "text": m.text, "size": m.size, "family": m.family,
                "weight": m.weight, "stretch": m.stretch, "width": m.width,
            })).collect::<Vec<_>>(),
            "reads": input.host.reads.iter().map(|r| json!({
                "name": r.name, "src": r.src, "found": r.found,
            })).collect::<Vec<_>>(),
        },
        "events": events.iter().map(ev_to_json).collect::<Vec<_>>(),
    })
}

/// One `GameOut` as the JSON `gameFrame`'s `out` array carries.
pub fn out_json(o: &GameOut) -> serde_json::Value {
    use serde_json::json;
    match o {
        GameOut::Sfx { params, room } => {
            json!({"kind": "sfx", "params": params, "world": room})
        }
        GameOut::Sample {
            name,
            rate,
            amp,
            room,
        } => {
            json!({"kind": "sample", "name": name, "rate": rate, "amp": amp, "world": room})
        }
                GameOut::SampleNote {
            page,
            midi,
            amp,
            room,
        } => {
            json!({"kind": "sample_note", "page": page, "midi": midi, "amp": amp, "world": room})
        }
        GameOut::Burst(b) => json!({
            "kind": "burst", "x": b.x, "y": b.y, "count": b.count,
            "speed": b.speed, "size": b.size, "life": b.life,
            "gravity": b.gravity, "colors": b.colors,
        }),
        GameOut::Link { page, ctx } => {
            json!({"kind": "link", "page": page, "ctx": ctx})
        }
        GameOut::Back => json!({"kind": "back"}),
        GameOut::RawKeys { on } => json!({"kind": "raw_keys", "on": on}),
        GameOut::PointerLock { on } => json!({"kind": "pointer_lock", "on": on}),
        GameOut::ScenePose { pose } => json!({"kind": "scene_pose", "pose": pose}),
        GameOut::Achieve { name } => json!({"kind": "achieve", "name": name}),
        GameOut::Score { board, value } => json!({"kind": "score", "board": board, "value": value}),
        GameOut::Sponsor { secs, slot } => json!({"kind": "sponsor", "secs": secs, "slot": slot}),
        GameOut::HapDue { spec, at, end } => json!({"kind": "hap", "spec": spec, "at": at, "end": end}),
        GameOut::Say { text } => json!({"kind": "say", "text": text}),
        GameOut::Command { id } => json!({"kind": "command", "id": id}),
        GameOut::Press { key } => json!({"kind": "press", "key": key}),
        GameOut::Go { page } => json!({"kind": "go", "page": page}),
        GameOut::Focus { index } => json!({"kind": "focus", "index": index}),
        GameOut::Spot { card, sel } => json!({"kind": "spot", "card": card, "sel": sel}),
        GameOut::Portal {
            name,
            x,
            y,
            w,
            h,
            anchor,
            mode,
        } => json!({
            "kind": "portal", "name": name, "x": x, "y": y, "w": w, "h": h,
            "anchor": anchor, "mode": mode,
        }),
        GameOut::Unportal { name } => json!({"kind": "unportal", "name": name}),
        GameOut::Insert { text } => json!({"kind": "insert", "text": text}),
        GameOut::SetCard { index, text } => {
            json!({"kind": "set_card", "index": index, "text": text})
        }
        GameOut::Save { slot, text } => json!({"kind": "save", "slot": slot, "text": text}),
        GameOut::SetConst { page, name, value } => {
            json!({"kind": "set_const", "page": page, "name": name, "value": value})
        }
        GameOut::Choices { labels } => json!({"kind": "choices", "labels": labels}),
        GameOut::WantPages => json!({"kind": "want_pages"}),
        GameOut::WantInk => json!({"kind": "want_ink"}),
        // r[impl game.mic.ask]
        GameOut::WantMic => json!({"kind": "want_mic"}),
        // r[impl game.media.ask]
        GameOut::WantMedia => json!({"kind": "want_media"}),
        // r[impl game.pose.ask]
        GameOut::WantPose => json!({"kind": "want_pose"}),
        // r[impl game.tags.ask]
        GameOut::WantTags => json!({"kind": "want_tags"}),
        GameOut::WantMarkers => json!({"kind": "want_markers"}),
        // r[impl device.midi.state]
        GameOut::WantMidi => json!({"kind": "want_midi"}),
        // r[impl device.midi.send]
        GameOut::MidiSend { port, bytes } => {
            let bin = crate::bulk::put(crate::bulk::Elem::U8, bytes.clone().into());
            match bin {
                Some(bin) => json!({"kind": "midi_send", "port": port, "bin": bin, "len": bytes.len()}),
                // No bulk sink: a byte list, never a string encoding. The
                // binary path is the normal browser path; this fallback
                // keeps native/test callers exact.
                None => json!({"kind": "midi_send", "port": port, "bytes": bytes}),
            }
        }
        GameOut::WantPaperbot => json!({"kind": "want_paperbot"}),
        GameOut::PaperbotLease => json!({"kind": "paperbot_lease"}),
        GameOut::PaperbotRelease => json!({"kind": "paperbot_release"}),
        GameOut::PaperbotEstop { on } => json!({"kind": "paperbot_estop", "on": on}),
        GameOut::PaperbotCmd { seq, v, ttl } => {
            json!({"kind": "paperbot_cmd", "seq": seq, "v": v, "ttl": ttl})
        }
        GameOut::ReadPage { name } => json!({"kind": "read_page", "name": name}),
        GameOut::RequestRead { patterns } => json!({"kind": "request_read", "patterns": patterns}),
        GameOut::ClearReads => json!({"kind": "clear_reads"}),
        // r[impl game.io]
        GameOut::IoFetch { key, url } => {
            json!({"kind": "io_fetch", "key": key, "url": url})
        }
        GameOut::IoWait { key, secs } => {
            json!({"kind": "io_wait", "key": key, "secs": secs})
        }
        GameOut::IoClear { key } => json!({"kind": "io_clear", "key": key}),
        GameOut::JsCall {
            key,
            card,
            func,
            arg,
        } => {
            json!({"kind": "js_call", "key": key, "card": card, "fn": func, "arg": arg})
        }
    }
}

/// `DrawPrim` → the `LiveSpec` JSON a session frame emits. The one
/// serializer both engines share, the VM's `gameFrameAt` and a native
/// `Sess::frame_json` produce identical wire shapes. `Prose`/`Table`
/// need host-side typesetting so they surface as `{"kind":"debug"}`
/// here rather than vanishing; the document page's own `prim_spec`
/// handles those before delegating the rest to this.
pub fn prim_json(p: &DrawPrim) -> serde_json::Value {
    use serde_json::json;
    let stroke = |s: &Option<([u8; 4], f64)>, mut j: serde_json::Value| {
        if let Some((c, w)) = s {
            j["stroke"] = json!(c);
            j["stroke_w"] = json!(w);
        }
        j
    };
    let hatch = |h: &Option<crate::HatchFill>, mut j: serde_json::Value| {
        if let Some(h) = h {
            j["hatch"] = json!(h);
        }
        j
    };
    match p {
        DrawPrim::Rect {
            x,
            y,
            w,
            h,
            fill,
            stroke: s,
            hatch: ha,
        } => hatch(
            ha,
            stroke(
                s,
                json!({"kind":"rect","x":x,"y":y,"w":w,"h":h,"fill":fill}),
            ),
        ),
        DrawPrim::Ellipse {
            x,
            y,
            w,
            h,
            fill,
            stroke: s,
            hatch: ha,
        } => hatch(
            ha,
            stroke(
                s,
                json!({"kind":"ellipse","x":x,"y":y,"w":w,"h":h,"fill":fill}),
            ),
        ),
        DrawPrim::Line {
            x,
            y,
            x2,
            y2,
            stroke: s,
            dash,
            head,
        } => {
            let mut j = stroke(s, json!({"kind":"line","x":x,"y":y,"x2":x2,"y2":y2}));
            if let Some((d, g)) = dash {
                j["dash"] = json!([d, g]);
            }
            if *head > 0.0 {
                j["head"] = json!(head);
            }
            j
        }
        DrawPrim::Path {
            points,
            closed,
            fill,
            stroke: s,
            dash,
            hatch: ha,
        } => {
            let mut j = hatch(
                ha,
                stroke(
                    s,
                    json!({"kind":"path","points":points,"closed":closed,"fill":fill}),
                ),
            );
            if let Some((d, g)) = dash {
                j["dash"] = json!([d, g]);
            }
            j
        }
        DrawPrim::Text {
            x,
            y,
            text,
            size,
            fill,
            align,
            weight,
            family,
            stretch,
        } => {
            let mut j = json!({"kind":"text","x":x,"y":y,"text":text,"size":size,"fill":fill});
            if let Some(a) = align {
                j["align"] = json!(a);
            }
            if let Some(w) = weight {
                j["weight"] = json!(w);
            }
            if let Some(f) = family {
                j["family"] = json!(f);
            }
            if let Some(w) = stretch {
                j["stretch"] = json!(w);
            }
            j
        }
        DrawPrim::Sprite {
            name,
            x,
            y,
            w,
            h,
            angle,
        } => json!({"kind":"sprite","name":name,"x":x,"y":y,"w":w,"h":h,"angle":angle}),
        DrawPrim::Tile {
            name,
            x,
            y,
            w,
            h,
            tile,
        } => json!({"kind":"tile","name":name,"x":x,"y":y,"w":w,"h":h,"tile":tile}),
        // The `image` wire shape a typeset prose bake already has, so
        // every painter that draws one draws this. `smooth` is the one
        // new key: absent (a prose bake) reads as smooth. The pixels go
        // out as a bulk feed when the caller asked for one (`bin`, the
        // buffer's index; the bytes are shared, not copied), and as
        // base64 in `data` when it did not.
        // r[impl page.scene.raster.wire]
        // r[impl page.bulk]
        DrawPrim::Raster {
            x,
            y,
            w,
            h,
            px_w,
            px_h,
            rgba,
            smooth,
        } => match crate::bulk::put(crate::bulk::Elem::U8, rgba.0.clone()) {
            Some(bin) => json!({"kind":"image","x":x,"y":y,"w":w,"h":h,"px_w":px_w,"px_h":px_h,
                   "bin":bin,"smooth":smooth}),
            None => {
                use base64::{engine::general_purpose::STANDARD, Engine as _};
                json!({"kind":"image","x":x,"y":y,"w":w,"h":h,"px_w":px_w,"px_h":px_h,
                       "data":STANDARD.encode(&rgba[..]),"smooth":smooth})
            }
        },
        DrawPrim::Opaque { kind, text } => json!({"kind": kind, "text": text}),
        DrawPrim::Cam { x, y, zoom } => json!({"kind":"cam","x":x,"y":y,"zoom":zoom}),
        DrawPrim::Expand { x, y, key, open } => {
            json!({"kind":"expand","x":x,"y":y,"key":key,"open":open})
        }
        DrawPrim::Tf { m, n } => json!({"kind":"tf","m":m,"n":n}),
        DrawPrim::Layer { alpha, n } => json!({"kind":"layer","alpha":alpha,"n":n}),
        DrawPrim::View { x, y, w, h, n } => json!({"kind":"view","x":x,"y":y,"w":w,"h":h,"n":n}),
        DrawPrim::Poke { x, y, w, h, on, n } => {
            json!({"kind":"poke","x":x,"y":y,"w":w,"h":h,"on":on,"n":n})
        }
        other => json!({"kind":"debug","text":format!("{other:?}")}),
    }
}

/// The shared `{prims, out, lines, finished, steps}` frame response,
/// `prims`/`outs` as drained out of mrt's recorders.
pub fn frame_json(prims: &[DrawPrim], outs: &[GameOut], steps: u64) -> serde_json::Result<String> {
    let mut specs: Vec<_> = prims.iter().map(prim_json).collect();
    crate::stamp_tfs(&mut specs);
    serde_json::to_string(&serde_json::json!({
        "prims": specs,
        "out": outs.iter().map(out_json).collect::<Vec<_>>(),
        "lines": [],
        "finished": false,
        "steps": steps,
    }))
}

#[cfg(test)]
mod pat_tests {
    use super::*;

    fn compile_err(src: &str) -> String {
        match Game::compile(src) {
            Err(e) => e,
            Ok(_) => panic!("should not compile:\n{src}"),
        }
    }

    fn dues(g: &mut Game) -> Vec<(String, i64, i64)> {
        g.take_out()
            .into_iter()
            .filter_map(|o| match o {
                GameOut::HapDue { spec, at, end } => Some((spec, at, end)),
                _ => None,
            })
            .collect()
    }

    // r[verify pat.glow]
    /// `fire` reports each due hap's token span as a `HapDue` effect —
    /// through a combinator, and for scores too — so the host boxes the
    /// token that fired, not the nearest midi. A stack's far side has no
    /// span of its own.
    #[test]
    fn fire_emits_hap_due_spans() {
        let src = r##"
use game;
use music;
let p = pat"bd ~ sd".fast(2);
let sc = music::pattern("E5 .25b R .25b");
let st = pat"bd".stack(pat"cp");
let _a = p.fire(-0.001, 0.99);
let _b = sc.fire(-0.001, 0.49);
let _c = st.fire(-0.001, 0.99);
game::quit();
"##;
        let mut g = Game::compile(src).unwrap_or_else(|e| panic!("{e}"));
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let d = dues(&mut g);
        let p: Vec<_> = d.iter().filter(|d| d.0 == "bd ~ sd").map(|d| (d.1, d.2)).collect();
        assert_eq!(p, vec![(0, 2), (5, 7), (0, 2), (5, 7)], "{d:?}");
        let s: Vec<_> = d.iter().filter(|d| d.0 == "E5 .25b R .25b").map(|d| (d.1, d.2)).collect();
        assert_eq!(s, vec![(0, 2), (8, 9)], "{d:?}");
        assert_eq!(d.iter().filter(|d| d.0 == "bd").count(), 1, "{d:?}");
        assert_eq!(d.iter().filter(|d| d.0 == "cp").count(), 0, "{d:?}");
    }

    // r[verify tape.keys]
    /// `keys"…"` and `game::keys` expand to per-frame held-key lists.
    #[test]
    fn keys_literal_expands_to_frames() {
        let src = r##"
use game;
let f = keys"right@2 [up,right]";
let g2 = game::keys("a ~");
let ok = f.len() == 3 && f[0][0] == Key::ArrowRight && f[1].len() == 1 && f[2].len() == 2 && g2.len() == 2 && g2[0][0] == Key::A && g2[1].len() == 0;
if ok { game::sfx([0.5, 0.1, 440.0]); }
game::quit();
"##;
        let mut g = Game::compile(src).unwrap_or_else(|e| panic!("{e}"));
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let out = g.take_out();
        assert!(matches!(&out[..], [GameOut::Sfx { .. }]), "{out:?}");
    }

    // r[verify pat.literal.checked]
    // r[verify lina.str.tagged]
    /// A pattern literal that doesn't parse is a compile error (for the
    /// tagged form, the call form, scores and keys alike) while a
    /// computed string keeps the runtime warn-and-silence path.
    #[test]
    // r[verify lina.lit.validate]
    fn bad_pattern_literals_are_compile_errors() {
        let err = compile_err("use game;\nuse music;\nlet p = pat\"bd sd ]\";\n");
        assert!(err.contains("trailing input"), "{err}");
        let err = compile_err("use game;\nuse music;\nlet p = music::pat(\"[bd\");\n");
        assert!(err.contains("missing ]"), "{err}");
        let err = compile_err("use game;\nuse music;\nlet p = music::pat(\"bd\").mask(\"<x@7\");\n");
        assert!(err.contains("missing >"), "{err}");
        let err = compile_err("use game;\nuse music;\nlet p = music::pat(\"c4\").adsr(\"[.1 0]:.2:[1 0\");\n");
        assert!(err.contains("missing ]"), "{err}");
        let err = compile_err("use game;\nuse music;\nlet p = music::pattern(\"E5 .25b Q9 1b\");\n");
        assert!(err.contains("isn't a note"), "{err}");
        let err = compile_err("use game;\nlet k = keys\"a@601 b\";\n");
        assert!(err.contains("frames per cycle"), "{err}");
        // an unknown tag names itself in the literal's spelling
        let err = compile_err("use game;\nlet k = nope\"a\";\n");
        assert!(err.contains("no `nope` literal tag"), "{err}");
        // computed: no validator runs, the runtime path warns instead
        Game::compile("use game;\nuse music;\nlet s = \"[bd\";\nlet p = music::pat(s);\n")
            .unwrap_or_else(|e| panic!("{e}"));
    }
}

#[cfg(test)]
mod wire_tests {
    use super::*;
    use serde_json::json;

    // r[verify device.midi.send]
    // r[verify device.midi.sugar]
    /// MIDI output asks are edge-shaped exact byte frames. Sugar emits
    /// the standard channel-message bytes and the wire carries bytes as
    /// a byte list when no bulk sink is open (never as a string).
    #[test]
    fn midi_output_asks_are_exact_frames() {
        let src = r#"
use game;
use midi;
midi::note_on("out:x", 60, 100, 0);
midi::note_off("out:x", 60, 0, 0);
midi::cc("out:x", 20, 64, 2);
midi::send("out:x", [144, 61, 90]);
game::quit();
"#;
        let mut g = Game::compile(src).unwrap_or_else(|e| panic!("{e}"));
        g.feed_and_frame(Input::default(), vec![]).unwrap();
        let out = g.take_out();
        let frames: Vec<Vec<u8>> = out.iter().filter_map(|o| match o {
            GameOut::MidiSend { bytes, .. } => Some(bytes.clone()),
            _ => None,
        }).collect();
        assert_eq!(frames, vec![vec![0x90, 60, 100], vec![0x80, 60, 0], vec![0xB2, 20, 64], vec![144, 61, 90]], "{out:?}");
        assert_eq!(out_json(&out[0])["bytes"], json!([144, 60, 100]));
    }

    // r[verify device.midi.send]
    /// With a bulk sink open, a MIDI frame crosses as one u8 buffer and
    /// the JSON names it by `bin`; it does not become base64 or a text
    /// byte string.
    #[test]
    fn midi_output_uses_bulk_bytes() {
        crate::bulk::open();
        let j = out_json(&GameOut::MidiSend { port: "out:x".into(), bytes: vec![144, 60, 100] });
        assert_eq!(j["kind"], json!("midi_send"));
        assert_eq!(j["bin"], json!(0));
        assert_eq!(j["len"], json!(3));
        assert!(j.get("bytes").is_none(), "{j}");
        let bufs = crate::bulk::take();
        assert_eq!(bufs.len(), 1);
        assert_eq!(bufs[0].elem, crate::bulk::Elem::U8);
        assert_eq!(&*bufs[0].bytes, &[144, 60, 100]);
    }

    // r[verify device.midi.state]
    /// A queued MIDI input event reaches `game::events()` intact; the
    /// input snapshot carries the device object fields a program reads.
    #[test]
    fn midi_state_and_input_event_are_frame_data() {
        let src = r#"
use game;
use midi;
let ps = midi::ports();
let okport = ps.ports.len() == 1 && ps.ports[0].key == "in:x" && ps.ports[0].granted;
let evs = game::events();
let ok = false;
for ev in evs {
    match ev {
        Ev::Midi { port, bytes, at } => { ok = port == "in:x" && bytes == [144, 60, 100] && at > 0.0s; },
        _ => {},
    }
}
if ok && okport { midi::cc("out:x", 1, 2, 0); }
game::quit();
"#;
        let mut g = Game::compile(src).unwrap_or_else(|e| panic!("{e}"));
        let mut input = Input::default();
        input.host.midi = MidiState {
            supported: true,
            access: "granted".into(),
            error: String::new(),
            ports: vec![MidiPort { key: "in:x".into(), id: "x".into(), name: "X".into(), manufacturer: "".into(), direction: "input".into(), state: "connected/open".into(), connected: true, granted: true, health: "ok".into() }],
        };
        g.feed_and_frame(input, vec![Ev::Midi { port: "in:x".into(), bytes: vec![144, 60, 100], at: 12.5, player: 0 }]).unwrap();
        assert!(g.take_out().iter().any(|o| matches!(o, GameOut::MidiSend { bytes, .. } if bytes == &vec![0xB0, 1, 2])));
    }

    #[test]
    fn prim_json_sprite_tile_are_structural() {
        // Native `Sess::frame_json` and the wasm `gameFrameAt` share this
        // serializer, the web's `drawGameSpec` reads `sprite`/`tile`
        // directly and has no `debug` fallback, so these must stay literal.
        let sprite = prim_json(&DrawPrim::Sprite {
            name: "rock".into(),
            x: 1.0,
            y: 2.0,
            w: 3.0,
            h: 4.0,
            angle: 0.5,
        });
        assert_eq!(
            sprite,
            json!({"kind":"sprite","name":"rock","x":1.0,"y":2.0,"w":3.0,"h":4.0,"angle":0.5})
        );
        let tile = prim_json(&DrawPrim::Tile {
            name: "grass".into(),
            x: 0.0,
            y: 0.0,
            w: 10.0,
            h: 10.0,
            tile: 2.0,
        });
        assert_eq!(
            tile,
            json!({"kind":"tile","name":"grass","x":0.0,"y":0.0,"w":10.0,"h":10.0,"tile":2.0})
        );
    }

    #[test]
    fn dt_carries_its_unit() {
        // A bare number stays seconds, a `"<n><unit>"` string scales
        // itself, a numeric string is seconds too; junk falls back to
        // 0 like every other mistyped field.
        let dt = |v: serde_json::Value| input_from_json(&json!({"dt": v})).0.dt;
        assert_eq!(dt(json!(0.25)), 0.25);
        assert_eq!(dt(json!("0.25")), 0.25);
        assert_eq!(dt(json!("16.7ms")), 0.0167);
        assert_eq!(dt(json!("250us")), 0.00025);
        assert_eq!(dt(json!("0.5s")), 0.5);
        assert_eq!(dt(json!("2min")), 120.0);
        assert_eq!(dt(json!("soon")), 0.0);
        assert_eq!(dt(json!(null)), 0.0);
        // `input_to_json` emits the unit form and round-trips exactly.
        let i = Input {
            dt: 1.0 / 60.0,
            ..Default::default()
        };
        let j = input_to_json(&i, &[]);
        assert_eq!(j["dt"], json!("0.016666666666666666s"));
        assert_eq!(dur_secs(&j["dt"]), Some(Secs(1.0 / 60.0)));
    }
}
