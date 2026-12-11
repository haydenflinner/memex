//! nh: a standalone context-mixing compressor.
//!
//! Every line here was written for this crate from textbook descriptions
//! of the techniques (binary arithmetic coding, hashed context models,
//! bit-history states, logistic mixing, secondary estimation, match
//! models). No code from any existing compressor was read or copied.
//!
//! The model is all integer arithmetic, so the Mimas twin in
//! `host/web/lessons/nh-kit.mimas` can reproduce it bit for bit. Two
//! rules keep the two languages in step:
//!
//! - Every product is of a value below 2^33 and a constant below 2^30, so
//!   it fits a signed 64-bit int (Mimas traps on overflow, it never wraps).
//! - `>>` of a negative value is an arithmetic shift in both languages.
//!   There is no division of a negative value anywhere.
//!
//! The pieces, in the order a bit passes through them:
//!
//! 1. Context components ([`Comp`]): order-0 to order-8 byte contexts,
//!    three word contexts, a markup-state context and a column context.
//!    Each hashes its context with the partial byte into a slot that holds
//!    a bit-history state and an adaptive probability.
//! 2. A match model: the longest recent repeat of the last bytes predicts
//!    the next bit.
//! 3. A gated mixer: three weight sets, each chosen by a small context,
//!    mix the stretched predictions; a second layer mixes the three.
//! 4. Two APM (adaptive probability map) stages refine the result.
//! 5. A 32-bit carry-less binary arithmetic coder writes the bit.

pub mod coder;
pub mod tables;

use coder::{Decoder, Encoder};
use tables::{Tables, squash, stretch};

/// Component switches. The header stores them, so the decoder runs the
/// same model. Ablations turn one off at a time.
pub mod flag {
    pub const O0: u16 = 1 << 0;
    /// Orders 1 and 2.
    pub const ORD_LO: u16 = 1 << 1;
    /// Orders 3 and 4.
    pub const ORD_MID: u16 = 1 << 2;
    /// Orders 5, 6 and 8.
    pub const ORD_HI: u16 = 1 << 3;
    /// Three word contexts: the word so far, plus one and two words back.
    pub const WORD: u16 = 1 << 4;
    /// Markup state (inside `[[`, `{{`, `<`, `&`) and the column context.
    pub const MARKUP: u16 = 1 << 5;
    pub const MATCH: u16 = 1 << 6;
    /// Bit-history states read through a per-component state map.
    pub const HISTORY: u16 = 1 << 7;
    /// Direct adaptive probabilities per slot.
    pub const COUNTER: u16 = 1 << 8;
    /// Three context-selected weight sets and a second mixing layer.
    /// Off: one weight set, one layer.
    pub const GATE: u16 = 1 << 9;
    /// The two APM stages.
    pub const SSE: u16 = 1 << 10;
    pub const ALL: u16 = (1 << 11) - 1;

    pub const NAMES: &[(u16, &str)] = &[
        (O0, "o0"),
        (ORD_LO, "ord12"),
        (ORD_MID, "ord34"),
        (ORD_HI, "ord568"),
        (WORD, "word"),
        (MARKUP, "markup"),
        (MATCH, "match"),
        (HISTORY, "history"),
        (COUNTER, "counter"),
        (GATE, "gate"),
        (SSE, "sse"),
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub flags: u16,
    /// log2 of the slot count of each context table and of the match
    /// index. 16 for the Mimas twin, 22 to 24 for real runs.
    pub tbits: u8,
}

impl Config {
    pub fn new(flags: u16, tbits: u8) -> Self {
        Config { flags, tbits }
    }
    pub fn has(&self, f: u16) -> bool {
        self.flags & f != 0
    }
    /// Readable list of what is off, for the results file.
    pub fn describe(&self) -> String {
        let off: Vec<&str> =
            flag::NAMES.iter().filter(|(f, _)| !self.has(*f)).map(|(_, n)| *n).collect();
        if off.is_empty() {
            format!("all t{}", self.tbits)
        } else {
            format!("-{} t{}", off.join(",-"), self.tbits)
        }
    }
    /// Approximate model memory in bytes, without the input history.
    pub fn model_bytes(&self) -> u64 {
        let comps = comp_kinds(self).len() as u64;
        let slots = 1u64 << self.tbits;
        let mut b = comps * slots * std::mem::size_of::<Slot>() as u64;
        if self.has(flag::MATCH) {
            b += slots * 4;
        }
        b + 65536 * 33 * 2 + 256 * 33 * 2
    }
}

pub const M32: u64 = 0xffff_ffff;
const K1: u64 = 0x2f0b_3c35; // < 2^30

/// One hashing step: fold `x` into `h`, both below 2^32. The product is
/// below 2^62. The final xor-shift moves the well-mixed high bits down,
/// so the low byte works as a check byte.
#[inline(always)]
pub fn hc(h: u64, x: u64) -> u64 {
    let m = (((h ^ x) & M32) * K1) & M32;
    m ^ (m >> 15)
}

/// A context slot: an 8-bit check, a bit-history state, and an adaptive
/// probability with its hit count.
#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct Slot {
    p: u16,
    chk: u8,
    st: u8,
    n: u8,
}

