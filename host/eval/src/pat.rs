//! Mini-notation. A strudel/tidal-flavoured subset expanding a
//! pattern string into explicit `(start, len, token)` haps in cycle
//! units. Supported: `a b` sequential shares, `~` rest, `[a b]`
//! subdivision, `<a b>` per-cycle alternation, `a, b` stack, `a|b`
//! per-cycle deterministic choice, `x*n`/`x/n` speed, `x@n` weight
//! (share in a seq, cycles in an alt), `x(p,s,r)` euclid, `x?`
//! 50/50 hash-gated degrade, and verbatim `tok:n` tokens.
//!
//! `a|b` and `x?` pick via a hash of the cycle index. Deterministic
//! across runs so tape replay stays faithful, unlike strudel's RNG.
//!
//! Every hap remembers where its token sits in the source string
//! (`at..end`, char offsets). The provenance the host's now-playing
//! glow and the step grid ride, so a lit box is the token that fired,
//! not a nearest-midi guess.

/// `[at, end)` char offsets of a token inside its pattern string.
pub type Span = (usize, usize);

/// One scheduled happening: `[start, start+len)` in cycles within the
/// pattern's period, carrying `tok` (a word like `bd`, `e4`, `0`) and
/// the char span the token came from.
#[derive(Debug, Clone, PartialEq)]
pub struct Hap {
    pub start: f64,
    pub len: f64,
    pub tok: String,
    pub at: usize,
    pub end: usize,
}

// ===== expansion bounds =====
//
// Expansion runs inside Rust natives (`music::pat`/`mask`/`slow`/…),
// the VM's op budget counts bytecode ops and can't see a loop that
// lives entirely inside one native call, so the parser and expander
// carry their own ceilings. Exceeding one is a parse error: the
// caller warns and plays silence, matching every other malformed spec.

/// A pattern's structural period in cycles (after the `|`/`?` 64×
/// window). Beyond this the hap list is too big to materialize.
pub(crate) const MAX_PERIOD: i64 = 4096;
/// Haps a single expansion may emit.
pub(crate) const MAX_HAPS: usize = 65_536;
/// `*`/`!`/`/` multiplier ceiling per modifier.
const MAX_MULT: f64 = 1024.0;
/// `@` weight ceiling.
const MAX_WEIGHT: f64 = 4096.0;
/// Euclid `steps` ceiling, `euclid` allocates one bool per step.
const MAX_EUCLID_STEPS: i64 = 1024;

#[derive(Debug, Clone)]
enum P {
    Atom(String, Span),
    Rest,
    /// Elements share the span proportional to weight.
    Seq(Vec<(P, f64)>),
    /// `a, b`, branches share the whole span.
    Stack(Vec<P>),
    /// `<a@2 b>`, element i occupies w_i consecutive outer cycles.
    Alt(Vec<(P, f64)>),
    /// `a|b`, one branch per cycle, picked by a cycle hash.
    Choose(Vec<P>),
    /// `x*n`, n repeats inside the element's share.
    Fast(Box<P>, f64),
    /// `x/n`, the element stretched n×; atom onsets land every n-th
    /// outer cycle, compounds show a 1/n window of their inner cycle.
    SlowN(Box<P>, f64),
    /// `x?`, each emitted hap survives a per-(cycle, position) hash.
    Degrade(Box<P>),
    /// `x(p,s,r)`, p pulses over s steps rotated r, items cycling.
    Euclid(Vec<(String, Span)>, i64, i64, i64),
}

