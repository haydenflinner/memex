//! Table store: a `data` card whose rows can grow without limit.
//!
//! A store table is a data card whose old rows sit in sealed blob
//! segments and whose recent rows sit inline, in a short tail:
//!
//! ```text
//! clerk                         ← name line (a store table always has one)
//! seg blob:<hash> 500           ← sealed segments, oldest first
//! seg blob:<hash> 500
//! id	at	by	what              ← the header
//! 671	1795…	@moose	post       ← the tail, appended to
//!
//! count(id)                     ← question lines, as on any data card
//! ```
//!
//! Appending touches only the tail. When the tail passes the seal size,
//! it is encoded into one segment blob and replaced by one `seg` line.
//! Readers see the segments, then the tail, as one table. This module is
//! the text grammar only: it never encodes a segment itself. `seal` takes
//! an encoder, so the codec (Parquet, through literate-eval) stays out of
//! the page crate.
//! r[impl data.store.grammar] r[impl data.store.seal]

/// One sealed segment: the blob token holding its rows and their count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seg {
    pub token: String,
    pub rows: usize,
}

/// A store table's text, split into its parts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub name: String,
    pub segs: Vec<Seg>,
    pub header: String,
    /// Inline rows, as written (tab or comma separated, unparsed).
    pub tail: Vec<String>,
    /// Everything after the first blank line, kept verbatim.
    pub asks: Vec<String>,
}

const SEG: &str = "seg ";

impl Table {
    /// A new, empty store table.
    pub fn new(name: &str, header: &str) -> Self {
        Table { name: name.trim().to_string(), segs: Vec::new(), header: header.to_string(), tail: Vec::new(), asks: Vec::new() }
    }

    /// Parse a data card's text. A text with no name line, no header or a
    /// malformed `seg` line is not a store table.
    pub fn parse(text: &str) -> Option<Table> {
        let text = text.replace("\r\n", "\n");
        let mut lines = text.split('\n');
        let name = lines.next()?.trim().to_string();
        if name.is_empty() || name.contains(char::is_whitespace) || name.contains(',') {
            return None;
        }
        let mut segs = Vec::new();
        let mut header = None;
        let mut tail = Vec::new();
        let mut asks = Vec::new();
        let mut in_asks = false;
        for l in lines {
            if in_asks {
                asks.push(l.to_string());
            } else if l.trim().is_empty() {
                in_asks = true;
            } else if header.is_none() && l.starts_with(SEG) {
                segs.push(parse_seg(l)?);
            } else if header.is_none() {
                header = Some(l.to_string());
            } else {
                tail.push(l.to_string());
            }
        }
        // a trailing newline leaves one empty ask: drop it so render round-trips
        while asks.last().is_some_and(|a| a.is_empty()) {
            asks.pop();
        }
        Some(Table { name, segs, header: header?, tail, asks })
    }

    /// The card text for this table.
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str(&self.name);
        out.push('\n');
        for s in &self.segs {
            out.push_str(&format!("{SEG}{} {}\n", s.token, s.rows));
        }
        out.push_str(&self.header);
        for r in &self.tail {
            out.push('\n');
            out.push_str(r);
        }
        if !self.asks.is_empty() {
            out.push_str("\n\n");
            out.push_str(&self.asks.join("\n"));
        }
        out
    }

    /// Rows in the whole table: every segment plus the tail.
    pub fn rows(&self) -> usize {
        self.segs.iter().map(|s| s.rows).sum::<usize>() + self.tail.len()
    }

    /// Append rows to the tail. Blank rows are skipped. Segments are untouched.
    pub fn append<S: AsRef<str>>(&mut self, rows: &[S]) {
        for r in rows {
            let r = r.as_ref().trim_end_matches(['\r', '\n']);
            if !r.trim().is_empty() {
                self.tail.push(r.to_string());
            }
        }
    }

    /// Whether the tail has reached `size` rows and should be sealed.
    pub fn due(&self, size: usize) -> bool {
        size > 0 && self.tail.len() >= size
    }

    /// Seal the whole tail into one segment. `encode(header, rows)` stores
    /// the rows and returns the segment's blob token. Returns whether a
    /// segment was made; an empty tail makes none.
    pub fn seal<E>(&mut self, encode: E) -> Result<bool, String>
    where
        E: FnOnce(&str, &[String]) -> Result<String, String>,
    {
        if self.tail.is_empty() {
            return Ok(false);
        }
        let token = encode(&self.header, &self.tail)?;
        let rows = self.tail.len();
        self.segs.push(Seg { token, rows });
        self.tail.clear();
        Ok(true)
    }

    /// Every row, oldest first: each segment's rows from `decode(token)`,
    /// then the tail. A segment whose row count disagrees is an error.
    pub fn all_rows<D>(&self, mut decode: D) -> Result<Vec<String>, String>
    where
        D: FnMut(&str) -> Result<Vec<String>, String>,
    {
        let mut out = Vec::with_capacity(self.rows());
        for s in &self.segs {
            let rows = decode(&s.token)?;
            if rows.len() != s.rows {
                return Err(format!("segment {} says {} rows, holds {}", s.token, s.rows, rows.len()));
            }
            out.extend(rows);
        }
        out.extend(self.tail.iter().cloned());
        Ok(out)
    }
}