const SLOT_FRESH: Slot = Slot { p: 32768, chk: 0, st: 0, n: 0 };
/// Counter hit-count cap: the slowest a slot probability ever adapts is
/// at rate 2/(2*CLIMIT+3).
const CLIMIT: u8 = 127;
/// State-map hit-count cap.
const SMLIMIT: u16 = 1023;

/// What a context component hashes at each byte boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Order(u8),
    WordA,
    WordB,
    WordC,
    Markup,
    Column,
}

/// The components a config turns on, in their fixed order.
pub fn comp_kinds(cfg: &Config) -> Vec<Kind> {
    let mut v = Vec::new();
    if cfg.has(flag::O0) {
        v.push(Kind::Order(0));
    }
    if cfg.has(flag::ORD_LO) {
        v.extend([Kind::Order(1), Kind::Order(2)]);
    }
    if cfg.has(flag::ORD_MID) {
        v.extend([Kind::Order(3), Kind::Order(4)]);
    }
    if cfg.has(flag::ORD_HI) {
        v.extend([Kind::Order(5), Kind::Order(6), Kind::Order(8)]);
    }
    if cfg.has(flag::WORD) {
        v.extend([Kind::WordA, Kind::WordB, Kind::WordC]);
    }
    if cfg.has(flag::MARKUP) {
        v.extend([Kind::Markup, Kind::Column]);
    }
    v
}

struct Comp {
    kind: Kind,
    slots: Vec<Slot>,
    /// State map: bit-history state -> probability (16 bits) and hits.
    smp: [u16; 256],
    smn: [u16; 256],
    /// Context hash for the current byte.
    h: u64,
    /// Slot index for the current bit.
    at: usize,
}

/// A weight set bank: `sets` sets of `n` weights (16.16 fixed point).
struct Mixer {
    n: usize,
    w: Vec<i32>,
    lr: i64,
}

impl Mixer {
    fn new(n: usize, sets: usize, init: i32, lr: i64) -> Self {
        Mixer { n, w: vec![init; n * sets], lr }
    }
    #[inline]
    fn dot(&self, x: &[i32], set: usize) -> i32 {
        let w = &self.w[set * self.n..(set + 1) * self.n];
        let mut s: i64 = 0;
        for i in 0..self.n {
            s += w[i] as i64 * x[i] as i64;
        }
        (s >> 16).clamp(-2047, 2047) as i32
    }
    #[inline]
    fn train(&mut self, x: &[i32], set: usize, p: i32, y: u32) {
        let err = (((y as i64) << 12) - p as i64) * self.lr;
        let w = &mut self.w[set * self.n..(set + 1) * self.n];
        for i in 0..self.n {
            let v = w[i] as i64 + ((x[i] as i64 * err) >> 16);
            w[i] = v.clamp(-(1 << 24), 1 << 24) as i32;
        }
    }
}

/// An adaptive probability map: `ctxs` contexts of 33 interpolation
/// knots over the stretched input.
struct Apm {
    t: Vec<u16>,
    at: usize,
}

