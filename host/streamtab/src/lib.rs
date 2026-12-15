//! Out-of-core streaming tables for `data` cards.
//!
//! A [`Table`] sits over the raw bytes of a CSV or TSV file and never holds
//! a decoded row it was not asked for. Opening a table makes one pass over
//! the bytes and keeps only a row-group index: the byte offset of every
//! [`GROUP_ROWS`]-th record. A 2,000,000-row file has 489 groups, so the
//! index is about 4 KB. Then:
//!
//! - [`Table::window`] decodes only the rows of a viewport (one or two
//!   groups are read).
//! - [`Table::query`] runs a filter, aggregates, a group-by or a projected
//!   scan one row group at a time. Each group is decoded column by column,
//!   and only the columns the query names are decoded. Working memory is
//!   one group's columns plus the accumulators.
//! - Numeric columns keep a min/max per group (a zone map) once a query
//!   has decoded them, so a later range filter skips whole groups.
//!
//! The bytes come from a [`Source`]: memory (`Vec<u8>`, the browser case,
//! where the bytes sit in wasm linear memory and not on the JS heap) or,
//! on native targets, a file read by offset ([`FileSource`]), which keeps
//! the bytes on disk.
//!
//! The CSV dialect is RFC 4180 with the usual relaxations: `"` quotes a
//! field and `""` escapes a quote, a quoted field may hold newlines, a
//! trailing `\r` is dropped, and blank lines are skipped. The first
//! non-blank record is the header. The separator is `,`, or a tab or `;`
//! when the header has those and no comma.
// r[impl data.stream.index]

pub mod circuit;
pub mod eager;
pub mod query;
pub mod synth;

pub use query::{Agg, Answer, CmpOp, Lit, Pred, Query};

/// Records per row group. A window of 100 rows touches at most two groups;
/// a query holds one group's decoded columns at a time.
pub const GROUP_ROWS: usize = 4096;

/// Bytes read per step while a [`FileSource`] is indexed.
pub const SCAN_CHUNK: usize = 1 << 20;

/// Random-access bytes under a table.
pub trait Source {
    /// Total length in bytes.
    fn len(&self) -> u64;
    /// Fill `buf` from offset `off`. The range is always inside `len`.
    fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()>;
    /// The whole source as one slice, when it is in memory (no copies).
    fn as_slice(&self) -> Option<&[u8]> {
        None
    }
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl Source for Vec<u8> {
    fn len(&self) -> u64 {
        self.as_slice().len() as u64
    }
    fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
        let o = off as usize;
        buf.copy_from_slice(&self[o..o + buf.len()]);
        Ok(())
    }
    fn as_slice(&self) -> Option<&[u8]> {
        Some(self)
    }
}

/// A file read by offset: the bytes stay on disk, and the table reads one
/// row group at a time.
#[cfg(unix)]
pub struct FileSource {
    file: std::fs::File,
    len: u64,
}

#[cfg(unix)]
impl FileSource {
    pub fn open(path: impl AsRef<std::path::Path>) -> std::io::Result<Self> {
        let file = std::fs::File::open(path)?;
        let len = file.metadata()?.len();
        Ok(FileSource { file, len })
    }
}

#[cfg(unix)]
impl Source for FileSource {
    fn len(&self) -> u64 {
        self.len
    }
    fn read_at(&self, off: u64, buf: &mut [u8]) -> std::io::Result<()> {
        use std::os::unix::fs::FileExt;
        self.file.read_exact_at(buf, off)
    }
}

/// The value type a column holds, guessed from the first row group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Every non-empty sampled cell parses as a number.
    Num,
    /// Anything else.
    Text,
}

/// The row-group index: what opening a table produces.
#[derive(Clone, Debug, Default)]
pub struct Index {
    /// Byte range of the header record (end excludes the newline).
    pub header: Option<(u64, u64)>,
    /// Data records (blank lines and the header excluded).
    pub rows: u64,
    /// Byte offset where record `g * GROUP_ROWS` starts.
    pub group_starts: Vec<u64>,
    /// Total bytes indexed.
    pub end: u64,
}