fn parse_seg(line: &str) -> Option<Seg> {
    let mut it = line[SEG.len()..].split_whitespace();
    let token = it.next()?.to_string();
    let rows = it.next()?.parse().ok()?;
    if it.next().is_some() || !token.starts_with(crate::BLOB_REF) {
        return None;
    }
    Some(Seg { token, rows })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    /// A stand-in codec: rows joined by newlines, keyed by a counter.
    struct Mem(HashMap<String, Vec<String>>);
    impl Mem {
        fn enc(&mut self, _h: &str, rows: &[String]) -> Result<String, String> {
            let t = format!("{}{:064x}", crate::BLOB_REF, self.0.len());
            self.0.insert(t.clone(), rows.to_vec());
            Ok(t)
        }
        fn dec(&self, t: &str) -> Result<Vec<String>, String> {
            self.0.get(t).cloned().ok_or_else(|| format!("no {t}"))
        }
    }

    // r[verify data.store.grammar]
    #[test]
    fn parses_and_renders_round_trip() {
        let text = "clerk\nseg blob:aa 2\nid\tby\n3\t@moose\n4\t@devon\n\ncount(id)";
        let t = Table::parse(text).expect("a store table");
        assert_eq!(t.name, "clerk");
        assert_eq!(t.segs, vec![Seg { token: "blob:aa".into(), rows: 2 }]);
        assert_eq!(t.header, "id\tby");
        assert_eq!(t.tail.len(), 2);
        assert_eq!(t.asks, vec!["count(id)".to_string()]);
        assert_eq!(t.rows(), 4);
        assert_eq!(t.render(), text);
    }

    #[test]
    fn a_plain_data_card_parses_with_no_segments() {
        let t = Table::parse("pantry\nfood,qty\nrice,12\noats,3\n").unwrap();
        assert!(t.segs.is_empty());
        assert_eq!(t.tail, vec!["rice,12", "oats,3"]);
        assert!(Table::parse("food qty\nrice 12").is_none(), "no name line: not a store table");
        assert!(Table::parse("log\nseg blob:aa many\nid").is_none(), "a malformed seg line");
    }

    #[test]
    fn append_touches_only_the_tail() {
        let mut t = Table::parse("log\nseg blob:aa 2\nid,n").unwrap();
        t.append(&["1,a", "", "2,b\n"]);
        assert_eq!(t.segs.len(), 1);
        assert_eq!(t.tail, vec!["1,a", "2,b"]);
        assert_eq!(t.rows(), 4);
    }

    // r[verify data.store.seal]
    #[test]
    fn a_sealed_tail_reads_back_identical_rows() {
        let mut mem = Mem(HashMap::new());
        let mut t = Table::new("log", "id\tby");
        let want: Vec<String> = (0..1234).map(|i| format!("{i}\t@b{}", i % 7)).collect();
        for chunk in want.chunks(100) {
            t.append(chunk);
            if t.due(500) {
                assert!(t.seal(|h, r| mem.enc(h, r)).unwrap());
            }
        }
        assert_eq!(t.segs.len(), 2, "two segments of 500, then a tail");
        assert_eq!(t.segs.iter().map(|s| s.rows).collect::<Vec<_>>(), vec![500, 500]);
        assert_eq!(t.tail.len(), 234);
        assert_eq!(t.all_rows(|tok| mem.dec(tok)).unwrap(), want);
        // the text round-trips with its segments
        let back = Table::parse(&t.render()).unwrap();
        assert_eq!(back, t);
        // sealing an empty tail makes nothing
        let mut e = Table::new("log", "id");
        assert!(!e.seal(|h, r| mem.enc(h, r)).unwrap());
    }

    #[test]
    fn a_segment_whose_count_lies_is_an_error() {
        let mut mem = Mem(HashMap::new());
        let mut t = Table::new("log", "id");
        t.append(&["1", "2"]);
        t.seal(|h, r| mem.enc(h, r)).unwrap();
        t.segs[0].rows = 3;
        assert!(t.all_rows(|tok| mem.dec(tok)).is_err());
    }
}