impl Apm {
    fn new(ctxs: usize, tb: &Tables) -> Self {
        let mut t = vec![0u16; ctxs * 33];
        for c in 0..ctxs {
            for j in 0..33 {
                t[c * 33 + j] = (squash(tb, (j as i32 - 16) * 128) * 16) as u16;
            }
        }
        Apm { t, at: 0 }
    }
    #[inline]
    fn refine(&mut self, tb: &Tables, p: i32, ctx: usize) -> i32 {
        let s = (stretch(tb, p) + 2048) as usize; // 1..4095
        let lo = s >> 7;
        let w = (s & 127) as i64;
        let base = ctx * 33 + lo;
        self.at = base + (w >> 6) as usize;
        ((self.t[base] as i64 * (128 - w) + self.t[base + 1] as i64 * w) >> 11) as i32
    }
    #[inline]
    fn update(&mut self, y: u32) {
        let v = self.t[self.at] as i64;
        self.t[self.at] = (v + ((((y as i64) << 16) - (y as i64) - v) >> 6)) as u16;
    }
}

/// The whole predictor. `p()` gives P(next bit = 1) in 12 bits;
/// `update(y)` learns the bit and advances.
pub struct Model {
    cfg: Config,
    tb: Tables,
    comps: Vec<Comp>,
    // byte history and bit state
    buf: Vec<u8>,
    c0: u32,
    bitpos: u32,
    // word and markup state
    w0: u64,
    w1: u64,
    w2: u64,
    mstate: u64,
    line_start: usize,
    prev_line_start: usize,
    // match model
    mm: Vec<u32>,
    mlen: u32,
    mptr: usize,
    msm_p: [u16; 64],
    msm_n: [u16; 64],
    m_at: usize,
    // mixing
    x: Vec<i32>,
    nx: usize,
    mix: Vec<Mixer>,
    sel: [usize; 3],
    pk: [i32; 3],
    x2: [i32; 4],
    mix2: Mixer,
    pmix: i32,
    apm1: Apm,
    apm2: Apm,
    pr: i32,
    climit: u8,
}

pub const MINLEN: usize = 6;
/// Mixer learning rates: a weight moves by x * err * LR >> 16, with x in
/// 1/256 logit units and err in 1/4096 probability units. Tuned on the
/// first 1 MB and 10 MB of enwik8.
const LR1: i64 = 24;
const LR2: i64 = 8;
/// Starting weight of every first-layer input (1/16 in 16.16).
const WINIT: i32 = 4096;
const MAXVERIFY: usize = 48;

impl Model {
    pub fn new(cfg: Config) -> Self {
        let tb = Tables::new();
        let kinds = comp_kinds(&cfg);
        let slots = 1usize << cfg.tbits;
        let mut smp = [0u16; 256];
        for (s, p) in smp.iter_mut().enumerate() {
            *p = tb.state_p0(s);
        }
        let comps: Vec<Comp> = kinds
            .iter()
            .map(|&kind| Comp {
                kind,
                slots: vec![SLOT_FRESH; slots],
                smp,
                smn: [0; 256],
                h: 0,
                at: 0,
            })
            .collect();
        let per = (cfg.has(flag::HISTORY) as usize) + (cfg.has(flag::COUNTER) as usize);
        let nx = comps.len() * per + if cfg.has(flag::MATCH) { 2 } else { 0 } + 1;
        let lr = LR1;
        let init = WINIT;
        let mix = if cfg.has(flag::GATE) {
            vec![
                Mixer::new(nx, 256, init, lr),
                Mixer::new(nx, 128, init, lr),
                Mixer::new(nx, 256, init, lr),
            ]
        } else {
            vec![Mixer::new(nx, 1, init, lr)]
        };
        let mut mix2 = Mixer::new(4, 8, 21845, LR2);
        for s in 0..8 {
            mix2.w[s * 4 + 3] = 0;
        }
        let mut msm_p = [32768u16; 64];
        for (i, p) in msm_p.iter_mut().enumerate() {
            // index = len * 2 + expected bit; a longer match starts surer
            let len = (i >> 1) as u32;
            let conf = (32768 + len.min(15) * 2000) as u16;
            *p = if i & 1 == 1 { conf } else { 65535 - conf };
        }
        let apm1 = Apm::new(256, &tb);
        let apm2 = Apm::new(65536, &tb);
        let mut m = Model {
            cfg,
            tb,
            comps,
            buf: Vec::new(),
            c0: 1,
            bitpos: 0,
            w0: 0,
            w1: 0,
            w2: 0,
            mstate: 0,
            line_start: 0,
            prev_line_start: 0,
            mm: if cfg.has(flag::MATCH) { vec![0; slots] } else { Vec::new() },
            mlen: 0,
            mptr: 0,
            msm_p,
            msm_n: [0; 64],
            m_at: 0,
            x: vec![0; nx],
            nx,
            mix,
            sel: [0; 3],
            pk: [2048; 3],
            x2: [0; 4],
            mix2,
            pmix: 2048,
            apm1,
            apm2,
            pr: 2048,
            climit: CLIMIT,
        };
        m.byte_contexts();
        m.predict();
        m
    }