const LO: u64 = 0x0101_0101_0101_0101;
const HI: u64 = 0x8080_8080_8080_8080;

#[inline]
fn has_byte(w: u64, b: u8) -> u64 {
    let x = w ^ (LO * b as u64);
    x.wrapping_sub(LO) & !x & HI
}

/// Builds an [`Index`] from bytes fed in order, in chunks of any size.
/// The URL loader feeds network chunks as they arrive, so the index is
/// ready when the last byte is.
#[derive(Clone, Debug, Default)]
pub struct IndexBuilder {
    pos: u64,
    in_quote: bool,
    line_start: u64,
    prev_byte: u8,
    /// one past the last closing quote: a `"` there is a `""` escape and
    /// opens the quote again
    after_close: u64,
    /// the header line's bytes while it is scanned, for its separator
    head: Vec<u8>,
    head_done: bool,
    /// the separator, once the header line has ended
    sep: Option<u8>,
    idx: Index,
}

/// Can a quote at this point open a quoted field? Only at a field start:
/// at the start of a line or right after a separator. Before the header
/// has ended, any of the three separators counts.
#[inline]
fn opens_field(prev: u8, sep: Option<u8>) -> bool {
    match sep {
        Some(s) => prev == s || prev == b'\n',
        None => matches!(prev, b',' | b'\t' | b';' | b'\n'),
    }
}

impl IndexBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Bytes fed so far.
    pub fn fed(&self) -> u64 {
        self.pos
    }

    /// Data rows complete so far.
    pub fn rows(&self) -> u64 {
        self.idx.rows
    }

    #[inline]
    fn end_line(&mut self, end: u64, last: u8) {
        let len = end - self.line_start;
        let blank = len == 0 || (len == 1 && last == b'\r');
        if !blank {
            if self.idx.header.is_none() {
                self.idx.header = Some((self.line_start, end));
                self.sep = Some(detect_sep(&self.head));
                self.head = Vec::new();
            } else {
                if self.idx.rows % GROUP_ROWS as u64 == 0 {
                    self.idx.group_starts.push(self.line_start);
                }
                self.idx.rows += 1;
            }
        }
        self.line_start = end + 1;
    }

    /// Index the next chunk. Only `\n` and `"` matter, so the scan tests
    /// eight bytes per step and stops only at those two.
    pub fn feed(&mut self, chunk: &[u8]) {
        if !self.head_done {
            let mut c = chunk;
            if self.head.is_empty() {
                // blank lines before the header
                let k = c.iter().position(|&b| b != b'\n' && b != b'\r').unwrap_or(c.len());
                c = &c[k..];
            }
            let room = (1usize << 16).saturating_sub(self.head.len());
            self.head.extend_from_slice(&c[..c.len().min(room)]);
            // only the first line matters; cut at its newline when seen
            if let Some(nl) = self.head.iter().position(|&b| b == b'\n') {
                self.head.truncate(nl);
                self.head_done = true;
            } else if self.head.len() >= 1 << 16 {
                self.head_done = true;
            }
        }
        let base = self.pos;
        let n = chunk.len();
        let mut i = 0usize;
        while i < n {
            // Find the next `\n` or `"` (only `"` inside quotes).
            let mut j = i;
            loop {
                if j + 8 <= n {
                    let w = u64::from_le_bytes(chunk[j..j + 8].try_into().unwrap());
                    let m = if self.in_quote { has_byte(w, b'"') } else { has_byte(w, b'\n') | has_byte(w, b'"') };
                    if m == 0 {
                        j += 8;
                        continue;
                    }
                    j += (m.trailing_zeros() / 8) as usize;
                    break;
                }
                while j < n && chunk[j] != b'"' && (self.in_quote || chunk[j] != b'\n') {
                    j += 1;
                }
                break;
            }
            if j >= n {
                break;
            }
            if chunk[j] == b'"' {
                let at = base + j as u64;
                if self.in_quote {
                    self.in_quote = false;
                    self.after_close = at + 1;
                } else {
                    let prev = if j > 0 { chunk[j - 1] } else { self.prev_byte };
                    let line_start = at == self.line_start;
                    let escape = self.after_close == at;
                    if line_start || escape || opens_field(prev, self.sep) {
                        self.in_quote = true;
                    }
                }
            } else {
                let at = base + j as u64;
                let last = if j > 0 { chunk[j - 1] } else { self.prev_byte };
                self.end_line(at, last);
            }
            i = j + 1;
        }
        if n > 0 {
            self.prev_byte = chunk[n - 1];
        }
        self.pos += n as u64;
    }

    /// Close the last record (a file need not end in a newline).
    pub fn finish(mut self) -> Index {
        if self.pos > self.line_start {
            let (end, last) = (self.pos, self.prev_byte);
            self.end_line(end, last);
        }
        self.idx.end = self.pos;
        self.idx
    }
}