/// Saturating lcm. Nesting `x/n` and `<a@w>` compounds periods, so
/// the fold must saturate at the cap rather than wrap i64 and only be
/// caught later (or panic in a debug build).
fn lcm(a: i64, b: i64) -> i64 {
    let g = gcd(a, b);
    a.abs()
        .checked_div(g)
        .and_then(|q| q.checked_mul(b.abs()))
        .map(|v| v.min(MAX_PERIOD + 1))
        .unwrap_or(MAX_PERIOD + 1)
}
fn gcd(a: i64, b: i64) -> i64 {
    let (mut a, mut b) = (a.abs(), b.abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.max(1)
}

/// Deterministic per-cycle pick, `a|b`/`x?` repeat identically every
/// run (strudel uses RNG; tapes need this stable). `sometimes`-style
/// combinators roll with the same hash for the same reason.
pub(crate) fn pick(cyc: i64, salt: u64, n: i64) -> i64 {
    let mut h = (cyc as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(salt);
    h ^= h >> 33;
    h = h.wrapping_mul(0xFF51_AFD7_ED55_8CCD);
    h ^= h >> 33;
    (h % n.max(1) as u64) as i64
}

// ===== parser =====

struct Psr {
    c: Vec<char>,
    i: usize,
}

impl Psr {
    fn peek(&self) -> Option<char> {
        self.c.get(self.i).copied()
    }
    fn ws(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t' | '\n')) {
            self.i += 1;
        }
    }
    fn eat(&mut self, ch: char) -> bool {
        if self.peek() == Some(ch) {
            self.i += 1;
            true
        } else {
            false
        }
    }
    fn num(&mut self) -> Result<f64, String> {
        let start = self.i;
        self.eat('-');
        while matches!(self.peek(), Some(c) if c.is_ascii_digit() || c == '.') {
            self.i += 1;
        }
        let n: f64 = self.c[start..self.i]
            .iter()
            .collect::<String>()
            .parse()
            .map_err(|_| format!("bad number at {}", start))?;
        // digits don't overflow the parser, but a 400-digit literal
        // parses to ±inf, every modifier would then loop past its cap
        if !n.is_finite() {
            return Err(format!("number out of range at {}", start));
        }
        Ok(n)
    }
    fn int(&mut self) -> Result<i64, String> {
        Ok(self.num()? as i64)
    }
    fn word(&mut self) -> Result<(String, Span), String> {
        let start = self.i;
        while matches!(self.peek(), Some(c) if c.is_ascii_alphanumeric()
            || matches!(c, ':' | '#' | '_' | '-' | '\'' | '.'))
        {
            self.i += 1;
        }
        if self.i == start {
            return Err(format!("expected a token at {}", start));
        }
        Ok((self.c[start..self.i].iter().collect(), (start, self.i)))
    }

    /// `pat` := seq (`|` seq | `,` seq)*. `,` stacks, `|` chooses.
    fn pat(&mut self, depth: usize) -> Result<P, String> {
        if depth > 16 {
            return Err("pattern nested too deep".into());
        }
        let mut seps: Vec<char> = Vec::new();
        let mut branches = vec![self.seq(depth)?];
        loop {
            self.ws();
            match self.peek() {
                Some(',') | Some('|') => {
                    seps.push(self.c[self.i]);
                    self.i += 1;
                    branches.push(self.seq(depth)?);
                }
                _ => break,
            }
        }
        if branches.len() == 1 {
            return Ok(branches.pop().unwrap());
        }
        if seps.iter().all(|&s| s == ',') {
            Ok(P::Stack(branches))
        } else if seps.iter().all(|&s| s == '|') {
            Ok(P::Choose(branches))
        } else {
            Err("can't mix ',' and '|' at one level".into())
        }
    }

    /// `seq` := elem+, each with an optional postfix modifier chain.
    fn seq(&mut self, depth: usize) -> Result<P, String> {
        let mut elems: Vec<(P, f64)> = Vec::new();
        loop {
            self.ws();
            match self.peek() {
                None | Some(']' | '>' | ')' | ',' | '|') => break,
                _ => {}
            }
            elems.push(self.elem(depth)?);
        }
        if elems.is_empty() {
            return Err("empty sequence".into());
        }
        if elems.len() == 1 && elems[0].1 == 1.0 {
            return Ok(elems.pop().unwrap().0);
        }
        Ok(P::Seq(elems))
    }

    /// `elem` := atom (`*n` | `/n` | `@n` | `?` | `(p,s,r)`)*.
    fn elem(&mut self, depth: usize) -> Result<(P, f64), String> {
        let mut p = match self.peek() {
            Some('~') => {
                self.i += 1;
                P::Rest
            }
            Some('[') => {
                self.i += 1;
                let inner = self.pat(depth + 1)?;
                if !self.eat(']') {
                    return Err("missing ]".into());
                }
                inner
            }
            Some('<') => {
                self.i += 1;
                let inner = self.seq(depth + 1)?;
                if !self.eat('>') {
                    return Err("missing >".into());
                }
                // a seq's element list carries the @ weights, the alt
                // needs them, so re-split if the inner parse collapsed
                match inner {
                    P::Seq(elems) => P::Alt(elems),
                    single => P::Alt(vec![(single, 1.0)]),
                }
            }
            Some(_) => {
                let (tok, span) = self.word()?;
                P::Atom(tok, span)
            }
            None => return Err("unexpected end".into()),
        };
        let mut w = 1.0f64;
        loop {
            match self.peek() {
                Some('*' | '!') => {
                    // `x!n` is tidal replicate, for onsets it's the same
                    // share-splitting `x*n` does.
                    self.i += 1;
                    let n = self.num()?;
                    if n.abs() > MAX_MULT {
                        return Err(format!("*{n} is too fast (max {MAX_MULT})"));
                    }
                    p = P::Fast(Box::new(p), n);
                }
                Some('/') => {
                    self.i += 1;
                    let n = self.num()?;
                    if n == 0.0 {
                        return Err("/0".into());
                    }
                    if n.abs() > MAX_MULT {
                        return Err(format!("/{n} is too slow (max {MAX_MULT})"));
                    }
                    p = P::SlowN(Box::new(p), n);
                }
                Some('@') => {
                    self.i += 1;
                    let n = self.num()?;
                    if n.abs() > MAX_WEIGHT {
                        return Err(format!("@{n} is too heavy (max {MAX_WEIGHT})"));
                    }
                    w = n;
                }
                Some('?') => {
                    self.i += 1;
                    p = P::Degrade(Box::new(p));
                }
                Some('(') => {
                    self.i += 1;
                    let pulses = self.int()?;
                    self.ws();
                    if !self.eat(',') {
                        return Err("euclid needs (pulses,steps[,rot])".into());
                    }
                    self.ws();
                    let steps = self.int()?;
                    self.ws();
                    let rot = if self.eat(',') {
                        self.ws();
                        self.int()?
                    } else {
                        0
                    };
                    self.ws();
                    if !self.eat(')') {
                        return Err("missing )".into());
                    }
                    if steps > MAX_EUCLID_STEPS {
                        return Err(format!(
                            "euclid needs ≤{MAX_EUCLID_STEPS} steps (got {steps})"
                        ));
                    }
                    let items = atoms_of(&p)
                        .ok_or_else(|| "euclid applies to atoms/atom lists".to_string())?;
                    p = P::Euclid(items, pulses, steps.max(1), rot);
                }
                _ => break,
            }
        }
        Ok((p, w))
    }
}

/// The atom tokens an element yields, for euclid item cycling,
/// `[a b](3,4)` cycles a,b over the pulses; `bd(3,4)` cycles bd.
fn atoms_of(p: &P) -> Option<Vec<(String, Span)>> {
    match p {
        P::Atom(t, s) => Some(vec![(t.clone(), *s)]),
        P::Seq(elems) => {
            let mut out = Vec::new();
            for (e, _) in elems {
                match e {
                    P::Atom(t, s) => out.push((t.clone(), *s)),
                    _ => return None,
                }
            }
            Some(out)
        }
        _ => None,
    }
}

// ===== semantics =====

/// The pattern's repeat period in cycles. Saturates at
/// `MAX_PERIOD + 1`, which `expand_str` rejects.
fn period(p: &P) -> i64 {
    match p {
        P::Atom(..) | P::Rest | P::Euclid(..) => 1,
        P::Seq(elems) => elems.iter().fold(1, |a, (e, _)| lcm(a, period(e))),
        P::Stack(bs) | P::Choose(bs) => bs.iter().fold(1, |a, b| lcm(a, period(b))),
        P::Alt(elems) => {
            let w: i64 = elems.iter().map(|(_, w)| *w as i64).sum();
            let inner = elems.iter().fold(1, |a, (e, _)| lcm(a, period(e)));
            w.saturating_mul(inner).min(MAX_PERIOD + 1)
        }
        P::Degrade(x) => period(x),
        // `x*(p/q)`: outer cycle c shows inner [c·p/q, …), back at the start once c·p/q is a
        // multiple of x's period, every `period(x)·q` cycles (maybe sooner)
        P::Fast(x, n) if *n > 0.0 => period(x).saturating_mul(ratio(*n).1).min(MAX_PERIOD + 1),
        P::SlowN(x, n) if *n > 0.0 => period(x).saturating_mul(ratio(*n).0).min(MAX_PERIOD + 1),
        P::Fast(..) | P::SlowN(..) => 1,
    }
}

/// bjorklund via Bresenham + left rotation, `euclid(3,4,2)` =
/// `[x x ~ x]`. `steps` clamps to [`MAX_EUCLID_STEPS`]: this is `pub`
/// for `music::euclid`, which hands user args straight in. The
/// allocation is one bool per step.
pub fn euclid(pulses: i64, steps: i64, rot: i64) -> Vec<bool> {
    let s = steps.clamp(1, MAX_EUCLID_STEPS);
    let p = pulses.clamp(0, s);
    let mut hits: Vec<bool> = (0..s).map(|i| (i * p / s) != ((i + 1) * p / s)).collect();
    let r = rot.rem_euclid(s) as usize;
    hits.rotate_left(r);
    hits
}

/// Push a hap, bounding the expansion. `*`/`!` nesting and euclid
/// hits can out-produce what a source's length suggests.
fn emit(out: &mut Vec<Hap>, h: Hap) -> Result<(), String> {
    if out.len() >= MAX_HAPS {
        return Err(format!("pattern expands past {MAX_HAPS} haps"));
    }
    out.push(h);
    Ok(())
}

/// Expand one outer cycle: `p` fills `[t0, t1)` at cycle index `cyc`.
/// `salt` threads a per-position seed so sibling `|`/`?` nodes don't
/// correlate. Errors only on [`MAX_HAPS`]. The count bound the
/// parser's per-modifier caps can't express (nesting compounds).
fn expand(p: &P, t0: f64, t1: f64, cyc: i64, salt: u64, out: &mut Vec<Hap>) -> Result<(), String> {
    match p {
        P::Atom(tok, (at, end)) => emit(
            out,
            Hap {
                start: t0,
                len: t1 - t0,
                tok: tok.clone(),
                at: *at,
                end: *end,
            },
        )?,
        P::Rest => {}
        P::Seq(elems) => {
            let w: f64 = elems.iter().map(|(_, w)| w).sum();
            // each bound from the running weight, not from the previous bound: summing
            // `(t1-t0)·ew/w` step by step drifts, and a drifted onset falls out of a `/n` slot
            let mut acc = 0.0;
            let mut cur = t0;
            for (i, (e, ew)) in elems.iter().enumerate() {
                acc += ew;
                let next = if i + 1 == elems.len() {
                    t1
                } else {
                    t0 + (t1 - t0) * acc / w
                };
                expand(e, cur, next, cyc, mix(salt, 31, i as u64), out)?;
                cur = next;
            }
        }
        P::Stack(branches) => {
            for (i, b) in branches.iter().enumerate() {
                expand(b, t0, t1, cyc, mix(salt, 37, i as u64), out)?;
            }
        }
        P::Alt(elems) => {
            let w: i64 = elems.iter().map(|(_, w)| *w as i64).sum();
            let pos = cyc.rem_euclid(w.max(1));
            let mut off = 0i64;
            for (i, (e, ew)) in elems.iter().enumerate() {
                if pos >= off && pos < off + *ew as i64 {
                    expand(
                        e,
                        t0,
                        t1,
                        cyc.div_euclid(w.max(1)),
                        mix(salt, 41, i as u64),
                        out,
                    )?;
                    return Ok(());
                }
                off += *ew as i64;
            }
        }
        P::Choose(branches) => {
            let i = pick(cyc, salt, branches.len() as i64) as usize;
            expand(&branches[i], t0, t1, cyc, mix(salt, 43, i as u64), out)?;
        }
        P::Fast(x, n) => {
            // Strudel's `fast`: outer cycle `cyc` shows inner time [cyc·n, (cyc+1)·n), so the
            // k-th repeat of `<a b>*2` is inner cycle 2·cyc+k (a b in every cycle) and a factor
            // below one slows. Integer factors keep exact bounds.
            if !(*n > 0.0) {
                return Ok(());
            }
            if n.fract() == 0.0 {
                let ni = *n as i64;
                for k in 0..ni {
                    let a = t0 + (t1 - t0) * k as f64 / n;
                    let b = if k + 1 == ni {
                        t1
                    } else {
                        t0 + (t1 - t0) * (k + 1) as f64 / n
                    };
                    let inner = cyc.saturating_mul(ni).saturating_add(k);
                    expand(x, a, b, inner, mix(salt, 47, k as u64), out)?;
                }
            } else {
                let lo = cyc as f64 * n;
                window(x, t0, t1, lo, *n, mix(salt, 47, 0), out)?;
            }
        }
        P::SlowN(x, n) => {
            if !(*n > 0.0) {
                return Ok(());
            }
            if n.fract() == 0.0 {
                // `x/6` at cycle 6q+r shows inner cycle q's slot [r/6, (r+1)/6), integer
                // arithmetic for the slot, so no onset drifts out of it
                let ni = *n as i64;
                let lo = cyc.div_euclid(ni) as f64 + cyc.rem_euclid(ni) as f64 / n;
                window(x, t0, t1, lo, 1.0 / n, mix(salt, 53, 0), out)?;
            } else {
                window(x, t0, t1, cyc as f64 / n, 1.0 / n, mix(salt, 53, 0), out)?;
            }
        }
        P::Degrade(x) => {
            let mut inner = Vec::new();
            expand(x, t0, t1, cyc, salt.wrapping_mul(59), &mut inner)?;
            for h in inner {
                let hs = (h.start * 997.0) as i64 as u64
                    ^ h.tok
                        .bytes()
                        .fold(0u64, |a, b| a.wrapping_mul(131).wrapping_add(b as u64));
                if pick(cyc, salt ^ hs, 2) == 0 {
                    emit(out, h)?;
                }
            }
        }
        P::Euclid(items, pulses, steps, rot) => {
            let hits = euclid(*pulses, *steps, *rot);
            let step = (t1 - t0) / *steps as f64;
            let mut k = 0usize;
            for (i, on) in hits.iter().enumerate() {
                if !on {
                    continue;
                }
                let (tok, (at, end)) = &items[k % items.len()];
                emit(
                    out,
                    Hap {
                        start: t0 + i as f64 * step,
                        len: step,
                        tok: tok.clone(),
                        at: *at,
                        end: *end,
                    },
                )?;
                k += 1;
            }
        }
    }
    Ok(())
}

/// `salt·k + i` with wrapping arithmetic: deep nesting overflows u64, which is only a hash input
/// here (a plain `*`/`+` panics in a debug build).
fn mix(salt: u64, k: u64, i: u64) -> u64 {
    salt.wrapping_mul(k).wrapping_add(i)
}

/// Onset tolerance in inner cycles: a float onset this close below a window's start still
/// belongs to that window.
const EPS: f64 = 1e-9;

/// Show inner time `[lo, lo+width)` of `x` in the outer span `[t0, t1)`: expand every inner cycle
/// the window touches and keep the haps whose onset falls inside it, scaled by `1/width`.
fn window(
    x: &P,
    t0: f64,
    t1: f64,
    lo: f64,
    width: f64,
    salt: u64,
    out: &mut Vec<Hap>,
) -> Result<(), String> {
    let hi = lo + width;
    let scale = (t1 - t0) / width;
    let first = (lo + EPS).floor() as i64;
    let last = (hi - EPS).ceil() as i64;
    for j in first..last.max(first + 1) {
        let mut inner = Vec::new();
        expand(x, 0.0, 1.0, j, mix(salt, 1, (j - first) as u64), &mut inner)?;
        for h in inner {
            let onset = j as f64 + h.start;
            if onset >= lo - EPS && onset < hi - EPS {
                emit(
                    out,
                    Hap {
                        start: t0 + (onset - lo).max(0.0) * scale,
                        len: h.len * scale,
                        ..h
                    },
                )?;
            }
        }
    }
    Ok(())
}

/// `n` as `p/q` with `q ≤ MAX_MULT`, for periods of fractional speeds.
fn ratio(n: f64) -> (i64, i64) {
    for q in 1..=MAX_MULT as i64 {
        let p = n * q as f64;
        if (p - p.round()).abs() < 1e-6 {
            return ((p.round() as i64).max(1), q);
        }
    }
    ((n * MAX_MULT).round().max(1.0) as i64, MAX_MULT as i64)
}

/// `|`/`?` pick via a cycle hash, so they aren't periodic at the
/// structural period. Expand them over a 64-period window instead
/// (deterministic, tape-safe, loops every 64·period).
fn has_rand(p: &P) -> bool {
    match p {
        P::Choose(_) | P::Degrade(_) => true,
        P::Seq(elems) | P::Alt(elems) => elems.iter().any(|(e, _)| has_rand(e)),
        P::Stack(bs) => bs.iter().any(has_rand),
        P::Fast(x, _) | P::SlowN(x, _) => has_rand(x),
        _ => false,
    }
}

/// Parse + expand a pattern string → (period in cycles, haps sorted
/// by start). Hap positions run `[0, period)`.
pub fn expand_str(s: &str) -> Result<(i64, Vec<Hap>), String> {
    expand_str_at(s).map_err(|(e, _)| e)
}

/// [`expand_str`] with the char offset the parser had reached when it
/// failed, what a compile-time check points at inside the literal. An
/// expansion-bound error (period, hap count) points at offset 0.
pub fn expand_str_at(s: &str) -> Result<(i64, Vec<Hap>), (String, usize)> {
    let mut psr = Psr {
        c: s.chars().collect(),
        i: 0,
    };
    let p = match psr.pat(0) {
        Ok(p) => p,
        Err(e) => return Err((e, psr.i)),
    };
    psr.ws();
    if psr.i != psr.c.len() {
        return Err((format!("trailing input at {}", psr.i), psr.i));
    }
    let per = if has_rand(&p) {
        period(&p).saturating_mul(64)
    } else {
        period(&p)
    };
    if !(1..=MAX_PERIOD).contains(&per) {
        return Err((
            format!("pattern's period is {per} cycles (allowed 1..={MAX_PERIOD})"),
            0,
        ));
    }
    let mut out = Vec::new();
    for c in 0..per {
        expand(&p, c as f64, c as f64 + 1.0, c, 0, &mut out).map_err(|e| (e, 0))?;
    }
    out.sort_by(|a, b| a.start.total_cmp(&b.start));
    Ok((per, out))
}

/// The top-level steps of a pattern string as char spans. Whitespace
/// splits at bracket depth 0, so `[a b]`, `<a b>` and `x(3,8)` are each
/// one step. The grid's columns and the step toggle both read this, so
/// a click rewrites exactly the step it hit. Stray closers never push
/// the depth below zero.
pub fn top_items(s: &str) -> Vec<Span> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut cur: Option<usize> = None;
    let mut n = 0;
    for (i, ch) in s.chars().enumerate() {
        n = i + 1;
        if depth == 0 && ch.is_whitespace() {
            if let Some(a) = cur.take() {
                out.push((a, i));
            }
            continue;
        }
        if cur.is_none() {
            cur = Some(i);
        }
        match ch {
            '[' | '<' | '(' => depth += 1,
            ']' | '>' | ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    if let Some(a) = cur {
        out.push((a, n));
    }
    out
}

/// Frames one cycle of a keys pattern may resolve to, `right@5 up@2`
/// needs 7, `[a b c]@5 d@2` needs 21; past this the pattern is asking
/// for sub-frame timing a 60 Hz game can't see.
pub const MAX_KEY_FRAMES: i64 = 600;

/// Smallest `q ≤ MAX_KEY_FRAMES` with `x·q` integral, or `None`.
fn denom(x: f64) -> Option<i64> {
    (1..=MAX_KEY_FRAMES).find(|&q| {
        let p = x * q as f64;
        (p - p.round()).abs() < 1e-6
    })
}

/// The held-key name a keys token means: the arrows and a few named
/// keys get their short spellings (`right` is `arrowright`, `space` is
/// `" "`), everything else is the key as written. The lowercased
/// `key` the host feeds `input().held`.
pub fn key_name(tok: &str) -> String {
    match tok {
        "up" | "down" | "left" | "right" => format!("arrow{tok}"),
        "space" => " ".into(),
        "esc" => "escape".into(),
        _ => tok.to_string(),
    }
}

/// A keys pattern as held-key sets, one per frame: `right@5 up@2` is
/// five frames of `arrowright` then two of `arrowup`; `[up,right]@2`
/// holds both (a stack is parallel, a sequence is serial, the same two
/// axes the music notation has). The frame rate is the finest the
/// pattern needs: the smallest `n` such that every hap boundary lands
/// on a frame edge, so weights read as frame counts whenever they can.
/// Returns `(frames per cycle, frames)`; `frames.len()` is `period × n`.
pub fn keys_frames(s: &str) -> Result<(i64, Vec<Vec<String>>), String> {
    let (per, haps) = expand_str(s)?;
    let mut n: i64 = 1;
    for h in &haps {
        for x in [h.start, h.start + h.len] {
            let q = denom(x).ok_or_else(|| {
                format!("keys: a step boundary at {x:.4} cycles needs more than {MAX_KEY_FRAMES} frames per cycle")
            })?;
            n = lcm(n, q);
            if n > MAX_KEY_FRAMES {
                return Err(format!(
                    "keys: the steps need more than {MAX_KEY_FRAMES} frames per cycle"
                ));
            }
        }
    }
    let total = (per as usize).saturating_mul(n as usize);
    if total > MAX_HAPS {
        return Err(format!("keys: {total} frames is past the {MAX_HAPS} cap"));
    }
    let mut frames = Vec::with_capacity(total);
    for f in 0..total as i64 {
        // sample mid-frame so a boundary that landed a float hair off
        // still reads on the right side of it
        let t = (f as f64 + 0.5) / n as f64;
        let mut held: Vec<String> = haps
            .iter()
            .filter(|h| h.start <= t && t < h.start + h.len)
            .map(|h| key_name(&h.tok))
            .collect();
        held.sort();
        held.dedup();
        frames.push(held);
    }
    Ok((n, frames))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn toks(s: &str) -> (i64, Vec<(f64, String)>) {
        let (p, h) = expand_str(s).unwrap();
        (p, h.into_iter().map(|h| (h.start, h.tok)).collect())
    }

    #[test]
    fn basics() {
        assert_eq!(toks("bd"), (1, vec![(0.0, "bd".into())]));
        assert_eq!(
            toks("bd sd"),
            (1, vec![(0.0, "bd".into()), (0.5, "sd".into())])
        );
        assert_eq!(
            toks("bd*2"),
            (1, vec![(0.0, "bd".into()), (0.5, "bd".into())])
        );
        assert_eq!(
            toks("[bd sd] cp"),
            (
                1,
                vec![(0.0, "bd".into()), (0.25, "sd".into()), (0.5, "cp".into())]
            )
        );
        assert_eq!(toks("bd ~ sd ~").1.len(), 2);
        assert_eq!(toks("bd:2"), (1, vec![(0.0, "bd:2".into())]));
    }

    #[test]
    fn alternates_and_slow() {
        let (p, h) = toks("<bd sd>");
        assert_eq!(p, 2);
        assert_eq!(h, vec![(0.0, "bd".into()), (1.0, "sd".into())]);
        // `<x@7 ~>`, seven on cycles then one rest
        let (p, h) = toks("<x@7 ~>");
        assert_eq!(p, 8);
        assert_eq!(h.len(), 7);
        // `bd/2`, every other cycle
        let (p, h) = toks("bd/2");
        assert_eq!(p, 2);
        assert_eq!(h, vec![(0.0, "bd".into())]);
        // `<a b>/2`, a occupies cycles 0-1, b cycles 2-3
        let (p, h) = toks("<a b>/2");
        assert_eq!(p, 4);
        assert_eq!(h, vec![(0.0, "a".into()), (2.0, "b".into())]);
    }

    #[test]
    fn stack_euclid_weight() {
        let (_, h) = toks("a, b*2");
        assert_eq!(
            h,
            vec![(0.0, "a".into()), (0.0, "b".into()), (0.5, "b".into())]
        );
        // [4 6](3,4,2), three hits over four steps, items cycling 4,6,4
        let (_, h) = toks("[4 6](3,4,2)");
        assert_eq!(
            h,
            vec![(0.0, "4".into()), (0.25, "6".into()), (0.75, "4".into())]
        );
        // a@3 b, a takes 3/4 of the share
        let (_, h) = toks("a@3 b");
        assert_eq!(h, vec![(0.0, "a".into()), (0.75, "b".into())]);
    }

    #[test]
    fn choice_is_deterministic_and_varied() {
        let (p, h) = toks("a|b");
        assert_eq!(p, 64);
        assert!(h.iter().any(|(_, t)| t == "a"));
        assert!(h.iter().any(|(_, t)| t == "b"));
        assert_eq!(toks("a|b"), toks("a|b"));
    }

    /// Every hap knows its token's char span in the source, through
    /// subdivision, alternation, speed windows and euclid cycling.
    #[test]
    fn haps_carry_token_spans() {
        let spans = |s: &str| -> Vec<(String, usize, usize)> {
            expand_str(s)
                .unwrap()
                .1
                .into_iter()
                .map(|h| (h.tok, h.at, h.end))
                .collect()
        };
        assert_eq!(
            spans("bd sd"),
            vec![("bd".into(), 0, 2), ("sd".into(), 3, 5)]
        );
        // a repeat is the same token twice
        assert_eq!(
            spans("bd*2"),
            vec![("bd".into(), 0, 2), ("bd".into(), 0, 2)]
        );
        assert_eq!(
            spans("[bd sd] cp"),
            vec![
                ("bd".into(), 1, 3),
                ("sd".into(), 4, 6),
                ("cp".into(), 8, 10)
            ]
        );
        assert_eq!(
            spans("<a b>/2"),
            vec![("a".into(), 1, 2), ("b".into(), 3, 4)]
        );
        // euclid cycles the item list, each hit points at its item
        assert_eq!(
            spans("[4 6](3,4,2)"),
            vec![("4".into(), 1, 2), ("6".into(), 3, 4), ("4".into(), 1, 2)]
        );
    }

    /// `top_items` is the grid's column rule: one span per depth-0 step.
    #[test]
    fn top_items_splits_at_depth_zero() {
        fn items(s: &str) -> Vec<&str> {
            top_items(s).into_iter().map(|(a, b)| &s[a..b]).collect()
        }
        assert_eq!(
            items("bd ~ [sd sd] <cp hh>"),
            vec!["bd", "~", "[sd sd]", "<cp hh>"]
        );
        // a euclid's parens hold its args together, the bug the TS splitter had
        assert_eq!(items("bd(3,8) sd"), vec!["bd(3,8)", "sd"]);
        assert_eq!(items("  bd   sd  "), vec!["bd", "sd"]);
        assert_eq!(items(""), Vec::<&str>::new());
    }

    // r[verify tape.keys]
    /// `keys_frames`: weights read as frame counts, a stack holds keys
    /// together, alternation spans cycles, and the frame rate is the
    /// finest the boundaries need.
    #[test]
    fn keys_frames_serial_and_parallel() {
        let (n, f) = keys_frames("right@5 up@2").unwrap();
        assert_eq!(n, 7);
        assert_eq!(f.len(), 7);
        assert!(f[..5].iter().all(|h| h == &vec!["arrowright".to_string()]));
        assert!(f[5..].iter().all(|h| h == &vec!["arrowup".to_string()]));
        // a stack is parallel: both keys held for the step
        let (n, f) = keys_frames("right@2 [up,right]@1").unwrap();
        assert_eq!(n, 3);
        assert_eq!(f[2], vec!["arrowright".to_string(), "arrowup".to_string()]);
        assert_eq!(keys_frames("space").unwrap().1, vec![vec![" ".to_string()]]);
        // a rest holds nothing
        let (_, f) = keys_frames("a ~").unwrap();
        assert_eq!(f, vec![vec!["a".to_string()], vec![]]);
        // alternation: two cycles, one frame each
        let (n, f) = keys_frames("<a b>").unwrap();
        assert_eq!((n, f.len()), (1, 2));
        assert_eq!(f[1], vec!["b".to_string()]);
        // nested shares compound the frame rate: 5 steps of 3 + 2
        let (n, f) = keys_frames("[a b c]@5 d@2").unwrap();
        assert_eq!((n, f.len()), (21, 21));
        assert_eq!(f[4], vec!["a".to_string()]);
        assert_eq!(f[5], vec!["b".to_string()]);
        assert_eq!(f[15], vec!["d".to_string()]);
        // too fine to be frames is an error, not a silent truncation
        assert!(keys_frames("a@601 b").is_err());
        assert!(keys_frames("[a b").is_err());
    }

    #[test]
    fn errors() {
        assert!(expand_str("[a b").is_err());
        assert!(expand_str("a, b | c").is_err());
        assert!(expand_str("").is_err());
        // the failing offset rides along for the compile-time check
        assert_eq!(expand_str_at("bd sd ]").unwrap_err().1, 6);
        assert_eq!(expand_str_at("[a b").unwrap_err().1, 4);
    }

    #[test]
    fn expansion_is_bounded() {
        // modifiers that would loop/allocate past the caps are errors,
        // not hangs, every check site warns and plays silence
        assert!(expand_str("x/99999").is_err()); // past MAX_PERIOD via /n
        assert!(expand_str("x*99999").is_err()); // past MAX_MULT
        assert!(expand_str("x@99999").is_err()); // past MAX_WEIGHT
        assert!(expand_str("x(1,99999)").is_err()); // past MAX_EUCLID_STEPS
        assert!(expand_str("x*99999999999999999999999999999").is_err()); // inf literal
                                                                         // nesting compounds: each * is legal alone, the product isn't
        assert!(expand_str("x*1024*1024").is_err()); // past MAX_HAPS
                                                     // a `|`-windowed pattern's 64× structural period counts too
        assert!(expand_str("[a|b]/128").is_err());
        // caps still admit real patterns
        assert!(expand_str("bd*8 sd*16").is_ok());
        assert!(expand_str("x(3,8)").is_ok());
        assert!(expand_str("x/64").is_ok());
    }

    #[test]
    fn slow_keeps_every_slot() {
        // `[a b c d e f]/6`, one step per cycle; float drift used to drop `f` in cycle 5
        let (p, h) = toks("[a b c d e f]/6");
        assert_eq!(p, 6);
        let got: Vec<&str> = h.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(got, ["a", "b", "c", "d", "e", "f"]);
        for (i, (start, _)) in h.iter().enumerate() {
            assert!((start - i as f64).abs() < 1e-9, "{h:?}");
        }
        let (_, h) = toks("[a b c d e f g]/7");
        assert_eq!(h.len(), 7, "{h:?}");
    }

    #[test]
    fn fast_advances_the_inner_cycle() {
        // Strudel: `<a b>*2` plays `a b` in every cycle
        let (_, h) = toks("<a b>*2");
        let got: Vec<(f64, &str)> = h.iter().map(|(s, t)| (*s, t.as_str())).collect();
        assert_eq!(got[..2], [(0.0, "a"), (0.5, "b")]);
        assert!(
            got.chunks(2).all(|c| c[0].1 == "a" && c[1].1 == "b"),
            "{got:?}"
        );
        // `x*0.5` slows: one onset every two cycles
        let (p, h) = toks("x*0.5");
        assert_eq!(p, 2);
        assert_eq!(h, vec![(0.0, "x".into())]);
        // `[a b]*1.5`, three onsets over two cycles
        let (p, h) = toks("[a b]*1.5");
        assert_eq!(p, 2);
        let got: Vec<&str> = h.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(got, ["a", "b", "a", "b", "a", "b"]);
        assert!((h[1].0 - 1.0 / 3.0).abs() < 1e-9, "{h:?}");
        // a zero or negative factor is silence, not a panic
        assert!(toks("x*0").1.is_empty());
    }

    #[test]
    fn deep_nesting_hashes_without_overflow() {
        // the per-position salt multiplies at every level, wrapping, not a debug-build panic
        let deep = "[[[[[[[[[[[[[[a? b]]]]]]]]]]]]]]";
        assert!(expand_str(deep).is_ok());
        // past the caps or not, deep `|`/`?` nesting must answer, not panic
        let _ = expand_str("[[[[[[[[[[[[[[[[[[[[x|y z?]]]]]]]]]]]]]]]]]]] w");
    }
}