    pub fn with_capacity(cfg: Config, n: usize) -> Self {
        let mut m = Model::new(cfg);
        m.buf.reserve(n);
        m
    }

    /// P(next bit = 1), 12 bits, in 1..=4095.
    #[inline]
    pub fn p(&self) -> i32 {
        self.pr
    }

    #[inline]
    fn byte_at(&self, back: usize) -> u64 {
        let n = self.buf.len();
        if back <= n && back > 0 { self.buf[n - back] as u64 } else { 0 }
    }

    /// Context hashes for the next byte. Runs at each byte boundary.
    fn byte_contexts(&mut self) {
        let c1 = self.byte_at(1);
        let c2 = self.byte_at(2);
        let n = self.buf.len();
        // the byte above: same column on the previous line
        let col = (n - self.line_start) as u64;
        let above = if self.prev_line_start + (col as usize) < self.line_start {
            self.buf[self.prev_line_start + col as usize] as u64
        } else {
            0
        };
        for i in 0..self.comps.len() {
            let h = match self.comps[i].kind {
                Kind::Order(k) => {
                    let mut h = hc(0, (k as u64 + 1) << 8);
                    for b in 1..=k as usize {
                        h = hc(h, self.byte_at(b) + 1);
                    }
                    h
                }
                Kind::WordA => {
                    let x = if self.w0 == 0 { c1 } else { 0 };
                    hc(hc(hc(0, 20 << 8), self.w0), x)
                }
                Kind::WordB => hc(hc(hc(0, 21 << 8), self.w0), self.w1),
                Kind::WordC => hc(hc(hc(hc(0, 22 << 8), self.w0), self.w1), self.w2),
                Kind::Markup => {
                    let x = if self.w0 == 0 { c1 | (c2 << 8) } else { 0 };
                    hc(hc(hc(hc(0, 23 << 8), self.mstate), self.w0), x)
                }
                Kind::Column => hc(hc(hc(hc(0, 24 << 8), above), c1), col.min(80)),
            };
            self.comps[i].h = h;
        }
    }

    fn predict(&mut self) {
        let tb = &self.tb;
        let c0 = self.c0 as u64;
        let shift = 32 - self.cfg.tbits as u32;
        let hist = self.cfg.has(flag::HISTORY);
        let cnt = self.cfg.has(flag::COUNTER);
        let mut k = 0;
        for c in self.comps.iter_mut() {
            let m = hc(c.h, c0);
            let at = (m >> shift) as usize;
            let chk = (m & 255) as u8;
            c.at = at;
            let s = &mut c.slots[at];
            if s.chk != chk {
                *s = SLOT_FRESH;
                s.chk = chk;
            }
            if hist {
                self.x[k] = stretch(tb, (c.smp[s.st as usize] >> 4) as i32);
                k += 1;
            }
            if cnt {
                self.x[k] = stretch(tb, (s.p >> 4) as i32);
                k += 1;
            }
        }
        let mut lq = 0usize;
        if self.cfg.has(flag::MATCH) {
            let mut at = 0;
            let mut dir = 0i32;
            if self.mlen > 0 {
                let eb = self.buf[self.mptr] as u32;
                if (eb + 256) >> (8 - self.bitpos) == self.c0 {
                    let ebit = (eb >> (7 - self.bitpos)) & 1;
                    lq = self.mlen.min(15) as usize;
                    at = lq * 2 + ebit as usize;
                    dir = (ebit as i32 * 2 - 1) * (self.mlen.min(32) as i32) * 32;
                }
            }
            self.m_at = at;
            self.x[k] = stretch(tb, (self.msm_p[at] >> 4) as i32);
            self.x[k + 1] = dir;
            k += 2;
        }
        self.x[k] = 256;
        debug_assert_eq!(k + 1, self.nx);

        if self.cfg.has(flag::GATE) {
            self.sel = [self.c0 as usize, lq * 8 + self.bitpos as usize, self.byte_at(1) as usize];
            for j in 0..3 {
                let d = self.mix[j].dot(&self.x, self.sel[j]);
                self.pk[j] = squash(tb, d);
                self.x2[j] = d;
            }
            self.x2[3] = 256;
            let d = self.mix2.dot(&self.x2, self.bitpos as usize);
            self.pmix = squash(tb, d);
        } else {
            self.sel = [0; 3];
            let d = self.mix[0].dot(&self.x, 0);
            self.pk[0] = squash(tb, d);
            self.pmix = self.pk[0];
        }

        let mut p = self.pmix;
        if self.cfg.has(flag::SSE) {
            let a1 = self.apm1.refine(tb, p, self.c0 as usize);
            let a2 = self.apm2.refine(tb, p, (self.c0 | ((self.byte_at(1) as u32) << 8)) as usize);
            p = (p + a1 + 2 * a2 + 2) >> 2;
        }
        self.pr = p.clamp(1, 4095);
    }