/// One field of a record: its byte span in the group buffer, and whether
/// it was quoted with `""` escapes inside.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Span {
    pub start: u32,
    pub end: u32,
    pub escaped: bool,
}

impl Span {
    pub fn text<'a>(&self, buf: &'a [u8]) -> std::borrow::Cow<'a, str> {
        let raw = &buf[self.start as usize..self.end as usize];
        if self.escaped {
            let s = String::from_utf8_lossy(raw).replace("\"\"", "\"");
            std::borrow::Cow::Owned(s)
        } else {
            String::from_utf8_lossy(raw)
        }
    }
    pub fn bytes<'a>(&self, buf: &'a [u8]) -> &'a [u8] {
        &buf[self.start as usize..self.end as usize]
    }
}

/// Walks records in a byte buffer with the index's rules (blank lines
/// skipped, quotes span newlines).
pub(crate) struct Records<'a> {
    s: &'a [u8],
    i: usize,
    sep: u8,
}

impl<'a> Records<'a> {
    pub fn new(s: &'a [u8], sep: u8) -> Self {
        Records { s, i: 0, sep }
    }

    /// The next record's fields into `out`. False at the end.
    pub fn next_into(&mut self, out: &mut Vec<Span>) -> bool {
        out.clear();
        let s = self.s;
        let n = s.len();
        // skip blank lines
        loop {
            if self.i >= n {
                return false;
            }
            if s[self.i] == b'\n' {
                self.i += 1;
            } else if s[self.i] == b'\r' && (self.i + 1 == n || s[self.i + 1] == b'\n') {
                self.i += if self.i + 1 == n { 1 } else { 2 };
            } else {
                break;
            }
        }
        loop {
            let mut i = self.i;
            let span;
            if i < n && s[i] == b'"' {
                i += 1;
                let start = i;
                let mut escaped = false;
                loop {
                    if i >= n {
                        break;
                    }
                    if s[i] == b'"' {
                        if i + 1 < n && s[i + 1] == b'"' {
                            escaped = true;
                            i += 2;
                            continue;
                        }
                        break;
                    }
                    i += 1;
                }
                span = Span { start: start as u32, end: i as u32, escaped };
                i = (i + 1).min(n);
                // anything after the closing quote up to the separator is dropped
                while i < n && s[i] != self.sep && s[i] != b'\n' {
                    i += 1;
                }
            } else {
                let start = i;
                while i < n && s[i] != self.sep && s[i] != b'\n' {
                    i += 1;
                }
                let mut end = i;
                if end > start && s[end - 1] == b'\r' && (i == n || s[i] == b'\n') {
                    end -= 1;
                }
                span = Span { start: start as u32, end: end as u32, escaped: false };
            }
            out.push(span);
            if i < n && s[i] == self.sep {
                self.i = i + 1;
                continue;
            }
            self.i = if i < n { i + 1 } else { n };
            return true;
        }
    }
}

/// Number parse for cells: plain decimal or exponent forms, an optional
/// leading `+`/`-`. Empty or anything else is `None`.
#[inline]
pub fn parse_num(b: &[u8]) -> Option<f64> {
    let t = trim_ascii(b);
    if t.is_empty() {
        return None;
    }
    let c = t[0];
    if !(c.is_ascii_digit() || c == b'-' || c == b'+' || c == b'.') {
        return None;
    }
    // integers: the common case, without going through str
    if t.len() <= 15 {
        let (neg, digits) = match c {
            b'-' => (true, &t[1..]),
            b'+' => (false, &t[1..]),
            _ => (false, t),
        };
        if !digits.is_empty() && digits.iter().all(|d| d.is_ascii_digit()) {
            let mut v: i64 = 0;
            for d in digits {
                v = v * 10 + (d - b'0') as i64;
            }
            return Some(if neg { -(v as f64) } else { v as f64 });
        }
    }
    std::str::from_utf8(t).ok()?.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn trim_ascii(b: &[u8]) -> &[u8] {
    let mut s = 0;
    let mut e = b.len();
    while s < e && b[s].is_ascii_whitespace() {
        s += 1;
    }
    while e > s && b[e - 1].is_ascii_whitespace() {
        e -= 1;
    }
    &b[s..e]
}

/// Bytes of one or more row groups, borrowed from memory or read from
/// a file.
pub(crate) enum Bytes<'a> {
    Borrowed(&'a [u8]),
    Owned(Vec<u8>),
}

impl std::ops::Deref for Bytes<'_> {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match self {
            Bytes::Borrowed(s) => s,
            Bytes::Owned(v) => v,
        }
    }
}

/// Min/max of a numeric column over one row group, filled the first time
/// a query decodes that column there.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Zone {
    pub min: f64,
    pub max: f64,
    /// some non-empty cell did not parse as a number
    pub has_text: bool,
}

/// A streaming table over a [`Source`].
pub struct Table<S: Source> {
    src: S,
    idx: Index,
    sep: u8,
    header: Vec<String>,
    kinds: Vec<Kind>,
    /// zone maps: `zones[col][group]`
    pub(crate) zones: Vec<Vec<Option<Zone>>>,
}

/// Separator for a header line: a tab or `;` when present without commas.
pub fn detect_sep(header: &[u8]) -> u8 {
    let has = |c: u8| header.contains(&c);
    if has(b',') {
        b','
    } else if has(b'\t') {
        b'\t'
    } else if has(b';') {
        b';'
    } else {
        b','
    }
}

impl<S: Source> Table<S> {
    /// Index the source in one pass ([`SCAN_CHUNK`] bytes at a time for a
    /// file; the whole slice for memory) and read the header.
    pub fn open(src: S) -> std::io::Result<Self> {
        let mut b = IndexBuilder::new();
        if let Some(s) = src.as_slice() {
            b.feed(s);
        } else {
            let len = src.len();
            let mut buf = vec![0u8; SCAN_CHUNK];
            let mut off = 0u64;
            while off < len {
                let k = ((len - off) as usize).min(SCAN_CHUNK);
                src.read_at(off, &mut buf[..k])?;
                b.feed(&buf[..k]);
                off += k as u64;
            }
        }
        Ok(Self::from_index(src, b.finish()))
    }

    /// A table from an index already built (the incremental loader).
    pub fn from_index(src: S, idx: Index) -> Self {
        let (header, sep) = match idx.header {
            Some((a, e)) => {
                let raw = read_range(&src, a, e);
                let sep = detect_sep(&raw);
                let mut rec = Records::new(&raw, sep);
                let mut spans = Vec::new();
                rec.next_into(&mut spans);
                (spans.iter().map(|sp| sp.text(&raw).trim().to_string()).collect::<Vec<_>>(), sep)
            }
            None => (Vec::new(), b','),
        };
        let ncols = header.len();
        let mut t = Table {
            src,
            sep,
            kinds: vec![Kind::Text; ncols],
            zones: vec![vec![None; idx.group_starts.len()]; ncols],
            header,
            idx,
        };
        t.kinds = t.infer_kinds();
        t
    }