    /// Learn bit `y` and prepare the prediction for the next bit.
    pub fn update(&mut self, y: u32) {
        let tb = &self.tb;
        // mixers
        if self.cfg.has(flag::GATE) {
            for j in 0..3 {
                let (sel, pk) = (self.sel[j], self.pk[j]);
                self.mix[j].train(&self.x, sel, pk, y);
            }
            self.mix2.train(&self.x2, self.bitpos as usize, self.pmix, y);
        } else {
            let pk = self.pk[0];
            self.mix[0].train(&self.x, 0, pk, y);
        }
        if self.cfg.has(flag::SSE) {
            self.apm1.update(y);
            self.apm2.update(y);
        }
        // context slots
        let climit = self.climit;
        for c in self.comps.iter_mut() {
            let s = &mut c.slots[c.at];
            let st = s.st as usize;
            // state map learns what this state led to
            let n = c.smn[st];
            let v = c.smp[st] as i64;
            c.smp[st] = (v + (((((y as i64) << 16) - y as i64) - v) * tb.dt[n as usize] as i64 >> 16)) as u16;
            if n < SMLIMIT {
                c.smn[st] = n + 1;
            }
            s.st = tb.next[st][y as usize];
            let v = s.p as i64;
            s.p = (v + (((((y as i64) << 16) - y as i64) - v) * tb.dt[s.n as usize] as i64 >> 16)) as u16;
            if s.n < climit {
                s.n += 1;
            }
        }
        if self.cfg.has(flag::MATCH) {
            let at = self.m_at;
            let n = self.msm_n[at];
            let v = self.msm_p[at] as i64;
            self.msm_p[at] = (v + (((((y as i64) << 16) - y as i64) - v) * tb.dt[n as usize] as i64 >> 16)) as u16;
            if n < SMLIMIT {
                self.msm_n[at] = n + 1;
            }
        }

        self.c0 = (self.c0 << 1) | y;
        self.bitpos += 1;
        if self.bitpos == 8 {
            let b = (self.c0 & 255) as u8;
            self.end_byte(b);
            self.c0 = 1;
            self.bitpos = 0;
            self.byte_contexts();
        }
        self.predict();
    }

    fn end_byte(&mut self, b: u8) {
        self.buf.push(b);
        let n = self.buf.len();
        let bb = b as u64;
        // words: letters, case folded; bytes >= 128 count as letters (UTF-8)
        let letter = b.is_ascii_alphabetic() || b >= 128;
        if letter {
            let lower = if (65..=90).contains(&bb) { bb + 32 } else { bb };
            self.w0 = hc(self.w0, lower + 1);
        } else if self.w0 != 0 {
            self.w2 = self.w1;
            self.w1 = self.w0;
            self.w0 = 0;
        }
        // markup state
        let c2 = self.byte_at(2);
        self.mstate = match b {
            b'[' if c2 == b'[' as u64 => 1,
            b'{' if c2 == b'{' as u64 => 2,
            b'<' => 3,
            b'&' => 4,
            b']' | b'}' | b'>' | b'\n' => 0,
            b';' if self.mstate == 4 => 0,
            _ => self.mstate,
        };
        if bb == 10 {
            self.prev_line_start = self.line_start;
            self.line_start = n;
        }
        // match model
        if self.cfg.has(flag::MATCH) {
            if self.mlen > 0 {
                if self.buf[self.mptr] == b {
                    self.mlen = (self.mlen + 1).min(65535);
                    self.mptr += 1;
                } else {
                    self.mlen = 0;
                }
            }
            if n >= MINLEN {
                let mut h = hc(0, 99 << 8);
                for k in 1..=MINLEN {
                    h = hc(h, self.byte_at(k) + 1);
                }
                let at = (h >> (32 - self.cfg.tbits as u32)) as usize;
                if self.mlen == 0 {
                    let cand = self.mm[at] as usize;
                    if cand > 0 {
                        let mut l = 0;
                        while l < MAXVERIFY && l < cand && self.buf[cand - 1 - l] == self.buf[n - 1 - l] {
                            l += 1;
                        }
                        if l >= MINLEN {
                            self.mlen = l as u32;
                            self.mptr = cand;
                        }
                    }
                }
                self.mm[at] = n as u32;
            }
        }
    }
}

pub const MAGIC: &[u8; 4] = b"nh01";
pub const HEADER: usize = 15;

/// Compress `data` into a self-describing archive.
pub fn compress(data: &[u8], cfg: Config) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 3 + 64);
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&cfg.flags.to_le_bytes());
    out.push(cfg.tbits);
    out.extend_from_slice(&(data.len() as u64).to_le_bytes());
    let mut m = Model::with_capacity(cfg, data.len());
    let mut e = Encoder::new(out);
    for &b in data {
        for i in (0..8).rev() {
            let y = ((b >> i) & 1) as u32;
            e.encode(y, m.p() as u32);
            m.update(y);
        }
    }
    e.finish()
}

#[derive(Debug)]
pub struct BadArchive(pub &'static str);

impl std::fmt::Display for BadArchive {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "bad archive: {}", self.0)
    }
}
impl std::error::Error for BadArchive {}

/// Read an archive's config and length from its header.
pub fn header(a: &[u8]) -> Result<(Config, u64), BadArchive> {
    if a.len() < HEADER || &a[..4] != MAGIC {
        return Err(BadArchive("no nh01 header"));
    }
    let flags = u16::from_le_bytes([a[4], a[5]]);
    let tbits = a[6];
    if !(8..=30).contains(&tbits) {
        return Err(BadArchive("table bits out of range"));
    }
    let mut l = [0u8; 8];
    l.copy_from_slice(&a[7..15]);
    Ok((Config { flags, tbits }, u64::from_le_bytes(l)))
}

pub fn decompress(a: &[u8]) -> Result<Vec<u8>, BadArchive> {
    let (cfg, len) = header(a)?;
    let len = len as usize;
    let mut m = Model::with_capacity(cfg, len);
    let mut d = Decoder::new(&a[HEADER..]);
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        let mut c = 0u32;
        for _ in 0..8 {
            let y = d.decode(m.p() as u32);
            m.update(y);
            c = (c << 1) | y;
        }
        out.push(c as u8);
    }
    Ok(out)
}

/// Per-byte cost trace: for each input byte, the bits the coder spent on
/// it (sum of -log2 p over its 8 bits) and the model's probability of the
/// byte. The Mimas page shows the same numbers.
pub fn trace(data: &[u8], cfg: Config) -> Vec<(f64, f64)> {
    let mut m = Model::new(cfg);
    let mut v = Vec::with_capacity(data.len());
    for &b in data {
        let mut bits = 0.0;
        for i in (0..8).rev() {
            let y = ((b >> i) & 1) as u32;
            let p1 = m.p() as f64 / 4096.0;
            let p = if y == 1 { p1 } else { 1.0 - p1 };
            bits -= p.log2();
            m.update(y);
        }
        v.push((bits, (-bits).exp2()));
    }
    v
}