    fn infer_kinds(&self) -> Vec<Kind> {
        let n = self.header.len();
        if self.idx.group_starts.is_empty() {
            return vec![Kind::Text; n];
        }
        let mut num = vec![true; n];
        let mut seen = vec![false; n];
        let bytes = self.group_bytes(0);
        let mut rec = Records::new(&bytes, self.sep);
        let mut spans = Vec::new();
        let mut k = 0;
        while k < 1000 && rec.next_into(&mut spans) {
            for (c, sp) in spans.iter().enumerate().take(n) {
                let b = sp.bytes(&bytes);
                if trim_ascii(b).is_empty() {
                    continue;
                }
                seen[c] = true;
                if parse_num(b).is_none() {
                    num[c] = false;
                }
            }
            k += 1;
        }
        (0..n).map(|c| if num[c] && seen[c] { Kind::Num } else { Kind::Text }).collect()
    }

    pub fn rows(&self) -> u64 {
        self.idx.rows
    }
    pub fn header(&self) -> &[String] {
        &self.header
    }
    pub fn kinds(&self) -> &[Kind] {
        &self.kinds
    }
    pub fn groups(&self) -> usize {
        self.idx.group_starts.len()
    }
    pub fn byte_len(&self) -> u64 {
        self.idx.end
    }
    pub fn sep(&self) -> u8 {
        self.sep
    }
    pub fn index(&self) -> &Index {
        &self.idx
    }
    /// Bytes the table keeps besides its source: the index and zone maps.
    pub fn resident_bytes(&self) -> usize {
        self.idx.group_starts.capacity() * 8
            + self.zones.iter().map(|z| z.capacity() * std::mem::size_of::<Option<Zone>>()).sum::<usize>()
            + self.header.iter().map(|h| h.capacity() + 24).sum::<usize>()
    }

    /// Rows in group `g`.
    pub fn group_len(&self, g: usize) -> usize {
        let full = (g + 1) * GROUP_ROWS;
        if full as u64 <= self.idx.rows {
            GROUP_ROWS
        } else {
            (self.idx.rows as usize).saturating_sub(g * GROUP_ROWS)
        }
    }

    fn group_end(&self, g: usize) -> u64 {
        self.idx.group_starts.get(g + 1).copied().unwrap_or(self.idx.end)
    }

    /// Group `g`'s bytes: a slice of memory, or one read from the file.
    pub(crate) fn group_bytes(&self, g: usize) -> Bytes<'_> {
        let (a, e) = (self.idx.group_starts[g], self.group_end(g));
        match self.src.as_slice() {
            Some(s) => Bytes::Borrowed(&s[a as usize..e as usize]),
            None => Bytes::Owned(read_range(&self.src, a, e)),
        }
    }

    /// Rows `offset .. offset + limit` (clamped), every column, as text.
    /// Reads only the groups the window touches.
    pub fn window(&self, offset: u64, limit: usize) -> Vec<Vec<String>> {
        let mut out = Vec::new();
        self.window_each(offset, limit, |row| out.push(row.iter().map(|c| c.to_string()).collect()));
        out
    }

    /// Like [`Table::window`], but hands each row's cells to `each` without
    /// building strings it does not need.
    pub fn window_each(&self, offset: u64, limit: usize, mut each: impl FnMut(&[std::borrow::Cow<'_, str>])) {
        let total = self.idx.rows;
        if offset >= total || limit == 0 {
            return;
        }
        let end = (offset + limit as u64).min(total);
        let ncols = self.header.len();
        let mut r = offset;
        let mut spans = Vec::new();
        while r < end {
            let g = (r / GROUP_ROWS as u64) as usize;
            let bytes = self.group_bytes(g);
            let mut cells: Vec<std::borrow::Cow<'_, str>> = Vec::with_capacity(ncols);
            let mut rec = Records::new(&bytes, self.sep);
            let skip = r - (g * GROUP_ROWS) as u64;
            for _ in 0..skip {
                rec.next_into(&mut spans);
            }
            let group_last = ((g + 1) * GROUP_ROWS) as u64;
            while r < end && r < group_last && rec.next_into(&mut spans) {
                cells.clear();
                for c in 0..ncols {
                    cells.push(spans.get(c).map(|sp| sp.text(&bytes)).unwrap_or(std::borrow::Cow::Borrowed("")));
                }
                each(&cells);
                r += 1;
            }
            if r < group_last && r < end {
                break; // a short group: the index and the bytes disagree
            }
        }
    }

    /// Run a query one row group at a time. See [`query`].
    pub fn query(&mut self, q: &Query) -> Result<Answer, String> {
        query::run(self, q)
    }

    /// Parse a `data` card question line and run it. See [`Query::parse_ask`].
    pub fn ask(&mut self, text: &str) -> Result<Answer, String> {
        let q = Query::parse_ask(text, &self.header)?;
        self.query(&q)
    }
}

fn read_range<S: Source>(src: &S, a: u64, e: u64) -> Vec<u8> {
    if let Some(s) = src.as_slice() {
        return s[a as usize..e as usize].to_vec();
    }
    let mut v = vec![0u8; (e - a) as usize];
    let _ = src.read_at(a, &mut v);
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(s: &str) -> Table<Vec<u8>> {
        Table::open(s.as_bytes().to_vec()).unwrap()
    }

    #[test]
    fn header_rows_and_blank_lines() {
        let t = table("a,b\n\n1,x\r\n2,y\n\r\n3,\"z\nw\"\n");
        assert_eq!(t.header(), &["a", "b"]);
        assert_eq!(t.rows(), 3);
        assert_eq!(t.window(0, 10), vec![vec!["1", "x"], vec!["2", "y"], vec!["3", "z\nw"]]);
    }

    #[test]
    fn quotes_escapes_and_no_trailing_newline() {
        let t = table("name,qty\n\"a, \"\"b\"\"\",3\nc,4");
        assert_eq!(t.rows(), 2);
        assert_eq!(t.window(0, 5), vec![vec!["a, \"b\"", "3"], vec!["c", "4"]]);
        assert_eq!(t.kinds(), &[Kind::Text, Kind::Num]);
    }

    #[test]
    fn tsv_and_short_rows() {
        let t = table("x\ty\tz\n1\t2\n");
        assert_eq!(t.sep(), b'\t');
        assert_eq!(t.window(0, 1), vec![vec!["1", "2", ""]]);
    }

    #[test]
    fn chunked_feed_matches_one_shot() {
        let mut s = String::from("id,note\n");
        for i in 0..10_000 {
            if i % 7 == 0 {
                s.push_str(&format!("{i},\"multi\nline \"\"{i}\"\"\"\n"));
            } else if i % 11 == 0 {
                s.push_str("\r\n");
                s.push_str(&format!("{i},plain\r\n"));
            } else {
                s.push_str(&format!("{i},plain\n"));
            }
        }
        let bytes = s.as_bytes();
        let mut one = IndexBuilder::new();
        one.feed(bytes);
        let one = one.finish();
        for step in [1usize, 3, 7, 64, 4095, 100_000] {
            let mut b = IndexBuilder::new();
            for c in bytes.chunks(step) {
                b.feed(c);
            }
            let i = b.finish();
            assert_eq!(i.rows, one.rows, "step {step}");
            assert_eq!(i.group_starts, one.group_starts, "step {step}");
            assert_eq!(i.header, one.header, "step {step}");
        }
        assert_eq!(one.rows, 10_000);
        let t = Table::open(bytes.to_vec()).unwrap();
        let w = t.window(4094, 4);
        assert_eq!(w.iter().map(|r| r[0].clone()).collect::<Vec<_>>(), ["4094", "4095", "4096", "4097"]);
        assert_eq!(t.window(7, 1)[0][1], "multi\nline \"7\"");
    }

    #[test]
    fn window_matches_eager_everywhere() {
        let mut s = String::from("k,v\n");
        for i in 0..9000 {
            s.push_str(&format!("k{i},{}\n", i * 3));
        }
        let t = table(&s);
        let all = eager::parse(s.as_bytes());
        for off in [0u64, 1, 4095, 4096, 4097, 8191, 8192, 8990, 8999, 9000] {
            let w = t.window(off, 20);
            let want: Vec<Vec<String>> = all.rows.iter().skip(off as usize).take(20).cloned().collect();
            assert_eq!(w, want, "offset {off}");
        }
    }
}
